//! Native window and tray. Menu actions never accept paths or perform cleanup.
use crate::session::{Kind, Reply, Session, Status, explain};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
};
use tauri::{
    AppHandle, Emitter, Manager, State, Theme, WindowEvent, Wry,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

#[derive(Default)]
pub struct WindowPolicy {
    to_tray: AtomicBool,
    pending: AtomicBool,
}
struct Tray {
    icon: TrayIcon<Wry>,
    status: MenuItem<Wry>,
    pick: MenuItem<Wry>,
    rescan: MenuItem<Wry>,
    pause: MenuItem<Wry>,
    stop: MenuItem<Wry>,
    last: Mutex<Option<MenuState>>,
}
#[derive(PartialEq, Eq, Clone)]
struct MenuState {
    text: String,
    idle: bool,
    can_rescan: bool,
    can_pause: bool,
    paused: bool,
    can_stop: bool,
}
impl MenuState {
    fn new(s: &Status) -> Self {
        let (text, paused, can_pause, can_stop) = if let Some(job) = &s.job {
            let p = &job.progress;
            let label = match job.kind {
                Kind::Scan => "正在扫描",
                Kind::Duplicates => "正在查重",
                Kind::Cleanup => "正在核对与回收",
            };
            let label = if p.cancelling {
                "正在停止"
            } else if p.paused {
                "已暂停"
            } else {
                label
            };
            let text = if p.total > 0 {
                format!(
                    "{label} · {}%",
                    p.done
                        .saturating_mul(100)
                        .checked_div(p.total)
                        .unwrap_or(0)
                        .min(100)
                )
            } else if p.files > 999 {
                format!("{label} · {} 千个文件", p.files / 1000)
            } else {
                label.into()
            };
            (
                text,
                p.paused,
                job.kind != Kind::Cleanup && !p.cancelling,
                !p.cancelling,
            )
        } else {
            let label = match &s.last {
                Some(end) if end.cancelled => "任务已取消",
                Some(end)
                    if end.error.is_some()
                        || end.report.as_ref().is_some_and(|r| r.stopped.is_some()) =>
                {
                    "任务已停止 · 查看详情"
                }
                Some(end) => match end.kind {
                    Kind::Cleanup => "清理完成",
                    Kind::Duplicates => "查重完成",
                    Kind::Scan => "扫描完成",
                },
                None => "就绪",
            };
            (label.into(), false, false, false)
        };
        Self {
            text,
            paused,
            can_pause,
            can_stop,
            idle: s.job.is_none(),
            can_rescan: s.can_rescan && s.job.is_none(),
        }
    }
}

/// The WebView can be suspended while hidden. Update the native menu
/// independently, then wake the UI so it can display the latest result.
pub fn completed(app: AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        update(&handle, &handle.state::<Session>().status());
        let _ = handle.emit("luma-shell", "completed");
    });
}

