use crate::{Activity, Control, Entry, Error, Id, Index, Result, platform};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::Serialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

const SAMPLE: usize = 16 * 1024;
const BUFFER: usize = 256 * 1024;
const MAX_CACHE: usize = 131_072;

#[derive(Clone, Debug)]
pub struct DuplicateOptions {
    pub minimum: u64,
    pub workers: usize,
}

impl Default for DuplicateOptions {
    fn default() -> Self {
        Self {
            minimum: 1024 * 1024,
            workers: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub size: u64,
    pub files: Vec<Id>,
    /// Non-linked files that can be removed while retaining at least one copy.
    pub removable: u64,
}

impl DuplicateGroup {
    pub fn extra_bytes(&self) -> u64 {
        self.size.saturating_mul(self.removable)
    }
}

#[derive(Default, Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateStats {
    pub candidates: u64,
    pub sampled: u64,
    pub fully_hashed: u64,
    pub cached: u64,
    pub skipped: u64,
    pub read_bytes: u64,
    pub groups: u64,
    pub extra_files: u64,
    pub extra_bytes: u64,
    pub elapsed_ms: u64,
    pub minimum: u64,
}

#[derive(Debug, Default)]
pub struct Duplicates {
    pub groups: Vec<DuplicateGroup>,
    pub stats: DuplicateStats,
}

type Digest = [u8; 32];
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
struct Key {
    volume: u64,
    file: u64,
    size: u64,
    modified: u64,
}

impl Key {
    fn for_file(index: &Index, id: Id, e: &Entry) -> Self {
        Self {
            volume: index.source(id).volume,
            file: e.file_id,
            size: e.size,
            modified: e.mtime_ns,
        }
    }
}

/// Bounded, memory-only cache for repeat analyses. An entry only accelerates
/// discovery. Cleanup always checks the current files byte for byte.
#[derive(Default)]
pub struct DigestCache {
    samples: FxHashMap<Key, Digest>,
    hashes: FxHashMap<Key, Digest>,
}
impl DigestCache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

struct Fingerprint {
    id: Id,
    size: u64,
    digest: Digest,
}

struct Scratch {
    buf: Vec<u8>,
    path: PathBuf,
}
impl Scratch {
    fn new() -> Self {
        Self {
            buf: vec![0; BUFFER],
            path: PathBuf::new(),
        }
    }
}

fn digest(
    file: &mut File,
    size: u64,
    sample: bool,
    scratch: &mut [u8],
    ctl: &Control,
) -> Result<Digest> {
    let mut h = blake3::Hasher::new();
    if sample {
        let block = &mut scratch[..SAMPLE];
        for pos in [0, (size - SAMPLE as u64) / 2, size - SAMPLE as u64] {
            ctl.check()?;
            if pos != 0 {
                file.seek(SeekFrom::Start(pos))?;
            }
            file.read_exact(block)?;
            h.update(block);
        }
        ctl.read.fetch_add((3 * SAMPLE) as u64, Relaxed);
    } else {
        let mut remaining = size;
        while remaining > 0 {
            ctl.check()?;
            let chunk = remaining.min(scratch.len() as u64) as usize;
            file.read_exact(&mut scratch[..chunk])?;
            h.update(&scratch[..chunk]);
            remaining -= chunk as u64;
            ctl.read.fetch_add(chunk as u64, Relaxed);
        }
    }
    Ok(*h.finalize().as_bytes())
}

fn fingerprint(
    index: &Index,
    id: Id,
    sample: bool,
    t: &mut Scratch,
    ctl: &Control,
) -> Result<Digest> {
    let e = &index.nodes[id as usize];
    let volume = index.source(id).volume;
    index.write_path(id, &mut t.path);
    let mut f = platform::checked_file(&t.path, volume, e)?;
    let hash = digest(&mut f, e.size, sample, &mut t.buf, ctl)?;
    platform::check_file(&f, volume, e)?;
    Ok(hash)
}

fn evaluate(
    index: &Index,
    ids: &[Id],
    sample: bool,
    cache: &mut FxHashMap<Key, Digest>,
    stats: &mut DuplicateStats,
    ctl: &Control,
) -> Result<Vec<Fingerprint>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    ctl.stage(
        if sample {
            Activity::Sampling
        } else {
            Activity::Hashing
        },
        ids.len() as u64,
    );
    let hits = AtomicU64::new(0);
    let skipped = AtomicU64::new(0);
    let mut result: Vec<_> = ids
        .par_iter()
        .with_min_len((ids.len() / (rayon::current_num_threads() * 4)).max(1))
        .panic_fuse()
        .map_init(Scratch::new, |scratch, &id| {
            ctl.check()?;
            let e = &index.nodes[id as usize];
            let key = Key::for_file(index, id, e);
            let hash = if key.file != 0
                && let Some(hash) = cache.get(&key)
            {
                // A rescan is optional. Even on a cache hit verify that the
                // directory entry still refers to the file in this snapshot.
                index.write_path(id, &mut scratch.path);
                if platform::checked_file(&scratch.path, key.volume, e).is_err() {
                    skipped.fetch_add(1, Relaxed);
                    ctl.advance();
                    return Ok(None);
                }
                hits.fetch_add(1, Relaxed);
                *hash
            } else {
                match fingerprint(index, id, sample, scratch, ctl) {
                    Ok(hash) => hash,
                    Err(Error::Io(_)) => {
                        skipped.fetch_add(1, Relaxed);
                        ctl.advance();
                        return Ok(None);
                    }
                    Err(e) => return Err(e),
                }
            };
            ctl.advance();
            Ok(Some(Fingerprint {
                id,
                size: e.size,
                digest: hash,
            }))
        })
        .filter_map(Result::transpose)
        .collect::<Result<_>>()?;
    let hits = hits.into_inner();
    stats.cached += hits;
    stats.skipped += skipped.into_inner();
    if sample {
        stats.sampled += result.len() as u64 - hits;
    } else {
        stats.fully_hashed += result.len() as u64 - hits;
    }
    if cache.len() + result.len().saturating_sub(hits as usize) > MAX_CACHE {
        cache.clear();
    }
    for item in result.iter().take(MAX_CACHE) {
        let e = &index.nodes[item.id as usize];
        if e.file_id != 0 && e.mtime_ns != 0 {
            cache.insert(Key::for_file(index, item.id, e), item.digest);
        }
    }
    result.par_sort_unstable_by(|a, b| a.size.cmp(&b.size).then_with(|| a.digest.cmp(&b.digest)));
    Ok(result)
}

