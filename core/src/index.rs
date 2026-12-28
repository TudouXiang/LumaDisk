use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub type Id = u32;
pub(crate) const DIR: u16 = 1;
pub(crate) const PROTECTED: u16 = 2;
pub(crate) const PARTIAL: u16 = 4;
pub(crate) const ALIAS: u16 = 8;
pub(crate) const LINKED: u16 = 16;
pub(crate) const CONTAINS_LOCKED: u16 = 32;
pub(crate) const ROOT: u16 = 64;
pub(crate) const SPECIAL: u16 = 128;

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Space {
    #[default]
    Logical,
    Allocated,
}

/// Contiguous siblings and an append-only name arena avoid one path allocation
/// per file. Parents always precede children, enabling one reverse roll-up.
#[derive(Clone, Copy, Default, Debug)]
pub struct Entry {
    pub size: u64,
    pub allocated: u64,
    pub(crate) mtime_ns: u64,
    pub(crate) file_id: u64,
    pub(crate) atime: u32,
    pub parent: Id,
    pub(crate) start: u32,
    pub(crate) len: u16,
    pub(crate) flags: u16,
    pub(crate) first: Id,
    pub(crate) count: u32,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.flags & DIR != 0
    }
    pub fn is_root(&self) -> bool {
        self.flags & ROOT != 0
    }
    pub fn incomplete(&self) -> bool {
        self.flags & PARTIAL != 0
    }
    pub fn protected(&self) -> bool {
        self.flags & (PROTECTED | SPECIAL) != 0
    }
    pub fn linked(&self) -> bool {
        self.flags & LINKED != 0
    }
    pub fn alias(&self) -> bool {
        self.flags & ALIAS != 0
    }
    pub fn lock_reason(&self) -> Option<&'static str> {
        if self.is_root() {
            Some("扫描根目录")
        } else if self.protected() {
            Some("受保护的位置")
        } else if self.incomplete() {
            Some("含未扫描的内容")
        } else if self.linked() {
            Some("硬链接")
        } else if self.flags & CONTAINS_LOCKED != 0 {
            Some("包含受保护的项目")
        } else {
            None
        }
    }
    pub fn modified(&self) -> u64 {
        self.mtime_ns / 1_000_000_000
    }
    pub fn accessed(&self) -> u64 {
        self.atime as u64
    }
    pub fn bytes(&self, mode: Space) -> u64 {
        if self.alias() {
            return 0;
        }
        match mode {
            Space::Logical => self.size,
            Space::Allocated => self.allocated,
        }
    }
    pub fn children(&self) -> Range<Id> {
        self.first..self.first + self.count
    }
    pub fn child_count(&self) -> u32 {
        self.count
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub path: String,
    pub reason: String,
}

#[derive(Default, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStats {
    pub files: u64,
    pub folders: u64,
    pub errors: u64,
    pub skipped: u64,
    pub hard_links: u64,
    pub elapsed_ms: u64,
    pub workers: usize,
    pub index_bytes: u64,
    pub issues: Vec<Issue>,
}

#[derive(Debug)]
pub(crate) struct Source {
    pub path: PathBuf,
    pub volume: u64,
}

#[derive(Debug)]
pub struct Index {
    pub(crate) nodes: Vec<Entry>,
    pub(crate) names: Vec<u8>,
    pub(crate) roots: Vec<Source>,
    pub stats: ScanStats,
}

