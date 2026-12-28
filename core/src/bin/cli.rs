use lumadisk_core::{
    Control, DigestCache, DuplicateOptions, Query, ScanOptions, find_duplicates, scan,
};
use serde_json::json;
use std::env;
use std::path::PathBuf;
use std::time::Instant;

const HELP:&str="lumadisk-cli [--workers N] [--portable] [--duplicates] [--min-bytes N] [--repeat N] [--top N] PATH...
Read-only. A JSON object is printed for each pass. Paths are omitted unless --top is set.";

fn main() {
    if let Err(msg) = run() {
        eprintln!("{msg}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = Vec::<PathBuf>::new();
    let mut opts = ScanOptions::default();
    let mut min = 1024 * 1024;
    let mut duplicates = false;
    let mut count = 1usize;
    let mut top = 0usize;
    let mut args = env::args_os().skip(1);
    let mut positional = false;
    while let Some(arg) = args.next() {
        let flag = arg.to_string_lossy();
        let mut number = || -> Result<usize, Box<dyn std::error::Error>> {
            Ok(args
                .next()
                .ok_or("expected numeric argument")?
                .to_string_lossy()
                .parse()?)
        };
        match flag.as_ref() {
            _ if positional => paths.push(arg.into()),
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            "--" => positional = true,
            "--workers" => opts.workers = number()?,
            "--min-bytes" => min = number()? as u64,
            "--repeat" => count = number()?.clamp(1, 100),
            "--portable" => opts.portable = true,
            "--duplicates" => duplicates = true,
            "--top" => top = number()?.min(500),
            _ if flag.starts_with('-') => {
                return Err(format!("Unknown option {flag}\n{HELP}").into());
            }
            _ => paths.push(arg.into()),
        }
    }
    if paths.is_empty() {
        return Err(HELP.into());
    }
    let mut cache = DigestCache::default();
    for pass in 1..=count {
        let start = Instant::now();
        let idx = scan(&paths, &opts, &Control::default())?;
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let root = idx.get(idx.home())?;
        let s = &idx.stats;
        let mut value = json!({"pass":pass,"scanMs":elapsed,"workers":s.workers,
            "files":s.files,"folders":s.folders,"errors":s.errors,"skipped":s.skipped,
            "hardLinks":s.hard_links,"indexBytes":s.index_bytes,"logicalBytes":root.size,
            "allocatedBytes":root.allocated,"entriesPerSecond":((s.files+s.folders) as f64*1000./elapsed.max(0.0001)) as u64});
        if top != 0 {
            let query = Query {
                folder: Some(idx.home()),
                ..Default::default()
            };
            let (ids, _) = idx.query_prefix(&query, top)?;
            value["largest"]=json!(ids.into_iter().take(top).map(|id|json!({"name":idx.name(id).to_string_lossy(),"size":idx.entry(id).unwrap().size})).collect::<Vec<_>>());
        }
        if duplicates {
            let results = find_duplicates(
                &idx,
                &DuplicateOptions {
                    minimum: min,
                    workers: opts.workers,
                },
                &Control::default(),
                &mut cache,
            )?;
            value["duplicates"] = serde_json::to_value(&results.stats)?;
        }
        value["peakResidentBytes"] = json!(peak_resident_bytes());
        println!("{value}");
    }
    Ok(())
}

/// The OS high-water mark includes temporary traversal buffers, stacks and
/// allocator overhead. It is cumulative across --repeat passes in one process.
#[cfg(windows)]
fn peak_resident_bytes() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut data = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: pseudo-handle for our own process, correctly sized output buffer.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut data, data.cb) };
    (ok != 0).then_some(data.PeakWorkingSetSize as u64)
}
#[cfg(unix)]
fn peak_resident_bytes() -> Option<u64> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage initializes the full rusage structure on success.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return None;
    }
    let bytes = if cfg!(target_os = "macos") { 1 } else { 1024 };
    Some(unsafe { usage.assume_init() }.ru_maxrss as u64 * bytes)
}
