use super::*;
use crate::index::{LINKED, nanos};
use std::fs::{Metadata, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

#[derive(Default)]
pub(crate) struct Reader {}

impl Reader {
    pub fn list(
        &mut self,
        path: &Path,
        volume: u64,
        expected: &Entry,
        batch: &mut Batch,
        ctl: &Control,
        _portable: bool,
    ) -> Result<()> {
        let md = fs::symlink_metadata(path)?;
        if md.dev() != volume
            || md.ino() != expected.file_id
            || !md.is_dir()
            || md.file_type().is_symlink()
        {
            return Err(io::Error::other("目录已更改").into());
        }
        portable(path, volume, batch, ctl)
    }
}

pub(crate) fn protected_system_path(path: &Path) -> bool {
    // A temporary sandbox selected directly on macOS lives under /private/var.
    if path.starts_with("/private/var/folders") && path.components().any(|c| c.as_os_str() == "T") {
        return false;
    }
    [
        "/bin",
        "/boot",
        "/dev",
        "/etc",
        "/lib",
        "/lib64",
        "/proc",
        "/root",
        "/sbin",
        "/sys",
        "/usr",
        "/var",
        "/run",
        "/System",
        "/Library",
        "/Applications",
        "/private/etc",
        "/private/var",
    ]
    .iter()
    .any(|p| path.starts_with(p))
        || path.ends_with(".local/share/Trash")
        || path.components().any(|part| {
            part.as_os_str() == "Trash" && path.to_string_lossy().contains("/.local/share/Trash")
        })
}

pub(crate) fn is_link(md: &Metadata) -> bool {
    md.file_type().is_symlink()
}

pub(crate) fn from_metadata(md: &Metadata) -> (u64, Entry) {
    let flags = if md.is_dir() {
        DIR
    } else if !md.is_file() {
        SPECIAL
    } else if md.nlink() > 1 {
        LINKED
    } else {
        0
    };
    (
        md.dev(),
        Entry {
            flags,
            file_id: md.ino(),
            size: if md.is_dir() { 0 } else { md.len() },
            allocated: if md.is_dir() {
                0
            } else {
                md.blocks().saturating_mul(512)
            },
            mtime_ns: md.modified().map(nanos).unwrap_or_default(),
            atime: md.atime().clamp(0, u32::MAX as i64) as u32,
            ..Entry::default()
        },
    )
}

pub(crate) fn metadata_at(_path: &Path, md: &Metadata) -> io::Result<(u64, Entry)> {
    Ok(from_metadata(md))
}
pub(crate) fn handle_info(file: &File) -> io::Result<(u64, Entry)> {
    Ok(from_metadata(&file.metadata()?))
}

pub(crate) fn open_regular(path: &Path) -> io::Result<File> {
    // O_NONBLOCK prevents a file replaced by a FIFO from hanging a scan.
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}
