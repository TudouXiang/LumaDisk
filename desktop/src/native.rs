use lumadisk_core::clean_path;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::{DiskKind, DiskRefreshKind, Disks};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub key: String,
    pub name: String,
    pub fs: String,
    pub kind: String,
    pub total: u64,
    pub available: u64,
    pub removable: bool,
    pub read_only: bool,
    #[serde(skip)]
    pub path: PathBuf,
}

pub fn list_drives() -> Result<Vec<Drive>, String> {
    let disks = Disks::new_with_refreshed_list_specifics(
        DiskRefreshKind::nothing().with_kind().with_storage(),
    )
    .map_err(|e| format!("无法读取磁盘列表 · {e}"))?;
    let mut drives = Vec::new();
    for d in &disks {
        let path = d.mount_point().to_path_buf();
        let key = clean_path(&path);
        let total = d.total_space();
        if total == 0 || !path.is_absolute() || drives.iter().any(|v: &Drive| v.path == path) {
            continue;
        }
        let fs = d.file_system().to_string_lossy().into_owned();
        if [
            "tmpfs",
            "devtmpfs",
            "proc",
            "squashfs",
            "sysfs",
            "autofs",
            "cgroup",
            "cgroup2",
            "devfs",
            "overlayfs",
            "fuse.portal",
        ]
        .contains(&fs.as_str())
        {
            continue;
        }
        #[cfg(target_os = "macos")]
        if path != Path::new("/") && !path.starts_with("/Volumes") {
            continue;
        }
        #[cfg(target_os = "linux")]
        if path.starts_with("/snap")
            || path.starts_with("/proc")
            || path.starts_with("/sys")
            || path.starts_with("/dev")
        {
            continue;
        }
        let label = d.name().to_string_lossy();
        let name = if label.trim().is_empty() || label.starts_with("/dev/") {
            if d.is_removable() {
                "可移动磁盘".to_string()
            } else {
                "本地磁盘".to_string()
            }
        } else {
            label.into_owned()
        };
        drives.push(Drive {
            key,
            name,
            fs,
            kind: match d.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => "HDD",
                DiskKind::Unknown(_) => "",
            }
            .into(),
            total,
            available: d.available_space().min(total),
            removable: d.is_removable(),
            read_only: d.is_read_only(),
            path,
        });
    }
    drives.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(drives)
}

pub fn reveal(path: &Path) -> Result<(), String> {
    let md = std::fs::symlink_metadata(path).map_err(|_| "项目已移走，请重新扫描".to_string())?;
    if md.is_symlink() {
        return Err("链接已变更，请重新扫描".into());
    }
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt;
        let mut builder = Command::new("explorer.exe");
        if path.parent().is_some() {
            builder.raw_arg("/select,");
        }
        builder.arg(clean_path(path)).spawn()
    };
    #[cfg(target_os = "macos")]
    let result = Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let result = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    let mut child = result.map_err(|e| format!("无法打开文件管理器 · {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
mod bin {
    use std::path::Path;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{
        BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource, KF_FLAG_DEFAULT,
        SHCreateItemFromParsingName, SHGetKnownFolderItem, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows::core::{HSTRING, Result as WinResult};

    pub struct Recycler {
        _private: std::marker::PhantomData<*const ()>,
    }

    impl Recycler {
        pub fn new() -> Result<Self, String> {
            // SAFETY: each cleanup executes on a new, dedicated thread. The
            // !Send marker ensures Drop balances COM on that same thread.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
                .map_err(|e| e.to_string())?;
            Ok(Self {
                _private: std::marker::PhantomData,
            })
        }
        fn move_item(&self, path: &Path) -> WinResult<IShellItem> {
            let original = lumadisk_core::clean_path(path);
            let name = HSTRING::from(original);
            // SAFETY: COM is initialized on this thread. All interface pointers
            // are typed, reference-counted and live through the synchronous call.
            // RecycleItem is distinct from RemoveItem. Do not fall back to delete.
            unsafe {
                let item: IShellItem = SHCreateItemFromParsingName(&name, None)?;
                let dest: IShellItem =
                    SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
                let source: ITransferSource =
                    item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
                source.RecycleItem(&item, &dest, TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32)
            }
        }
        pub fn recycle(&self, path: &Path) -> Result<(), String> {
            let text = lumadisk_core::clean_path(path);
            if text.starts_with(r"\\") || path.to_str().is_none() ||
               path.components().any(|p|matches!(p,std::path::Component::Normal(n) if n.to_string_lossy().ends_with(['.',' ']))) {
                return Err("Windows 回收站不支持此路径，已跳过".into());
            }
            self.move_item(path)
                .map_err(|e| format!("系统无法移入回收站 · {e}"))?;
            if path.try_exists().unwrap_or(true) {
                return Err("无法确认移入回收站，已停止后续操作".into());
            }
            Ok(())
        }
    }
    impl Drop for Recycler {
        fn drop(&mut self) {
            // SAFETY: paired with the successful call in new.
            unsafe { CoUninitialize() }
        }
    }
}

#[cfg(not(windows))]
mod bin {
    use std::path::Path;
    pub struct Recycler;
    impl Recycler {
        pub fn new() -> Result<Self, String> {
            Ok(Self)
        }
        #[cfg(target_os = "linux")]
        pub fn recycle(&self, path: &Path) -> Result<(), String> {
            use gio::prelude::FileExt;
            gio::File::for_path(path)
                .trash(gio::Cancellable::NONE)
                .map_err(|e| format!("此位置无法移入回收站 · {e}"))
        }
        #[cfg(target_os = "macos")]
        pub fn recycle(&self, path: &Path) -> Result<(), String> {
            use objc2_foundation::{NSFileManager, NSURL};
            objc2::rc::autoreleasepool(|_| {
                let url = if path.is_dir() {
                    NSURL::from_directory_path(path)
                } else {
                    NSURL::from_file_path(path)
                }
                .ok_or("路径无效")?;
                NSFileManager::defaultManager()
                    .trashItemAtURL_resultingItemURL_error(&url, None)
                    .map_err(|e| format!("此位置无法移入废纸篓 · {e}"))
            })
        }
    }
}
pub use bin::Recycler;

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "Opt-in native smoke test. Creates one disposable file in a temp directory and sends just it to the OS trash."]
    fn native_recycler_accepts_a_disposable_fixture() {
        let dir = tempfile::Builder::new()
            .prefix("lumadisk-test-")
            .tempdir()
            .unwrap();
        let path = dir
            .path()
            .canonicalize()
            .unwrap()
            .join("LumaDisk-recycle-check.txt");
        std::fs::write(&path, b"Temporary LumaDisk integration test.").unwrap();
        let bin = super::Recycler::new().unwrap();
        bin.recycle(&path).unwrap();
        assert!(!path.exists());
    }
}
