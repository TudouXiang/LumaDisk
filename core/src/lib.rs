//! Shared local index, duplicate detection and cleanup validation.
//!
//! No GUI or scheduler is required by the caller. Each operation is synchronous
//! and cooperative so a host can run it on its own worker thread.
mod control;
mod index;
mod platform;
mod scan;

pub use control::{Activity, Control, Progress};
pub use index::{Entry, Id, Index, Issue, ScanStats, Space, clean_path, now_seconds};
pub use scan::{ScanOptions, scan};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Cancelled,
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Cancelled => f.write_str("操作已取消"),
            Self::Invalid(msg) => f.write_str(msg),
        }
    }
}
impl std::error::Error for Error {}
