use crate::index::{DIR, Entry, PROTECTED, SPECIAL, push_name};
use crate::{Control, Result};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::path::Path;

#[cfg(unix)]
mod posix;
#[cfg(unix)]
pub(crate) use posix::*;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub(crate) use win::*;

#[derive(Default)]
pub(crate) struct Batch {
    pub entries: Vec<Entry>,
    pub names: Vec<u8>,
    pub excluded: u64,
    pub errors: u64,
    pub issue: Option<String>,
}

impl Batch {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.names.clear();
        self.excluded = 0;
        self.errors = 0;
        self.issue = None;
        // Do not pin a huge single-directory allocation on every worker.
        if self.entries.capacity() > 32_768 {
            self.entries = Vec::new();
        }
        if self.names.capacity() > 2_097_152 {
            self.names = Vec::new();
        }
    }
    pub fn error(&mut self, e: impl std::fmt::Display) {
        self.errors += 1;
        if self.issue.is_none() {
            self.issue = Some(e.to_string());
        }
    }
    pub fn add(&mut self, name: &OsStr, mut e: Entry) -> Result<()> {
        if e.is_dir() {
            let b = name.as_encoded_bytes();
            if omitted(b) {
                self.excluded += 1;
                return Ok(());
            }
            if sensitive_name(b) {
                e.flags |= PROTECTED;
            }
        }
        push_name(&mut self.names, name, &mut e)?;
        self.entries.push(e);
        Ok(())
    }
}

fn omitted(name: &[u8]) -> bool {
    name.eq_ignore_ascii_case(b"$recycle.bin")
        || name.eq_ignore_ascii_case(b"system volume information")
        || name.eq_ignore_ascii_case(b".trashes")
        || name.eq_ignore_ascii_case(b".trash")
        || name.starts_with(b".Trash-")
}

fn sensitive_name(name: &[u8]) -> bool {
    [
        b".ssh".as_slice(),
        b".gnupg",
        b".aws",
        b".kube",
        b".config",
        b".azure",
        b".password-store",
        b".mozilla",
        b".pki",
        b".docker",
        b".git",
        b".svn",
        b"keychains",
        b".Trash",
        b".Trash-1000",
    ]
    .iter()
    .any(|n| name.eq_ignore_ascii_case(n))
}

/// Includes the case where a user selected a folder *inside* a protected tree.
pub(crate) fn protected_root(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().as_encoded_bytes();
        omitted(name) || sensitive_name(name)
    }) || protected_system_path(path)
}

pub(crate) fn root_info(path: &Path) -> io::Result<(u64, Entry)> {
    let md = fs::symlink_metadata(path)?;
    if !md.is_dir() || is_link(&md) {
        return Err(io::Error::other("请选择真实的本地文件夹"));
    }
    let (volume, mut e) = metadata_at(path, &md)?;
    e.flags |= DIR;
    if protected_root(path) {
        e.flags |= PROTECTED;
    }
    Ok((volume, e))
}

/// Used both as a conservative fallback and for portable scan comparisons.
pub(crate) fn portable(path: &Path, volume: u64, batch: &mut Batch, ctl: &Control) -> Result<()> {
    let reader = fs::read_dir(path)?;
    for (n, child) in reader.enumerate() {
        if n & 255 == 0 {
            ctl.check()?;
        }
        let child = match child {
            Ok(c) => c,
            Err(e) => {
                batch.error(e);
                continue;
            }
        };
        let md = match child.metadata() {
            Ok(m) => m,
            Err(e) => {
                batch.error(e);
                continue;
            }
        };
        if is_link(&md) || !(md.is_dir() || md.is_file()) {
            batch.excluded += 1;
            continue;
        }
        #[cfg(unix)]
        let info = from_metadata(&md);
        #[cfg(windows)]
        let info = match metadata_at(&child.path(), &md) {
            Ok(info) => info,
            Err(e) => {
                batch.error(e);
                continue;
            }
        };
        if info.0 != volume {
            batch.excluded += 1;
            continue;
        }
        batch.add(&child.file_name(), info.1)?;
    }
    Ok(())
}

pub(crate) fn checked_file(path: &Path, volume: u64, expected: &Entry) -> io::Result<File> {
    let file = open_regular(path)?;
    check_file(&file, volume, expected)?;
    Ok(file)
}

pub(crate) fn check_file(file: &File, volume: u64, expected: &Entry) -> io::Result<()> {
    let (dev, e) = handle_info(file)?;
    if dev != volume
        || e.is_dir()
        || e.flags & (SPECIAL | PROTECTED) != 0
        || e.size != expected.size
        || e.mtime_ns != expected.mtime_ns
        || e.file_id != expected.file_id
    {
        return Err(io::Error::other("文件内容或标识已发生变化"));
    }
    Ok(())
}