pub fn update(app: &AppHandle, status: &Status) {
    let Some(t) = app.try_state::<Tray>() else {
        return;
    };
    let next = MenuState::new(status);
    let mut last = t.last.lock().unwrap();
    if last.as_ref() == Some(&next) {
        return;
    }
    let previous = last.replace(next.clone());
    drop(last);
    let new = next;
    if previous.as_ref().is_none_or(|old| old.text != new.text) {
        let _ = t.status.set_text(&new.text);
        let _ = t.icon.set_tooltip(Some(format!("LumaDisk · {}", new.text)));
    }
    if previous.as_ref().is_none_or(|old| old.idle != new.idle) {
        let _ = t.pick.set_enabled(new.idle);
    }
    if previous
        .as_ref()
        .is_none_or(|old| old.can_rescan != new.can_rescan)
    {
        let _ = t.rescan.set_enabled(new.can_rescan);
    }
    if previous
        .as_ref()
        .is_none_or(|old| old.can_pause != new.can_pause)
    {
        let _ = t.pause.set_enabled(new.can_pause);
    }
    if previous.as_ref().is_none_or(|old| old.paused != new.paused) {
        let _ = t.pause.set_text(if new.paused {
            "继续任务"
        } else {
            "暂停任务"
        });
    }
    if previous
        .as_ref()
        .is_none_or(|old| old.can_stop != new.can_stop)
    {
        let _ = t.stop.set_enabled(new.can_stop);
    }
}
fn summon(app: &AppHandle, action: &str) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit("luma-shell", action);
    }
}
fn needs_confirmation(app: &AppHandle) -> bool {
    app.state::<Session>().current_job().is_some()
        || app.state::<WindowPolicy>().pending.load(Relaxed)
}
fn dispatch(app: &AppHandle, action: &str) {
    match action {
        "pause" | "stop" => {
            let session = app.state::<Session>();
            if let Some(job) = session.current_job() {
                let op = if action == "stop" {
                    "cancel"
                } else if job.progress.paused {
                    "resume"
                } else {
                    "pause"
                };
                let _ = session.control(job.id, op);
            }
            update(app, &session.status());
            let _ = app.emit_to("main", "luma-shell", "sync");
        }
        "quit" if !needs_confirmation(app) => app.exit(0),
        "show" | "pick" | "rescan" | "preferences" | "quit" => summon(app, action),
        _ => (),
    }
}

#[cfg(target_os = "linux")]
fn tray_supported() -> bool {
    use gio::{BusType, DBusProxy, DBusProxyFlags, prelude::DBusProxyExt};
    DBusProxy::for_bus_sync(
        BusType::Session,
        DBusProxyFlags::DO_NOT_AUTO_START
            | DBusProxyFlags::DO_NOT_LOAD_PROPERTIES
            | DBusProxyFlags::DO_NOT_CONNECT_SIGNALS,
        None,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        gio::Cancellable::NONE,
    )
    .is_ok_and(|proxy| proxy.name_owner().is_some())
}
#[cfg(not(target_os = "linux"))]
fn tray_supported() -> bool {
    true
}

