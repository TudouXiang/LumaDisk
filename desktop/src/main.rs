#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assistant;
mod native;
mod session;
mod shell;
use lumadisk_core::{DuplicateGroup, Id, Index, Query, Row, Segment, Space};
use native::Drive;
use serde::Serialize;
use session::{Page, Reply, Review, Session, Status, explain, page};
use std::io::Read;
use std::path::PathBuf;
use tauri::State;

async fn worker<T: Send + 'static>(work: impl FnOnce() -> Reply<T> + Send + 'static) -> Reply<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(explain)?
}

#[tauri::command]
async fn drives(state: State<'_, Session>) -> Reply<Vec<Drive>> {
    let drives = worker(native::list_drives).await?;
    state.set_drives(drives.clone());
    Ok(drives)
}
#[tauri::command]
fn status(app: tauri::AppHandle, state: State<'_, Session>, following: Option<u64>) -> Status {
    let status = state.status_for(following);
    shell::update(&app, &status);
    if !status.progress_only
        && let Some(job) = &status.job
    {
        state.on_finish(job.id, move || shell::completed(app));
    }
    status
}
#[tauri::command]
fn scan_drives(state: State<'_, Session>, keys: Vec<String>, workers: usize) -> Reply<u64> {
    state.scan_drives(&keys, workers)
}
#[tauri::command]
fn rescan(state: State<'_, Session>, workers: usize) -> Reply<u64> {
    state.rescan(workers)
}
#[tauri::command]
async fn pick_folders(
    window: tauri::WebviewWindow,
    state: State<'_, Session>,
    workers: usize,
) -> Reply<Option<u64>> {
    let Some(items) = rfd::AsyncFileDialog::new()
        .set_parent(&window)
        .set_title("选择一个或多个文件夹")
        .pick_folders()
        .await
    else {
        return Ok(None);
    };
    state
        .start_scan(
            items.into_iter().map(|h| h.path().to_path_buf()).collect(),
            workers,
        )
        .map(Some)
}
#[tauri::command]
fn duplicates(state: State<'_, Session>, generation: u64, minimum: u64) -> Reply<u64> {
    state.start_duplicates(generation, minimum)
}
#[tauri::command]
fn control(state: State<'_, Session>, id: u64, op: String) -> Reply<()> {
    state.control(id, &op)
}
#[tauri::command]
fn clear_index(state: State<'_, Session>) -> Reply<()> {
    state.clear()
}

#[derive(Serialize)]
struct Folder {
    chart: Segment,
    crumbs: Vec<Row>,
    folder: Row,
}

#[tauri::command]
async fn folder(state: State<'_, Session>, generation: u64, id: Id, space: Space) -> Reply<Folder> {
    let snap = state.snapshot(generation)?;
    worker(move || {
        let idx = &snap.index;
        Ok(Folder {
            chart: idx.chart(id, space).map_err(explain)?,
            crumbs: idx.rows(&idx.lineage(id), false).map_err(explain)?,
            folder: idx.row(id, true).map_err(explain)?,
        })
    })
    .await
}
#[tauri::command]
async fn entries(
    state: State<'_, Session>,
    generation: u64,
    query: Query,
    offset: usize,
    limit: usize,
) -> Reply<Page> {
    let snap = state.snapshot(generation)?;
    worker(move || snap.page(query, offset, limit)).await
}
#[tauri::command]
fn details(state: State<'_, Session>, generation: u64, ids: Vec<Id>) -> Reply<Vec<Row>> {
    if ids.len() > 256 {
        return Err("请分页读取".into());
    }
    state
        .snapshot(generation)?
        .index
        .rows(&ids, true)
        .map_err(explain)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    id: usize,
    size: u64,
    extra_bytes: u64,
    members: Page,
}
#[derive(Serialize)]
struct GroupPage {
    total: usize,
    groups: Vec<Group>,
}
// Groups arrive with linked files first, then newest to oldest. Present the
// keeper first even when it would otherwise be on a later page.
fn keeper(index: &Index, g: &DuplicateGroup, oldest: bool) -> Id {
    let first = g.files[0];
    if oldest
        && index
            .entry(first)
            .is_some_and(|e| e.lock_reason().is_none())
    {
        *g.files.last().unwrap()
    } else {
        first
    }
}

fn members(
    index: &Index,
    g: &DuplicateGroup,
    oldest: bool,
    offset: usize,
    limit: usize,
) -> Reply<Page> {
    let keep = keeper(index, g, oldest);
    if keep == g.files[0] {
        return page(index, &g.files, offset, limit, true);
    }
    let total = g.files.len();
    let offset = offset.min(total);
    let ids: Vec<_> = g
        .files
        .iter()
        .rev()
        .skip(offset)
        .take(limit)
        .copied()
        .collect();
    let items = index.rows(&ids, true).map_err(explain)?;
    Ok(Page {
        total,
        offset,
        items,
    })
}