fn same_hash(a: &Fingerprint, b: &Fingerprint) -> bool {
    a.size == b.size && a.digest == b.digest
}

pub fn find_duplicates(
    index: &Index,
    options: &DuplicateOptions,
    ctl: &Control,
    cache: &mut DigestCache,
) -> Result<Duplicates> {
    ctl.check()?;
    let started = Instant::now();
    let mut stats = DuplicateStats {
        minimum: options.minimum,
        ..Default::default()
    };
    let workers = if options.workers == 0 {
        index.stats.workers.clamp(1, 4)
    } else {
        options.workers.clamp(1, 16)
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .thread_name(|n| format!("luma-digest-{n}"))
        .build()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    pool.install(|| {
        ctl.stage(Activity::Grouping, 0);
        let mut candidates: Vec<Id> = index
            .iter()
            .filter_map(|(id, e)| {
                (!e.is_dir() && !e.alias() && !e.protected() && e.size >= options.minimum.max(1))
                    .then_some(id)
            })
            .collect();
        candidates.par_sort_unstable_by_key(|&id| index.nodes[id as usize].size);
        let mut large = Vec::new();
        let mut full = Vec::new();
        for same in candidates
            .chunk_by(|&a, &b| index.nodes[a as usize].size == index.nodes[b as usize].size)
        {
            if same.len() < 2 {
                continue;
            }
            let size = index.nodes[same[0] as usize].size;
            if size > BUFFER as u64 {
                large.extend_from_slice(same);
            } else {
                full.extend_from_slice(same);
            }
        }
        drop(candidates);
        ctl.check()?;
        stats.candidates = (large.len() + full.len()) as u64;
        let samples = evaluate(index, &large, true, &mut cache.samples, &mut stats, ctl)?;
        for same in samples.chunk_by(same_hash) {
            if same.len() > 1 {
                full.extend(same.iter().map(|f| f.id));
            }
        }
        drop(samples);
        drop(large);
        // Adjacent IDs usually belong to one directory. This also avoids
        // bouncing between unrelated parts of a mechanical disk.
        full.par_sort_unstable();
        let digests = evaluate(index, &full, false, &mut cache.hashes, &mut stats, ctl)?;
        drop(full);
        let mut groups = Vec::new();
        for same in digests.chunk_by(same_hash) {
            if same.len() < 2 {
                continue;
            }
            ctl.check()?;
            let mut files: Vec<_> = same.iter().map(|fp| fp.id).collect();
            // Prefer a non-removable copy as the keeper. Break ties by
            // newest modification time, then by the name for stable display.
            files.sort_unstable_by(|&a, &b| {
                let x = &index.nodes[a as usize];
                let y = &index.nodes[b as usize];
                y.linked()
                    .cmp(&x.linked())
                    .then_with(|| y.mtime_ns.cmp(&x.mtime_ns))
                    .then_with(|| index.name(a).cmp(index.name(b)))
                    .then_with(|| a.cmp(&b))
            });
            let removable = files
                .iter()
                .skip(1)
                .filter(|&&id| !index.nodes[id as usize].linked())
                .count() as u64;
            stats.extra_files += removable;
            stats.extra_bytes = stats
                .extra_bytes
                .saturating_add(same[0].size.saturating_mul(removable));
            groups.push(DuplicateGroup {
                size: same[0].size,
                files,
                removable,
            });
        }
        groups.par_sort_unstable_by_key(|g| std::cmp::Reverse(g.extra_bytes()));
        stats.groups = groups.len() as u64;
        stats.read_bytes = ctl.read.load(Relaxed);
        stats.elapsed_ms = started.elapsed().as_millis() as u64;
        ctl.check()?;
        Ok(Duplicates { groups, stats })
    })
}
