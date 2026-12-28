//! Planning is pure. Execution accepts a native recycle callback, never an
//! arbitrary path supplied by the renderer. There is no unlink fallback.
use crate::{Activity, Control, Duplicates, Entry, Error, Id, Index, Result, platform};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Debug)]
pub struct CleanupPlan {
    ids: Vec<Id>,
    checks: Vec<(Id, Id)>,
    keepers: FxHashMap<Id, Vec<Id>>,
    bytes: u64,
}

#[derive(Debug, Default, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    pub moved: u64,
    pub moved_bytes: u64,
    pub requested: u64,
    pub stopped: Option<String>,
}

fn changed(idx: &Index, id: Id) -> Error {
    Error::Invalid(format!(
        "「{}」已变更或不可访问，请重新扫描",
        idx.name(id).to_string_lossy()
    ))
}

fn selected(idx: &Index, ids: &FxHashSet<Id>, mut id: Id) -> Option<Id> {
    while id != 0 {
        if ids.contains(&id) {
            return Some(id);
        }
        id = idx.nodes[id as usize].parent;
    }
    None
}

impl CleanupPlan {
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
    pub fn duplicate_checks(&self) -> usize {
        self.checks.len()
    }

    pub fn prepare(idx: &Index, dupes: Option<&Duplicates>, choices: &[Id]) -> Result<Self> {
        if choices.is_empty() {
            return Err(Error::Invalid("还没有选择文件".into()));
        }
        let mut unique = FxHashSet::default();
        for &id in choices {
            let e = idx.get(id)?;
            if let Some(why) = e.lock_reason() {
                return Err(Error::Invalid(format!(
                    "「{}」无法清理，{why}",
                    idx.name(id).to_string_lossy()
                )));
            }
            unique.insert(id);
        }
        let mut ids = Vec::new();
        let mut bytes = 0u64;
        for &id in &unique {
            let e = idx.get(id)?;
            if selected(idx, &unique, e.parent).is_none() {
                ids.push(id);
                bytes = bytes.saturating_add(e.size);
            }
        }
        ids.sort_unstable();
        let mut checks = Vec::new();
        let mut keepers: FxHashMap<Id, Vec<Id>> = FxHashMap::default();
        if let Some(dupes) = dupes {
            let targets: FxHashSet<_> = ids.iter().copied().collect();
            for group in &dupes.groups {
                let mut keep = None;
                let mut remove = Vec::new();
                for &id in &group.files {
                    idx.get(id)?;
                    if let Some(target) = selected(idx, &targets, id) {
                        remove.push((id, target));
                    } else if keep.is_none() {
                        keep = Some(id);
                    }
                }
                if remove.is_empty() {
                    continue;
                }
                let keep = keep.ok_or_else(|| {
                    Error::Invalid(
                        "同一组副本不能全部移走，请至少保留一份。也请检查已选目录。".into(),
                    )
                })?;
                for (id, target) in remove {
                    checks.push((id, keep));
                    let list = keepers.entry(target).or_default();
                    if list.last() != Some(&keep) {
                        list.push(keep);
                    }
                }
            }
        }
        Ok(Self {
            ids,
            checks,
            keepers,
            bytes,
        })
    }

    pub fn validate(&self, idx: &Index, ctl: &Control) -> Result<()> {
        ctl.stage(
            Activity::Checking,
            (self.ids.len() + self.checks.len()) as u64,
        );
        for &id in &self.ids {
            ctl.check()?;
            idx.validate_target(id, ctl)?;
            ctl.advance();
        }
        let mut scratch = vec![0; 512 * 1024];
        for &(a, b) in &self.checks {
            ctl.check()?;
            idx.compare_current(a, b, &mut scratch, ctl)?;
            ctl.advance();
        }
        Ok(())
    }

    /// No operation begins until *all* selected targets and keepers pass
    /// preflight. A later system error stops the batch and reports partial work.
    pub fn execute(
        &self,
        idx: &Index,
        ctl: &Control,
        mut recycle: impl FnMut(&Path) -> std::result::Result<(), String>,
    ) -> Result<CleanupReport> {
        self.validate(idx, ctl)?;
        ctl.stage(Activity::Recycling, self.ids.len() as u64);
        let mut report = CleanupReport {
            requested: self.ids.len() as u64,
            ..Default::default()
        };
        for &id in &self.ids {
            let outcome = (|| -> Result<()> {
                ctl.check()?;
                let path = idx.validate_target(id, ctl)?;
                // A previous native operation may have taken seconds. Recheck
                // the identities of this target's keepers at the last moment.
                if let Some(files) = self.keepers.get(&id) {
                    for &keep in files {
                        ctl.check()?;
                        idx.check_path(keep, true)?;
                    }
                }
                ctl.check()?;
                recycle(&path).map_err(Error::Invalid)?;
                Ok(())
            })();
            if let Err(e) = outcome {
                report.stopped = Some(format!("{} · {e}", idx.name(id).to_string_lossy()));
                break;
            }
            report.moved += 1;
            report.moved_bytes = report.moved_bytes.saturating_add(idx.get(id)?.size);
            ctl.advance();
        }
        Ok(report)
    }
}

