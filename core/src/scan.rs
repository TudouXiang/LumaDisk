use crate::index::*;
use crate::platform::{self, Batch, Reader};
use crate::{Activity, Control, Error, Result};
use crossbeam_channel::bounded;
use rustc_hash::{FxHashMap, FxHashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct ScanOptions {
    /// Zero chooses a bounded pool based on available parallelism.
    pub workers: usize,
    /// Simple per-file enumeration for regression checks and benchmarks.
    pub portable: bool,
}

pub fn scan<P: AsRef<Path>>(paths: &[P], options: &ScanOptions, ctl: &Control) -> Result<Index> {
    ctl.check()?;
    let started = Instant::now();
    if paths.is_empty() {
        return Err(Error::Invalid("请先选择磁盘或文件夹".into()));
    }
    let mut index = Index {
        nodes: Vec::with_capacity(1024),
        names: Vec::with_capacity(16_384),
        roots: Vec::new(),
        stats: ScanStats::default(),
    };
    let mut top = Entry {
        flags: DIR | ROOT,
        first: 1,
        ..Entry::default()
    };
    push_name(&mut index.names, "所有磁盘".as_ref(), &mut top)?;
    index.nodes.push(top);
    for path in paths {
        let raw = path.as_ref();
        if platform::is_link(&std::fs::symlink_metadata(raw)?) {
            return Err(Error::Invalid(
                "不能把链接或云端占位符作为扫描根目录".into(),
            ));
        }
        let path = raw.canonicalize()?;
        let (volume, mut e) = platform::root_info(&path)?;
        for (i, r) in index.roots.iter().enumerate() {
            if same_tree(
                &r.path,
                r.volume,
                index.nodes[i + 1].file_id,
                &path,
                volume,
                e.file_id,
            ) {
                return Err(Error::Invalid("扫描范围重叠，请移除重复的文件夹".into()));
            }
        }
        e.flags |= ROOT;
        push_name(&mut index.names, &label(&path), &mut e)?;
        index.nodes.push(e);
        index.roots.push(Source { path, volume });
    }
    index.nodes[0].count = index.roots.len() as u32;
    let workers = if options.workers == 0 {
        std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(4)
            .clamp(2, if cfg!(windows) { 16 } else { 8 })
    } else {
        options.workers.clamp(1, 32)
    };
    index.stats.workers = workers;
    ctl.stage(Activity::Walking, 0);
    enumerate(&mut index, workers, options, ctl)?;
    ctl.check()?;
    ctl.stage(Activity::Indexing, 0);
    aggregate(&mut index, ctl)?;
    // Large spare capacity is particularly noticeable after scanning a million files.
    if index.nodes.capacity() > index.nodes.len() + index.nodes.len() / 8 {
        index.nodes.shrink_to_fit();
    }
    if index.names.capacity() > index.names.len() + index.names.len() / 8 {
        index.names.shrink_to_fit();
    }
    index.stats.index_bytes = index.storage_bytes();
    index.stats.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(index)
}

// A mounted volume may live under another selected root. Traversal never
// crosses volume boundaries, so those two scan roots are disjoint.
fn same_tree(
    left: &Path,
    left_volume: u64,
    left_id: u64,
    right: &Path,
    right_volume: u64,
    right_id: u64,
) -> bool {
    left_volume == right_volume
        && (left.starts_with(right)
            || right.starts_with(left)
            || (left_id != 0 && left_id == right_id))
}

#[derive(Clone, Copy)]
struct Task {
    id: Id,
    root: Id,
    bucket: Id,
}
#[derive(Default)]
struct Scratch {
    path: PathBuf,
    batch: Batch,
}
struct Work {
    task: Task,
    volume: u64,
    expected: Entry,
    scratch: Scratch,
}

fn enumerate(idx: &mut Index, n: usize, options: &ScanOptions, ctl: &Control) -> Result<()> {
    let portable = options.portable;
    // Only the coordinator mutates the index. The work stack holds small IDs
    // and at most 2*N full paths and directory buffers are in flight.
    let depth = n * 2;
    let (send, jobs) = bounded::<Work>(depth);
    let (results, recv) = bounded::<(Work, Result<()>)>(depth);
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..n {
            let jobs = jobs.clone();
            let results = results.clone();
            scope.spawn(move || {
                let mut reader = Reader::default();
                while let Ok(mut w) = jobs.recv() {
                    if ctl.is_cancelled() {
                        break;
                    }
                    // Deliver one completion for each dequeued job, including
                    // an unexpected reader panic. Otherwise the coordinator
                    // could wait forever while the remaining workers idle.
                    let status = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        reader.list(
                            &w.scratch.path,
                            w.volume,
                            &w.expected,
                            &mut w.scratch.batch,
                            ctl,
                            portable,
                        )
                    }))
                    .unwrap_or_else(|_| Err(Error::Invalid("目录读取异常，已中止扫描".into())));
                    if results.send((w, status)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(jobs);
        drop(results);
        let mut pending: Vec<_> = (1..=idx.roots.len() as Id)
            .rev()
            .map(|id| Task {
                id,
                root: id,
                bucket: id,
            })
            .collect();
        let mut spares: Vec<Scratch> = Vec::with_capacity(depth);
        let mut known: FxHashMap<u64, FxHashMap<u64, Id>> = FxHashMap::default();
        let mut directories: FxHashSet<(u64, u64)> = FxHashSet::default();
        if cfg!(unix) {
            for (i, source) in idx.roots.iter().enumerate() {
                directories.insert((source.volume, idx.nodes[i + 1].file_id));
            }
        }
        let mut totals: FxHashMap<Id, u64> = FxHashMap::default();
        let mut observed = 0u64;
        let mut active = 0;
        let mut completed = 0u64;
        let mut last = Instant::now();
        let home = idx.home();
        let lost = || Error::Invalid("扫描工作线程意外终止".into());
        while active > 0 || !pending.is_empty() {
            ctl.check()?;
            // A long queue helps with many tiny directories. Dense directories
            // already fill each native read, so limit scratch space and contention.
            let window = if cfg!(windows)
                && options.workers == 0
                && completed >= 8
                && idx.stats.files / completed >= 96
            {
                4.min(depth)
            } else {
                depth
            };
            while active < window {
                let Some(task) = pending.pop() else {
                    break;
                };
                let mut scratch = spares.pop().unwrap_or_default();
                idx.write_path(task.id, &mut scratch.path);
                let expected = &mut idx.nodes[task.id as usize];
                if !expected.protected() && platform::protected_system_path(&scratch.path) {
                    expected.flags |= PROTECTED;
                }
                let volume = idx.roots[task.root as usize - 1].volume;
                send.send(Work {
                    task,
                    scratch,
                    volume,
                    expected: *expected,
                })
                .map_err(|_| lost())?;
                active += 1;
            }
            let (work, status) = recv.recv().map_err(|_| {
                if ctl.is_cancelled() {
                    Error::Cancelled
                } else {
                    lost()
                }
            })?;
            active -= 1;
            completed += 1;
            let Work {
                task,
                volume,
                mut scratch,
                ..
            } = work;
            let b = &mut scratch.batch;
            if let Err(err) = status {
                match err {
                    Error::Io(e) => b.error(e),
                    other => return Err(other),
                }
            }
            let parent = task.id;
            let base = idx.nodes.len();
            if base.saturating_add(b.entries.len()) > u32::MAX as usize
                || idx.names.len().saturating_add(b.names.len()) > u32::MAX as usize
            {
                return Err(Error::Invalid("单次扫描范围过大，请分目录扫描".into()));
            }
            let parent_e = &mut idx.nodes[parent as usize];
            parent_e.first = base as Id;
            parent_e.count = b.entries.len() as u32;
            if b.excluded + b.errors > 0 {
                parent_e.flags |= PARTIAL;
            }
            idx.stats.skipped += b.excluded;
            idx.stats.errors += b.errors;
            if let Some(reason) = b.issue.take()
                && idx.stats.issues.len() < 24
            {
                idx.stats.issues.push(Issue {
                    path: clean_path(&scratch.path),
                    reason,
                });
            }
            let inherited = parent_e.flags & PROTECTED;
            let name_offset = idx.names.len() as u32;
            idx.names.extend_from_slice(&b.names);
            idx.nodes.reserve(b.entries.len());
            let identities = known.entry(volume).or_default();
            let mut subtotal = 0u64;
            for mut e in b.entries.drain(..) {
                let id = idx.nodes.len() as Id;
                if id & 4095 == 0 {
                    ctl.check()?;
                }
                e.start += name_offset;
                e.parent = parent;
                e.flags |= inherited;
                if e.is_dir() {
                    // Bind mounts can point back to the same directory without
                    // being symlinks, even on the current device.
                    if cfg!(unix) && e.file_id != 0 && !directories.insert((volume, e.file_id)) {
                        e.flags |= PARTIAL | PROTECTED;
                        idx.stats.skipped += 1;
                        idx.nodes.push(e);
                        continue;
                    }
                    idx.stats.folders += 1;
                    let bucket = if parent == home { id } else { task.bucket };
                    pending.push(Task {
                        id,
                        root: task.root,
                        bucket,
                    });
                } else {
                    idx.stats.files += 1;
                    // POSIX already tells us which files have multiple names.
                    // Windows bulk enumeration only supplies a volume-local ID.
                    if (cfg!(windows) || e.linked()) && e.file_id != 0 {
                        let first = *identities.entry(e.file_id).or_insert(id);
                        if first != id {
                            e.flags |= LINKED | ALIAS;
                            idx.nodes[first as usize].flags |= LINKED;
                            idx.stats.hard_links += 1;
                        }
                    }
                    subtotal = subtotal.saturating_add(e.bytes(Space::Logical));
                }
                idx.nodes.push(e);
            }
            observed = observed.saturating_add(subtotal);
            let amount = totals.entry(task.bucket).or_default();
            *amount = amount.saturating_add(subtotal);
            if last.elapsed() >= Duration::from_millis(110) || active == 0 && pending.is_empty() {
                let mut top: Vec<_> = totals
                    .iter()
                    .filter(|(_, b)| **b > 0)
                    .map(|(&id, &size)| (id, size))
                    .collect();
                if top.len() > 8 {
                    top.select_nth_unstable_by_key(8, |p| std::cmp::Reverse(p.1));
                    top.truncate(8);
                }
                top.sort_unstable_by_key(|p| std::cmp::Reverse(p.1));
                ctl.update(|p| {
                    p.files = idx.stats.files;
                    p.folders = idx.stats.folders;
                    p.bytes = observed;
                    p.skipped = idx.stats.skipped + idx.stats.errors;
                    p.current = clean_path(&scratch.path);
                    p.buckets = top
                        .into_iter()
                        .map(|(id, size)| {
                            (
                                if id == home {
                                    "根目录文件".into()
                                } else {
                                    idx.name(id).to_string_lossy().into_owned()
                                },
                                size,
                            )
                        })
                        .collect();
                });
                last = Instant::now();
            }
            b.clear();
            spares.push(scratch);
        }
        drop(send);
        Ok(())
    })
}

fn aggregate(idx: &mut Index, ctl: &Control) -> Result<()> {
    for i in (1..idx.nodes.len()).rev() {
        if i & 16383 == 0 {
            ctl.check()?;
        }
        let child = idx.nodes[i];
        let parent = &mut idx.nodes[child.parent as usize];
        parent.size = parent.size.saturating_add(child.bytes(Space::Logical));
        parent.allocated = parent
            .allocated
            .saturating_add(child.bytes(Space::Allocated));
        parent.mtime_ns = parent.mtime_ns.max(child.mtime_ns);
        parent.atime = parent.atime.max(child.atime);
        parent.flags |= child.flags & PARTIAL;
        if child.flags & (LINKED | PROTECTED | CONTAINS_LOCKED | SPECIAL) != 0 {
            parent.flags |= CONTAINS_LOCKED;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_mount_is_independent_but_overlapping_subfolders_are_not() {
        let root = Path::new("disk");
        let nested = root.join("mount");
        assert!(!same_tree(root, 1, 2, &nested, 2, 2));
        assert!(same_tree(root, 1, 2, &nested, 1, 3));
        assert!(same_tree(root, 1, 2, Path::new("alias"), 1, 2));
    }
}