#[tauri::command]
async fn groups(
    state: State<'_, Session>,
    generation: u64,
    offset: usize,
    limit: usize,
    oldest: bool,
) -> Reply<GroupPage> {
    let (snap, dupes) = state.matched(generation)?;
    worker(move || {
        let mut groups = Vec::new();
        for (id, g) in dupes
            .groups
            .iter()
            .enumerate()
            .skip(offset)
            .take(limit.clamp(1, 32))
        {
            groups.push(Group {
                id,
                size: g.size,
                extra_bytes: g.extra_bytes(),
                members: members(&snap.index, g, oldest, 0, 8)?,
            });
        }
        Ok(GroupPage {
            total: dupes.groups.len(),
            groups,
        })
    })
    .await
}
#[tauri::command]
fn group_members(
    state: State<'_, Session>,
    generation: u64,
    group: usize,
    offset: usize,
    oldest: bool,
) -> Reply<Page> {
    let (snap, dupes) = state.matched(generation)?;
    let g = dupes.groups.get(group).ok_or("重复文件组已失效")?;
    members(&snap.index, g, oldest, offset, 64)
}

#[derive(Serialize)]
struct Suggested {
    ids: Vec<Id>,
    keepers: Vec<Id>,
    truncated: bool,
}
#[tauri::command]
async fn suggest(
    state: State<'_, Session>,
    generation: u64,
    policy: String,
    group: Option<usize>,
) -> Reply<Suggested> {
    let (snap, dupes) = state.matched(generation)?;
    worker(move || {
        let mut ids = Vec::new();
        let mut keepers = Vec::new();
        let mut truncated = false;
        let groups = match group {
            Some(position) => {
                std::slice::from_ref(dupes.groups.get(position).ok_or("重复文件组已失效")?)
            }
            None => dupes.groups.as_slice(),
        };
        'outer: for g in groups {
            let only = &snap.index;
            if g.removable == 0 {
                continue;
            }
            if ids.len() == 20_000 {
                truncated = true;
                break;
            }
            let keep = keeper(only, g, policy == "oldest");
            keepers.push(keep);
            for &id in &g.files {
                if id != keep && only.entry(id).is_some_and(|e| e.lock_reason().is_none()) {
                    if ids.len() == 20_000 {
                        truncated = true;
                        break 'outer;
                    }
                    ids.push(id);
                }
            }
        }
        Ok(Suggested {
            ids,
            keepers,
            truncated,
        })
    })
    .await
}

#[tauri::command]
async fn review(state: State<'_, Session>, generation: u64, ids: Vec<Id>) -> Reply<Review> {
    let session = state.inner().clone();
    worker(move || session.review(generation, ids)).await
}
#[tauri::command]
fn recycle(state: State<'_, Session>, generation: u64, token: u64) -> Reply<u64> {
    state.start_cleanup(generation, token)
}
#[tauri::command]
async fn reveal(state: State<'_, Session>, generation: u64, id: Id) -> Reply<()> {
    let snap = state.snapshot(generation)?;
    worker(move || {
        let path = snap.index.path(id).ok_or("无法定位此项目")?;
        native::reveal(&path)
    })
    .await
}

#[tauri::command]
async fn preview(
    state: State<'_, Session>,
    generation: u64,
    id: Id,
) -> Reply<tauri::ipc::Response> {
    let snap = state.snapshot(generation)?;
    let data = worker(move || {
        let entry = snap.index.get(id).map_err(explain)?;
        let name = std::path::Path::new(snap.index.name(id));
        let ext = name
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let max = match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" => 12 * 1024 * 1024,
            "mp4" | "webm" | "mp3" | "wav" | "ogg" | "m4a" => 32 * 1024 * 1024,
            "txt" | "log" | "md" | "csv" | "json" | "rs" | "toml" | "yaml" | "yml" | "ts"
            | "js" | "py" | "css" => 64 * 1024,
            _ => return Err("此文件类型仅显示属性".into()),
        };
        if max > 64 * 1024 && entry.size > max {
            return Err("文件较大，请在文件管理器中预览".into());
        }
        let f = snap.index.open_for_preview(id).map_err(explain)?;
        let mut data = Vec::with_capacity(entry.size.min(max) as usize);
        f.take(max).read_to_end(&mut data).map_err(explain)?;
        Ok(data)
    })
    .await?;
    Ok(tauri::ipc::Response::new(data))
}

fn main() {
    let session = Session::default();
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--scan")) {
        let paths: Vec<PathBuf> = args.map(PathBuf::from).collect();
        if !paths.is_empty() {
            let _ = session.start_scan(paths, 0);
        }
    }
    tauri::Builder::default()
        .manage(session)
        .manage(assistant::Assistant::default())
        .manage(shell::WindowPolicy::default())
        .setup(shell::setup)
        .on_window_event(shell::window_event)
        .invoke_handler(tauri::generate_handler![
            shell::window_policy,
            shell::window_theme,
            shell::hide_to_tray,
            shell::quit_app,
            assistant::ai_configure,
            assistant::ai_forget,
            assistant::ai_preview,
            assistant::ai_ask,
            assistant::ai_stop,
            drives,
            status,
            scan_drives,
            pick_folders,
            rescan,
            duplicates,
            control,
            clear_index,
            folder,
            entries,
            details,
            groups,
            group_members,
            suggest,
            review,
            recycle,
            reveal,
            preview
        ])
        .build(tauri::generate_context!())
        .expect("could not start LumaDisk")
        .run(shell::run_event);
}
