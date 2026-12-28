use super::*;
use crate::index::{LINKED, clean_path};
use std::ffi::OsString;
use std::fs::{Metadata, OpenOptions};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::*;

pub(crate) fn protected_system_path(path: &Path) -> bool {
    let s = clean_path(path).to_lowercase();
    let rel = s.get(3..).unwrap_or_default();
    let first = rel.split('\\').next().unwrap_or_default();
    matches!(
        first,
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "recovery"
            | "boot"
            | "efi"
            | "perflogs"
            | "msocache"
            | "windows.old"
            | "config.msi"
            | "system volume information"
            | "$recycle.bin"
    ) || (rel.contains(r"\appdata\") && !rel.contains(r"\appdata\local\temp\"))
        || rel.ends_with(r"\appdata")
        || rel.ends_with(r"\ntuser.dat")
        || rel.starts_with(r"users\default\")
        || rel == r"users\default"
}

pub(crate) fn is_link(md: &Metadata) -> bool {
    md.file_attributes()
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        != 0
}

fn ticks_ns(t: u64) -> u64 {
    t.saturating_sub(116_444_736_000_000_000)
        .saturating_mul(100)
}
fn flags(attrs: u32) -> u16 {
    let dir = if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
        DIR
    } else {
        0
    };
    dir | if attrs & FILE_ATTRIBUTE_SYSTEM != 0 && dir == 0 {
        PROTECTED
    } else {
        0
    }
}

pub(crate) fn handle_info(file: &File) -> io::Result<(u64, Entry)> {
    let mut data = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle stays alive and data is a writable structure of the requested type.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut data) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let attrs = data.dwFileAttributes;
    let time = |t: windows_sys::Win32::Foundation::FILETIME| {
        ticks_ns(((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64)
    };
    let mut flags = flags(attrs);
    if attrs
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        != 0
    {
        flags |= SPECIAL
    }
    if data.nNumberOfLinks > 1 && flags & DIR == 0 {
        flags |= LINKED
    }
    let size = if flags & DIR != 0 {
        0
    } else {
        ((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64
    };
    Ok((
        data.dwVolumeSerialNumber as u64,
        Entry {
            file_id: ((data.nFileIndexHigh as u64) << 32) | data.nFileIndexLow as u64,
            mtime_ns: time(data.ftLastWriteTime),
            atime: (time(data.ftLastAccessTime) / 1_000_000_000).min(u32::MAX as u64) as u32,
            size,
            allocated: size,
            flags,
            ..Entry::default()
        },
    ))
}

fn open_metadata(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}
pub(crate) fn metadata_at(path: &Path, md: &Metadata) -> io::Result<(u64, Entry)> {
    let f = open_metadata(path, FILE_READ_ATTRIBUTES)?;
    let (v, mut e) = handle_info(&f)?;
    if md.is_file() {
        let mut standard = FILE_STANDARD_INFO::default();
        // SAFETY: size and type agree with the FileStandardInfo selector.
        if unsafe {
            GetFileInformationByHandleEx(
                f.as_raw_handle(),
                FileStandardInfo,
                (&mut standard as *mut FILE_STANDARD_INFO).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
        } != 0
        {
            e.allocated = standard.AllocationSize.max(0) as u64;
        }
    }
    Ok((v, e))
}
pub(crate) fn open_regular(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// A fixed, aligned buffer is reused for every directory on this worker.
/// FileIdBothDirectoryInfo returns identity, sizes and times in one kernel call.
pub(crate) struct Reader {
    buffer: Box<[u64]>,
    ascii: [u8; 256],
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            buffer: vec![0u64; 8192].into_boxed_slice(),
            ascii: [0; 256],
        }
    }
}

impl Reader {
    pub fn list(
        &mut self,
        path: &Path,
        volume: u64,
        expected: &Entry,
        batch: &mut Batch,
        ctl: &Control,
        force_portable: bool,
    ) -> Result<()> {
        let f = open_metadata(path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)?;
        let (v, info) = handle_info(&f)?;
        if v != volume
            || info.file_id != expected.file_id
            || !info.is_dir()
            || info.flags & SPECIAL != 0
        {
            return Err(io::Error::other("目录已更改").into());
        }
        if force_portable {
            return portable(path, volume, batch, ctl);
        }
        let len = std::mem::size_of_val(&*self.buffer);
        let mut first = true;
        loop {
            ctl.check()?;
            // SAFETY: buffer is aligned for FILE_ID_BOTH_DIR_INFO and its exact
            // byte length is passed to the OS. The handle is owned by f.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    f.as_raw_handle(),
                    FileIdBothDirectoryInfo,
                    self.buffer.as_mut_ptr().cast(),
                    len as u32,
                )
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                match err.raw_os_error().map(|n| n as u32) {
                    Some(ERROR_NO_MORE_FILES) => return Ok(()),
                    Some(
                        ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION,
                    ) if first => return portable(path, volume, batch, ctl),
                    _ => return Err(err.into()),
                }
            }
            first = false;
            let mut pos = 0;
            loop {
                const BASE: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
                if pos + BASE + 2 > len || !pos.is_multiple_of(8) {
                    return Err(io::Error::other("目录记录无效").into());
                }
                // SAFETY: the fixed fields (including the first WCHAR) are
                // in bounds. Read by field, without creating a reference to
                // possible trailing struct padding in the final record.
                let raw = unsafe {
                    self.buffer
                        .as_ptr()
                        .cast::<u8>()
                        .add(pos)
                        .cast::<FILE_ID_BOTH_DIR_INFO>()
                };
                let (bytes, next, attrs) = unsafe {
                    (
                        (*raw).FileNameLength as usize,
                        (*raw).NextEntryOffset as usize,
                        (*raw).FileAttributes,
                    )
                };
                if bytes == 0
                    || !bytes.is_multiple_of(2)
                    || bytes > len - pos - BASE
                    || (next != 0 && next < BASE + bytes)
                {
                    return Err(io::Error::other("目录记录长度无效").into());
                }
                // SAFETY: the offset and the WCHAR slice length were checked
                // above. No further OS call mutates the buffer in this loop.
                let wide = unsafe {
                    std::slice::from_raw_parts(
                        self.buffer
                            .as_ptr()
                            .cast::<u8>()
                            .add(pos + BASE)
                            .cast::<u16>(),
                        bytes / 2,
                    )
                };
                if wide != [46] && wide != [46, 46] {
                    if attrs
                        & (FILE_ATTRIBUTE_REPARSE_POINT
                            | FILE_ATTRIBUTE_OFFLINE
                            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                            | FILE_ATTRIBUTE_RECALL_ON_OPEN
                            | FILE_ATTRIBUTE_DEVICE)
                        != 0
                    {
                        batch.excluded += 1;
                    } else {
                        let dir = attrs & FILE_ATTRIBUTE_DIRECTORY != 0;
                        // SAFETY: fixed fields are within the validated header.
                        let e = unsafe {
                            Entry {
                                flags: flags(attrs),
                                file_id: (*raw).FileId as u64,
                                size: if dir {
                                    0
                                } else {
                                    (*raw).EndOfFile.max(0) as u64
                                },
                                allocated: if dir {
                                    0
                                } else {
                                    (*raw).AllocationSize.max(0) as u64
                                },
                                mtime_ns: ticks_ns((*raw).LastWriteTime as u64),
                                atime: (ticks_ns((*raw).LastAccessTime as u64) / 1_000_000_000)
                                    .min(u32::MAX as u64)
                                    as u32,
                                ..Entry::default()
                            }
                        };
                        if e.file_id == 0 {
                            batch.clear();
                            return portable(path, volume, batch, ctl);
                        }
                        if wide.len() <= self.ascii.len() && wide.iter().all(|&c| c < 128) {
                            let bytes = &mut self.ascii[..wide.len()];
                            bytes.iter_mut().zip(wide).for_each(|(b, c)| *b = *c as u8);
                            let name = std::str::from_utf8(bytes).expect("checked ASCII");
                            batch.add(OsStr::new(name), e)?;
                        } else {
                            batch.add(&OsString::from_wide(wide), e)?;
                        }
                    }
                }
                if next == 0 {
                    break;
                }
                pos += next;
            }
        }
    }
}