fn install(app: &AppHandle) -> tauri::Result<()> {
    let item =
        |id: &str, text: &str, enabled| MenuItem::with_id(app, id, text, enabled, None::<&str>);
    let status = item("status", "就绪", false)?;
    let show = item("show", "打开 LumaDisk", true)?;
    let pick = item("pick", "选择文件夹…", true)?;
    let rescan = item("rescan", "重新扫描", false)?;
    let pause = item("pause", "暂停任务", false)?;
    let stop = item("stop", "停止任务", false)?;
    let settings = item("preferences", "偏好设置…", true)?;
    let quit = item("quit", "退出 LumaDisk", true)?;
    let menu = Menu::with_items(
        app,
        &[
            &show,
            &status,
            &PredefinedMenuItem::separator(app)?,
            &pick,
            &rescan,
            &pause,
            &stop,
            &PredefinedMenuItem::separator(app)?,
            &settings,
            &quit,
        ],
    )?;
    let builder = TrayIconBuilder::with_id("luma-tray")
        .menu(&menu)
        .tooltip("LumaDisk")
        .show_menu_on_left_click(cfg!(target_os = "macos"));
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(tauri::include_image!("icons/tray-template.png"));
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(tauri::include_image!("icons/32x32.png"));
    let icon = builder
        .on_menu_event(|app, event| dispatch(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if cfg!(windows)
                && matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            {
                summon(tray.app_handle(), "show");
            }
        })
        .build(app)?;
    app.manage(Tray {
        icon,
        status,
        pick,
        rescan,
        pause,
        stop,
        last: Mutex::default(),
    });
    Ok(())
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let app = app.handle();
    if tray_supported() && install(app).is_ok() {
        update(app, &app.state::<Session>().status());
    }
    #[cfg(windows)]
    if let Some(window) = app.get_webview_window("main")
        && let Ok(hwnd) = window.hwnd()
    {
        use windows::Win32::Graphics::Dwm::{
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
        };
        let corner = DWMWCP_ROUND;
        // SAFETY: the HWND belongs to this window. DWM synchronously copies
        // one typed preference, ignored on systems predating Windows 11.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner).cast(),
                size_of_val(&corner) as u32,
            )
        };
    }
    Ok(())
}
#[tauri::command]
pub fn window_policy(
    app: AppHandle,
    policy: State<'_, WindowPolicy>,
    to_tray: bool,
    pending: bool,
) -> bool {
    let tray = app.try_state::<Tray>().is_some();
    policy.to_tray.store(tray && to_tray, Relaxed);
    policy.pending.store(pending, Relaxed);
    tray
}
#[tauri::command]
pub fn window_theme(app: AppHandle, mode: String) {
    let value = match mode.as_str() {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    app.set_theme(value);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_theme(value);
    }
}
#[tauri::command]
pub fn hide_to_tray(app: AppHandle) -> Reply<()> {
    if app.try_state::<Tray>().is_none() || !tray_supported() {
        return Err("当前桌面未提供系统托盘".into());
    }
    app.get_webview_window("main")
        .ok_or("找不到主窗口")?
        .hide()
        .map_err(explain)
}
#[tauri::command]
pub fn quit_app(app: AppHandle) -> Reply<()> {
    let session = app.state::<Session>();
    if let Some(job) = session.current_job() {
        if job.kind == Kind::Cleanup {
            return Err("请等待回收操作结束，再退出应用".into());
        }
        session.control(job.id, "cancel")?;
    }
    app.exit(0);
    Ok(())
}
pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    let app = window.app_handle();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let policy = app.state::<WindowPolicy>();
            if policy.to_tray.load(Relaxed) && tray_supported() && window.hide().is_ok() {
                api.prevent_close();
            } else if needs_confirmation(app) {
                api.prevent_close();
                summon(app, "close");
            }
        }
        WindowEvent::Destroyed => app.state::<Session>().close(),
        _ => (),
    }
}
pub fn run_event(app: &AppHandle, event: tauri::RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => summon(app, "show"),
        tauri::RunEvent::ExitRequested { api, code, .. }
            if app
                .state::<Session>()
                .current_job()
                .is_some_and(|j| j.kind == Kind::Cleanup)
                || (code.is_none()
                    && needs_confirmation(app)
                    && app.get_webview_window("main").is_some()) =>
        {
            api.prevent_exit();
            summon(app, "quit");
        }
        _ => (),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Live;
    use lumadisk_core::Progress;

    #[test]
    fn menu_follows_job_state_and_keeps_cleanup_unpausable() {
        let mut s = Session::default().status();
        let empty = MenuState::new(&s);
        assert!(empty.idle && !empty.can_rescan && !empty.can_pause && !empty.can_stop);
        s.can_rescan = true;
        assert!(MenuState::new(&s).can_rescan);
        s.job = Some(Live {
            id: 1,
            kind: Kind::Scan,
            progress: Progress {
                current: "private/path".into(),
                files: 5000,
                ..Default::default()
            },
        });
        let scanning = MenuState::new(&s);
        assert!(!scanning.idle && !scanning.can_rescan && scanning.can_stop && scanning.can_pause);
        assert!(!scanning.text.contains("private"));
        s.job.as_mut().unwrap().progress.paused = true;
        assert!(MenuState::new(&s).paused);
        s.job.as_mut().unwrap().progress.cancelling = true;
        let stopping = MenuState::new(&s);
        assert!(!stopping.can_pause && !stopping.can_stop);
        s.job = Some(Live {
            id: 2,
            kind: Kind::Cleanup,
            progress: Progress::default(),
        });
        let recycling = MenuState::new(&s);
        assert!(!recycling.can_pause && recycling.can_stop);
    }
}
