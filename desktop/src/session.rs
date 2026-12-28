use crate::native::{Drive, Recycler};
use lumadisk_core::{
    Activity, CleanupPlan, CleanupReport, Control, DigestCache, DuplicateOptions, DuplicateStats,
    Duplicates, Error, Id, Index, Progress, Query, Row, ScanOptions, ScanStats, clean_path,
    find_duplicates, scan,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

pub type Reply<T> = std::result::Result<T, String>;
pub fn explain(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Scan,
    Duplicates,
    Cleanup,
}
struct Job {
    id: u64,
    kind: Kind,
    control: Arc<Control>,
    on_finish: Option<Box<dyn FnOnce() + Send>>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Completion {
    pub id: u64,
    pub kind: Kind,
    pub error: Option<String>,
    pub cancelled: bool,
    pub report: Option<CleanupReport>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub id: u64,
    pub kind: Kind,
    pub progress: Progress,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub generation: u64,
    pub home: Id,
    pub roots: Vec<String>,
    pub size: u64,
    pub allocated: u64,
    pub stats: ScanStats,
    pub duplicates: Option<DuplicateStats>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub job: Option<Live>,
    pub last: Option<Completion>,
    pub snapshot: Option<Summary>,
    pub can_rescan: bool,
    pub progress_only: bool,
}

#[cfg(test)]
mod tests;

struct CachedQuery {
    query: Query,
    rows: Arc<[Id]>,
    total: usize,
}
pub struct Snapshot {
    pub generation: u64,
    pub index: Index,
    pub scanned_at: u64,
    cache: Mutex<Option<CachedQuery>>,
}

impl Snapshot {
    pub fn page(&self, query: Query, offset: usize, limit: usize) -> Reply<Page> {
        let need = offset.saturating_add(limit.clamp(1, 256));
        let cached = self
            .cache
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| c.query == query && c.rows.len() >= need.min(c.total))
            .map(|c| (c.rows.clone(), c.total));
        let direct = query.folder.is_some();
        let (rows, total) = if let Some(hit) = cached {
            hit
        } else {
            // Cache several pages initially. Grow geometrically only if the
            // user keeps paging. The UI never needs a million fully sorted IDs.
            let window = need
                .max(512)
                .checked_next_power_of_two()
                .unwrap_or(usize::MAX);
            let (ids, total) = self.index.query_prefix(&query, window).map_err(explain)?;
            let rows: Arc<[Id]> = ids.into();
            *self.cache.lock().unwrap() = Some(CachedQuery {
                query,
                rows: rows.clone(),
                total,
            });
            (rows, total)
        };
        let mut result = page(&self.index, &rows, offset, limit, !direct)?;
        result.total = total;
        Ok(result)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<Row>,
}

pub fn page(index: &Index, ids: &[Id], offset: usize, limit: usize, paths: bool) -> Reply<Page> {
    let offset = offset.min(ids.len());
    let end = (offset + limit.clamp(1, 256)).min(ids.len());
    let items = index.rows(&ids[offset..end], paths).map_err(explain)?;
    Ok(Page {
        total: ids.len(),
        offset,
        items,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub token: u64,
    pub ids: Vec<Id>,
    pub bytes: u64,
    pub duplicate_checks: usize,
}

#[derive(Default)]
struct Inner {
    serial: u64,
    roots: Vec<PathBuf>,
    drives: Vec<Drive>,
    last: Option<Completion>,
    snapshot: Option<Arc<Snapshot>>,
    dupes: Option<Arc<Duplicates>>,
    // Cleanup must cover earlier matches even after the display filter changes.
    known: Option<Arc<Duplicates>>,
    review: Option<(u64, CleanupPlan)>,
    job: Option<Job>,
    workers: usize,
}

impl Inner {
    fn idle(&self) -> Reply<()> {
        if self.job.is_some() {
            Err("已有任务在进行，请等待或停止当前任务".into())
        } else {
            Ok(())
        }
    }
    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
    fn snapshot(&self, generation: u64) -> Reply<Arc<Snapshot>> {
        self.snapshot
            .as_ref()
            .filter(|s| s.generation == generation)
            .cloned()
            .ok_or_else(|| "扫描结果已更新，请重新选择".into())
    }
    fn begin(&mut self, kind: Kind) -> Reply<(u64, Arc<Control>)> {
        self.idle()?;
        let id = self.next();
        let control = Arc::<Control>::default();
        control.stage(
            match kind {
                Kind::Scan => Activity::Walking,
                Kind::Duplicates => Activity::Grouping,
                Kind::Cleanup => Activity::Checking,
            },
            0,
        );
        self.review = None;
        self.job = Some(Job {
            id,
            kind,
            control: control.clone(),
            on_finish: None,
        });
        Ok((id, control))
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<Inner>,
    digests: Mutex<DigestCache>,
}

#[derive(Clone, Default)]
pub struct Session(Arc<Shared>);

enum Output {
    Scanned(Index, usize),
    Matched(Arc<Duplicates>, Arc<Duplicates>),
    Cleaned(CleanupReport),
}
/// A completed scan fixes the set of file IDs. Reuse its most inclusive
/// match set. If a read failed in both passes, keep every old group with
/// missing IDs as an additional constraint. This runs outside the state lock.
fn known_matches(previous: Option<Arc<Duplicates>>, current: &Arc<Duplicates>) -> Arc<Duplicates> {
    let Some(old) = previous else {
        return current.clone();
    };
    if current.stats.skipped == 0 && current.stats.minimum <= old.stats.minimum {
        return current.clone();
    }
    if old.stats.skipped == 0 && old.stats.minimum <= current.stats.minimum {
        return old;
    }
    let mut seen = std::collections::HashSet::new();
    for g in &current.groups {
        seen.extend(g.files.iter().copied());
    }
    let mut groups = current.groups.clone();
    for g in &old.groups {
        if g.files.iter().any(|id| !seen.contains(id)) {
            seen.extend(g.files.iter().copied());
            groups.push(g.clone());
        }
    }
    Arc::new(Duplicates {
        groups,
        // Internal coverage only. The UI always reads the current pass.
        stats: DuplicateStats {
            minimum: current.stats.minimum.min(old.stats.minimum),
            skipped: 1,
            ..Default::default()
        },
    })
}

impl Session {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.state.lock().unwrap()
    }
    pub fn set_drives(&self, drives: Vec<Drive>) {
        self.inner().drives = drives;
    }
    pub fn snapshot(&self, generation: u64) -> Reply<Arc<Snapshot>> {
        self.inner().snapshot(generation)
    }
    pub fn matched(&self, generation: u64) -> Reply<(Arc<Snapshot>, Arc<Duplicates>)> {
        let state = self.inner();
        let snapshot = state.snapshot(generation)?;
        Ok((snapshot, state.dupes.clone().ok_or("请先查找重复文件")?))
    }
    pub fn current_job(&self) -> Option<Live> {
        self.inner().job.as_ref().map(|j| Live {
            id: j.id,
            kind: j.kind,
            progress: j.control.progress(),
        })
    }
    /// Notify a native host once, even if the job ended between the initial
    /// status request and listener registration. No idle polling is needed.
    pub fn on_finish(&self, id: u64, notify: impl FnOnce() + Send + 'static) {
        let mut state = self.inner();
        if let Some(job) = state.job.as_mut().filter(|job| job.id == id) {
            if job.on_finish.is_none() {
                job.on_finish = Some(Box::new(notify));
            }
        } else {
            drop(state);
            notify();
        }
    }

    pub fn status(&self) -> Status {
        self.status_for(None)
    }
    pub fn status_for(&self, following: Option<u64>) -> Status {
        let state = self.inner();
        let job = state.job.as_ref().map(|j| Live {
            id: j.id,
            kind: j.kind,
            progress: j.control.progress(),
        });
        if let Some(id) = following
            && job.as_ref().is_some_and(|live| live.id == id)
        {
            return Status {
                job,
                last: None,
                snapshot: None,
                can_rescan: !state.roots.is_empty(),
                progress_only: true,
            };
        }
        let snapshot = state.snapshot.as_ref().map(|s| {
            let home = s.index.home();
            let root = s.index.entry(home).unwrap();
            Summary {
                generation: s.generation,
                home,
                roots: s.index.roots().map(clean_path).collect(),
                size: root.size,
                allocated: root.allocated,
                stats: s.index.stats.clone(),
                duplicates: state.dupes.as_ref().map(|d| d.stats.clone()),
            }
        });
        Status {
            progress_only: false,
            job,
            last: state.last.clone(),
            snapshot,
            can_rescan: !state.roots.is_empty(),
        }
    }

    fn launch(
        &self,
        id: u64,
        job: impl FnOnce() -> lumadisk_core::Result<Output> + Send + 'static,
    ) -> Reply<u64> {
        let session = self.clone();
        let result = std::thread::Builder::new()
            .name(format!("lumadisk-{id}"))
            .spawn(move || {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                    .unwrap_or_else(|_| Err(Error::Invalid("后台任务意外终止，请重新扫描".into())));
                let mut state = session.inner();
                let Some(active) = state.job.take() else {
                    return;
                };
                let mut last = Completion {
                    id,
                    kind: active.kind,
                    cancelled: false,
                    error: None,
                    report: None,
                };
                match outcome {
                    Ok(Output::Scanned(index, workers)) => {
                        state.roots = index.roots().map(PathBuf::from).collect();
                        state.snapshot = Some(Arc::new(Snapshot {
                            generation: id,
                            scanned_at: lumadisk_core::now_seconds(),
                            index,
                            cache: Mutex::new(None),
                        }));
                        state.dupes = None;
                        state.known = None;
                        state.workers = workers;
                    }
                    Ok(Output::Matched(dupes, known)) => {
                        state.dupes = Some(dupes);
                        state.known = Some(known);
                    }
                    Ok(Output::Cleaned(report)) => {
                        if report.moved != 0 {
                            state.snapshot = None;
                            state.dupes = None;
                            state.known = None;
                        }
                        last.report = Some(report);
                    }
                    Err(Error::Cancelled) => last.cancelled = true,
                    Err(e) => last.error = Some(explain(e)),
                }
                state.last = Some(last);
                drop(state);
                if let Some(notify) = active.on_finish {
                    notify();
                }
            });
        if let Err(e) = result {
            self.inner().job = None;
            return Err(explain(e));
        }
        Ok(id)
    }

    pub fn scan_drives(&self, keys: &[String], workers: usize) -> Reply<u64> {
        let paths = {
            let state = self.inner();
            keys.iter()
                .map(|key| {
                    state
                        .drives
                        .iter()
                        .find(|d| d.key == *key)
                        .map(|d| d.path.clone())
                        .ok_or_else(|| "磁盘已变化，请刷新磁盘列表".to_string())
                })
                .collect::<Reply<Vec<_>>>()?
        };
        self.start_scan(paths, workers)
    }
    pub fn rescan(&self, workers: usize) -> Reply<u64> {
        let roots = self.inner().roots.clone();
        self.start_scan(roots, workers)
    }
    pub fn start_scan(&self, paths: Vec<PathBuf>, workers: usize) -> Reply<u64> {
        if paths.is_empty() {
            return Err("请选择至少一个位置".into());
        }
        let mut state = self.inner();
        let (id, ctl) = state.begin(Kind::Scan)?;
        let slow = paths.iter().any(|p| {
            state
                .drives
                .iter()
                .any(|d| p.starts_with(&d.path) && d.kind == "HDD")
        });
        let workers = if slow && workers == 0 {
            2
        } else {
            workers.min(16)
        };
        drop(state);
        self.launch(id, move || {
            let index = scan(
                &paths,
                &ScanOptions {
                    workers,
                    portable: false,
                },
                &ctl,
            )?;
            Ok(Output::Scanned(index, workers))
        })
    }

    pub fn start_duplicates(&self, generation: u64, minimum: u64) -> Reply<u64> {
        let mut state = self.inner();
        let snapshot = state.snapshot(generation)?;
        let (id, ctl) = state.begin(Kind::Duplicates)?;
        let workers = state.workers.min(6);
        let previous = state.known.clone();
        drop(state);
        let shared = self.0.clone();
        self.launch(id, move || {
            let mut cache = shared.digests.lock().unwrap_or_else(|err| err.into_inner());
            find_duplicates(
                &snapshot.index,
                &DuplicateOptions { minimum, workers },
                &ctl,
                &mut cache,
            )
            .map(|result| {
                let current = Arc::new(result);
                let known = known_matches(previous, &current);
                Output::Matched(current, known)
            })
        })
    }

    pub fn review(&self, generation: u64, ids: Vec<Id>) -> Reply<Review> {
        if ids.len() > 20_000 {
            return Err("一次最多核对 20,000 项，请分批处理".into());
        }
        let (snap, dupes, version) = {
            let state = self.inner();
            state.idle()?;
            (
                state.snapshot(generation)?,
                state.known.clone(),
                state.serial,
            )
        };
        let plan = CleanupPlan::prepare(&snap.index, dupes.as_deref(), &ids).map_err(explain)?;
        let mut state = self.inner();
        if state.serial != version {
            return Err("选择已更新，请重新核对".into());
        }
        let token = state.next();
        let review = Review {
            token,
            ids: plan.ids().to_vec(),
            bytes: plan.bytes(),
            duplicate_checks: plan.duplicate_checks(),
        };
        state.review = Some((token, plan));
        Ok(review)
    }
    pub fn start_cleanup(&self, generation: u64, token: u64) -> Reply<u64> {
        let mut state = self.inner();
        state.idle()?;
        let snapshot = state.snapshot(generation)?;
        if state.review.as_ref().is_none_or(|(t, _)| *t != token) {
            return Err("清理确认已失效，请重新核对".into());
        }
        let (_, plan) = state.review.take().unwrap();
        let (id, ctl) = state.begin(Kind::Cleanup)?;
        drop(state);
        self.launch(id, move || {
            let recycler = Recycler::new().map_err(Error::Invalid)?;
            plan.execute(&snapshot.index, &ctl, |p| recycler.recycle(p))
                .map(Output::Cleaned)
        })
    }
    pub fn control(&self, id: u64, op: &str) -> Reply<()> {
        let state = self.inner();
        let job = state
            .job
            .as_ref()
            .filter(|j| j.id == id)
            .ok_or("任务已结束")?;
        match op {
            "pause" if job.kind != Kind::Cleanup => job.control.pause(true),
            "resume" => job.control.pause(false),
            "cancel" => job.control.cancel(),
            _ => return Err("不支持的操作".into()),
        }
        Ok(())
    }
    pub fn close(&self) {
        if let Some(job) = self.inner().job.as_ref() {
            job.control.cancel();
        }
    }
    pub fn clear(&self) -> Reply<()> {
        let mut state = self.inner();
        state.idle()?;
        *state = Inner {
            serial: state.serial,
            drives: std::mem::take(&mut state.drives),
            ..Default::default()
        };
        self.0
            .digests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        Ok(())
    }
}