impl Index {
    fn check_path(&self, id: Id, allow_linked: bool) -> Result<PathBuf> {
        let expected = self.get(id)?;
        let path = self.path(id).ok_or_else(|| changed(self, id))?;
        let volume = self.source(id).volume;
        let mut current = path.as_path();
        let mut node = id;
        // Validate every component, including the original scan root. A
        // directory replaced by a junction must never redirect a cleanup.
        while node > 0 {
            let e = self.get(node)?;
            let md = fs::symlink_metadata(current).map_err(|_| changed(self, node))?;
            if platform::is_link(&md) || !(md.is_file() || md.is_dir()) {
                return Err(changed(self, node));
            }
            let (dev, actual) =
                platform::metadata_at(current, &md).map_err(|_| changed(self, node))?;
            if dev != volume
                || !matches_entry(e, &actual)
                || (node == id && !allow_linked && actual.linked())
            {
                return Err(changed(self, node));
            }
            node = e.parent;
            if node != 0 {
                current = current.parent().ok_or_else(|| changed(self, id))?;
            }
        }
        if expected.protected()
            || platform::protected_root(&path)
            || path.canonicalize().ok().as_ref() != Some(&path)
        {
            return Err(changed(self, id));
        }
        Ok(path)
    }

    pub fn open_for_preview(&self, id: Id) -> Result<File> {
        let e = self.get(id)?;
        if e.is_dir() || e.protected() {
            return Err(Error::Invalid("此项目仅可查看属性".into()));
        }
        let p = self.check_path(id, true)?;
        Ok(platform::checked_file(&p, self.source(id).volume, e)?)
    }

    fn validate_target(&self, id: Id, ctl: &Control) -> Result<PathBuf> {
        if self.get(id)?.lock_reason().is_some() {
            return Err(changed(self, id));
        }
        let path = self.check_path(id, false)?;
        if !self.get(id)?.is_dir() {
            return Ok(path);
        }
        // A folder is safe to move only if the complete set of descendants
        // still matches. Checking the directory timestamp alone misses edits.
        let mut todo = vec![id];
        let mut reader = platform::Reader::default();
        let mut batch = platform::Batch::default();
        while let Some(folder) = todo.pop() {
            ctl.check()?;
            let e = self.get(folder)?;
            let dir = self.path(folder).ok_or_else(|| changed(self, folder))?;
            batch.clear();
            reader.list(&dir, self.source(folder).volume, e, &mut batch, ctl, true)?;
            if batch.errors != 0
                || batch.excluded != 0
                || batch.entries.len() != e.child_count() as usize
            {
                return Err(changed(self, folder));
            }
            let mut expected: FxHashMap<_, _> = e
                .children()
                .map(|child| (self.name(child), child))
                .collect();
            for current in &batch.entries {
                let name = crate::index::os_name(&batch.names, current);
                let child = expected.remove(name).ok_or_else(|| changed(self, folder))?;
                let old = self.get(child)?;
                if current.linked()
                    || current.protected()
                    || old.lock_reason().is_some()
                    || !matches_entry(old, current)
                {
                    return Err(changed(self, child));
                }
                if current.is_dir() {
                    todo.push(child);
                }
            }
        }
        Ok(path)
    }

    fn compare_current(&self, a: Id, b: Id, buf: &mut [u8], ctl: &Control) -> Result<()> {
        let left = self.get(a)?;
        let right = self.get(b)?;
        let mut f = self.open_for_preview(a)?;
        let mut g = self.open_for_preview(b)?;
        let (x, y) = buf.split_at_mut(buf.len() / 2);
        if left.size != right.size {
            return Err(changed(self, a));
        }
        let mut remaining = left.size;
        while remaining > 0 {
            ctl.check()?;
            let n = remaining.min(x.len() as u64) as usize;
            f.read_exact(&mut x[..n])?;
            g.read_exact(&mut y[..n])?;
            if x[..n] != y[..n] {
                return Err(Error::Invalid(
                    "副本与保留文件的内容已不同，请重新扫描".into(),
                ));
            }
            ctl.read.fetch_add((n * 2) as u64, Relaxed);
            remaining -= n as u64;
        }
        platform::check_file(&f, self.source(a).volume, left)?;
        platform::check_file(&g, self.source(b).volume, right)?;
        Ok(())
    }
}

fn matches_entry(expected: &Entry, actual: &Entry) -> bool {
    expected.is_dir() == actual.is_dir()
        && expected.file_id == actual.file_id
        && !actual.protected()
        && (expected.is_dir()
            || (expected.size == actual.size && expected.mtime_ns == actual.mtime_ns))
}
