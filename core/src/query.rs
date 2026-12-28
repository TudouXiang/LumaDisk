use crate::{Error, Id, Index, Result, Space};
use memchr::memmem::Finder;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    All,
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeField {
    #[default]
    Modified,
    LastUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sort {
    #[default]
    Size,
    Name,
    Modified,
    Accessed,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Query {
    /// Direct children only. None means the entire index.
    pub folder: Option<Id>,
    pub kind: Kind,
    pub time: TimeField,
    pub sort: Sort,
    pub space: Space,
    pub ascending: bool,
    pub min_bytes: u64,
    /// Absolute Unix seconds. Zero disables the filter.
    pub before: u64,
    pub text: String,
    pub only_eligible: bool,
    pub extension: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: Id,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub parent: Id,
    pub dir: bool,
    pub children: u32,
    pub size: u64,
    pub allocated: u64,
    pub modified: u64,
    pub accessed: u64,
    pub partial: bool,
    pub alias: bool,
    pub locked: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub id: Id,
    pub name: String,
    pub dir: bool,
    pub value: u64,
    pub count: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Segment>,
}

// The common no-case search (Chinese file names, digits and separators)
// neither decodes nor allocates per entry. Reuse one prepared substring
// searcher for the entire index. Other scripts retain Unicode lowercasing.
enum NameFilter<'a> {
    Any,
    Literal(Box<Finder<'a>>),
    AsciiFold(&'a [u8]),
    Unicode(&'a str),
}

impl<'a> NameFilter<'a> {
    fn new(lower: &'a str) -> Self {
        if lower.is_empty() {
            return Self::Any;
        }
        if lower.chars().all(|c| {
            c.is_ascii()
                || matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' |
                    '\u{ac00}'..='\u{d7a3}' | '\u{20000}'..='\u{323af}')
        }) {
            if lower.bytes().any(|b| b.is_ascii_alphabetic()) {
                Self::AsciiFold(lower.as_bytes())
            } else {
                Self::Literal(Box::new(Finder::new(lower.as_bytes())))
            }
        } else {
            Self::Unicode(lower)
        }
    }

    fn matches(&self, name: &OsStr) -> bool {
        let raw = name.as_encoded_bytes();
        match self {
            Self::Any => true,
            Self::Literal(finder) => finder.find(raw).is_some(),
            Self::AsciiFold(needle) => raw
                .windows(needle.len())
                .any(|c| c.eq_ignore_ascii_case(needle)),
            Self::Unicode(needle) => name.to_string_lossy().to_lowercase().contains(needle),
        }
    }
}

impl Index {
    pub fn row(&self, id: Id, with_path: bool) -> Result<Row> {
        let e = self.get(id)?;
        Ok(Row {
            id,
            name: self.name(id).to_string_lossy().into_owned(),
            path: with_path.then(|| self.display_path(id)),
            parent: e.parent,
            dir: e.is_dir(),
            children: e.child_count(),
            size: e.size,
            allocated: e.allocated,
            modified: e.modified(),
            accessed: e.accessed(),
            partial: e.incomplete(),
            alias: e.alias(),
            locked: e.lock_reason(),
        })
    }
    pub fn rows(&self, ids: &[Id], paths: bool) -> Result<Vec<Row>> {
        ids.iter().map(|&id| self.row(id, paths)).collect()
    }
    pub fn query(&self, q: &Query) -> Result<Vec<Id>> {
        self.query_prefix(q, usize::MAX).map(|(ids, _)| ids)
    }

    /// Count all matches but only rank the requested leading window. The
    /// total order (including the ID tie breaker) stays stable between pages.
    pub fn query_prefix(&self, q: &Query, limit: usize) -> Result<(Vec<Id>, usize)> {
        let scope = if let Some(id) = q.folder {
            let folder = self.get(id)?;
            if !folder.is_dir() {
                return Err(Error::Invalid("请选择文件夹".into()));
            }
            folder.children()
        } else {
            self.roots.len() as Id + 1..self.nodes.len() as Id
        };
        let needle = q.text.trim().to_lowercase();
        let filter = NameFilter::new(&needle);
        let suffix = q.extension.trim().trim_start_matches('.').to_lowercase();
        let mut out: Vec<_> = scope
            .filter(|&id| {
                let e = &self.nodes[id as usize];
                if e.bytes(q.space) < q.min_bytes
                    || (q.only_eligible && e.lock_reason().is_some())
                    || (q.kind == Kind::File && e.is_dir())
                    || (q.kind == Kind::Folder && !e.is_dir())
                {
                    return false;
                }
                if q.before != 0 {
                    let time = match q.time {
                        TimeField::Modified => e.modified(),
                        TimeField::LastUse => e.accessed().max(e.modified()),
                    };
                    if time == 0
                        || time > q.before
                        || e.incomplete()
                        || (q.time == TimeField::LastUse && e.accessed() == 0)
                    {
                        return false;
                    }
                }
                if !suffix.is_empty()
                    && (e.is_dir()
                        || std::path::Path::new(self.name(id))
                            .extension()
                            .is_none_or(|s| {
                                if suffix.is_ascii() {
                                    !s.as_encoded_bytes().eq_ignore_ascii_case(suffix.as_bytes())
                                } else {
                                    s.to_string_lossy().to_lowercase() != suffix
                                }
                            }))
                {
                    return false;
                }
                needle.is_empty() || filter.matches(self.name(id))
            })
            .collect();
        let compare = |&a: &Id, &b: &Id| -> Ordering {
            let x = &self.nodes[a as usize];
            let y = &self.nodes[b as usize];
            let by = match q.sort {
                Sort::Size => x.bytes(q.space).cmp(&y.bytes(q.space)),
                Sort::Modified => x.modified().cmp(&y.modified()),
                Sort::Accessed => x.accessed().cmp(&y.accessed()),
                Sort::Name => self.name(a).cmp(self.name(b)),
            };
            let by = if q.ascending { by } else { by.reverse() };
            by.then_with(|| a.cmp(&b))
        };
        let total = out.len();
        if total > limit {
            out.select_nth_unstable_by(limit, compare);
            out.truncate(limit);
        }
        out.sort_unstable_by(compare);
        Ok((out, total))
    }

    /// Only the very largest visible sectors need geometry. This avoids
    /// sorting, formatting or serializing a subtree with millions of leaves.
    pub fn chart(&self, folder: Id, space: Space) -> Result<Segment> {
        let e = self.get(folder)?;
        if !e.is_dir() {
            return Err(Error::Invalid("请选择文件夹".into()));
        }
        let mut budget = 320;
        Ok(self.segment(folder, space, 0, e.bytes(space).div_ceil(950), &mut budget))
    }

    fn segment(
        &self,
        id: Id,
        space: Space,
        level: usize,
        smallest: u64,
        budget: &mut usize,
    ) -> Segment {
        let e = &self.nodes[id as usize];
        let mut children = Vec::new();
        let value = e.bytes(space);
        if e.is_dir() && level < 3 && *budget != 0 && value > 0 {
            let cap = ([36, 15, 8][level]).min(*budget);
            let mut ids = self.largest(e.children(), space, cap, smallest.max(1));
            if ids.is_empty() && level == 0 {
                ids = self.largest(e.children(), space, cap, 1);
            }
            *budget -= ids.len();
            children = ids
                .into_iter()
                .map(|child| self.segment(child, space, level + 1, smallest, budget))
                .collect();
        }
        Segment {
            id,
            name: self.name(id).to_string_lossy().into_owned(),
            dir: e.is_dir(),
            count: e.child_count(),
            value,
            children,
        }
    }

    fn largest(&self, range: Range<Id>, space: Space, limit: usize, min: u64) -> Vec<Id> {
        let order = |&id: &Id| (std::cmp::Reverse(self.nodes[id as usize].bytes(space)), id);
        let mut ids: Vec<Id> = range
            .filter(|&i| self.nodes[i as usize].bytes(space) >= min)
            .collect();
        if ids.len() > limit {
            ids.select_nth_unstable_by_key(limit, order);
            ids.truncate(limit);
        }
        ids.sort_unstable_by_key(order);
        ids
    }
}

#[cfg(test)]
mod tests;
