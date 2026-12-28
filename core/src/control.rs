use crate::{Error, Result};
use serde::Serialize;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};
use std::time::Instant;

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    #[default]
    Walking,
    Indexing,
    Grouping,
    Sampling,
    Hashing,
    Checking,
    Recycling,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub activity: Activity,
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub done: u64,
    pub total: u64,
    pub read_bytes: u64,
    pub paused: bool,
    pub cancelling: bool,
    pub elapsed_ms: u64,
    pub current: String,
    pub buckets: Vec<(String, u64)>,
}

/// Hot loops only read atomics. Sleep on a condition variable while paused.
pub struct Control {
    started: Instant,
    cancelled: AtomicBool,
    paused: AtomicBool,
    wake: Condvar,
    detail: Mutex<Progress>,
    pub(crate) done: AtomicU64,
    pub(crate) read: AtomicU64,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            cancelled: false.into(),
            paused: false.into(),
            wake: Condvar::new(),
            detail: Mutex::default(),
            done: 0.into(),
            read: 0.into(),
        }
    }
}

impl Control {
    pub fn cancel(&self) {
        let _guard = self.detail.lock().unwrap();
        self.cancelled.store(true, Relaxed);
        self.wake.notify_all();
    }
    pub fn pause(&self, value: bool) {
        let _guard = self.detail.lock().unwrap();
        self.paused.store(value, Relaxed);
        if !value {
            self.wake.notify_all();
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
    #[inline]
    pub fn check(&self) -> Result<()> {
        if self.paused.load(Relaxed) {
            self.wait();
        }
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    #[cold]
    fn wait(&self) {
        let mut guard = self.detail.lock().unwrap();
        while self.paused.load(Relaxed) && !self.is_cancelled() {
            guard = self.wake.wait(guard).unwrap();
        }
    }
    pub fn progress(&self) -> Progress {
        let mut p = self.detail.lock().unwrap().clone();
        p.done = self.done.load(Relaxed);
        p.read_bytes = self.read.load(Relaxed);
        p.elapsed_ms = self.started.elapsed().as_millis() as u64;
        p.paused = self.paused.load(Relaxed);
        p.cancelling = self.is_cancelled();
        p
    }
    pub fn stage(&self, activity: Activity, total: u64) {
        let mut p = self.detail.lock().unwrap();
        p.activity = activity;
        p.total = total;
        self.done.store(0, Relaxed);
    }
    pub fn advance(&self) {
        self.done.fetch_add(1, Relaxed);
    }
    pub(crate) fn update(&self, f: impl FnOnce(&mut Progress)) {
        f(&mut self.detail.lock().unwrap());
    }
}