impl Index {
    /// Zero is the virtual parent. A single scan starts directly at its root.
    pub fn home(&self) -> Id {
        if self.roots.len() == 1 { 1 } else { 0 }
    }
    pub fn len(&self) -> usize {
        self.nodes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub fn entry(&self, id: Id) -> Option<&Entry> {
        self.nodes.get(id as usize)
    }
    pub fn get(&self, id: Id) -> Result<&Entry> {
        self.entry(id)
            .ok_or_else(|| Error::Invalid("项目已失效，请刷新扫描结果".into()))
    }
    pub fn iter(&self) -> impl Iterator<Item = (Id, &Entry)> {
        self.nodes.iter().enumerate().map(|(i, e)| (i as Id, e))
    }
    pub fn roots(&self) -> impl Iterator<Item = &Path> {
        self.roots.iter().map(|r| r.path.as_path())
    }
    pub fn name(&self, id: Id) -> &OsStr {
        let Some(e) = self.entry(id) else {
            return OsStr::new("");
        };
        os_name(&self.names, e)
    }
    pub fn lineage(&self, mut id: Id) -> Vec<Id> {
        if self.entry(id).is_none() {
            return Vec::new();
        }
        let mut ids = Vec::with_capacity(8);
        while id != 0 {
            ids.push(id);
            id = self.nodes[id as usize].parent;
        }
        if self.home() == 0 {
            ids.push(0);
        }
        ids.reverse();
        ids
    }
    pub fn path(&self, id: Id) -> Option<PathBuf> {
        let mut path = PathBuf::new();
        self.write_path(id, &mut path).then_some(path)
    }
    pub(crate) fn write_path(&self, mut id: Id, path: &mut PathBuf) -> bool {
        path.clear();
        if id == 0 || self.entry(id).is_none() {
            return false;
        }
        // The usual case needs no allocation for the path components.
        let mut stack = [0u32; 32];
        let mut len = 0;
        while id as usize > self.roots.len() {
            if len == stack.len() {
                let ids = self.lineage(id);
                for i in ids.into_iter().filter(|&i| i > 0) {
                    if let Some(root) = self.roots.get(i as usize - 1) {
                        path.push(&root.path)
                    } else {
                        append_component(path, self.name(i))
                    }
                }
                break;
            }
            stack[len] = id;
            len += 1;
            id = self.nodes[id as usize].parent;
        }
        if path.as_os_str().is_empty() {
            path.push(&self.roots[id as usize - 1].path);
        }
        for &child in stack[..len].iter().rev() {
            append_component(path, self.name(child));
        }
        true
    }
    pub(crate) fn source(&self, mut id: Id) -> &Source {
        while id as usize > self.roots.len() {
            id = self.nodes[id as usize].parent;
        }
        &self.roots[id as usize - 1]
    }
    pub fn display_path(&self, id: Id) -> String {
        self.path(id)
            .map(|p| clean_path(&p))
            .unwrap_or_else(|| "所有磁盘".into())
    }
    pub fn storage_bytes(&self) -> u64 {
        (self.nodes.capacity() * std::mem::size_of::<Entry>() + self.names.capacity()) as u64
    }
}

// Directory entries are single native components. Appending them directly
// avoids repeatedly parsing and normalizing a verbatim Windows prefix.
fn append_component(path: &mut PathBuf, name: &OsStr) {
    let buf = path.as_mut_os_string();
    if buf.as_encoded_bytes().last() != Some(&(std::path::MAIN_SEPARATOR as u8)) {
        buf.push(std::path::MAIN_SEPARATOR_STR);
    }
    buf.push(name);
}

pub(crate) fn os_name<'a>(pool: &'a [u8], entry: &Entry) -> &'a OsStr {
    let start = entry.start as usize;
    let bytes = &pool[start..start + entry.len as usize];
    // SAFETY: The arena contains complete slices from OsStr::as_encoded_bytes,
    // created by this same process. Offsets never split a component.
    unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
}

pub(crate) fn push_name(pool: &mut Vec<u8>, name: &OsStr, entry: &mut Entry) -> Result<()> {
    let bytes = name.as_encoded_bytes();
    entry.start = pool
        .len()
        .try_into()
        .map_err(|_| Error::Invalid("索引过大，请缩小扫描范围".into()))?;
    entry.len = bytes
        .len()
        .try_into()
        .map_err(|_| Error::Invalid("名称过长".into()))?;
    pool.extend_from_slice(bytes);
    Ok(())
}

pub(crate) fn label(path: &Path) -> OsString {
    path.file_name()
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from(clean_path(path)))
}

pub fn clean_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = s.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return rest.to_owned();
        }
    }
    s.into_owned()
}

pub(crate) fn nanos(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or_default()
}
pub fn now_seconds() -> u64 {
    nanos(SystemTime::now()) / 1_000_000_000
}
