use lumadisk_core::{Control, DigestCache, DuplicateOptions, ScanOptions, find_duplicates, scan};
use std::fs;

#[test]
fn full_content_is_required_even_if_all_samples_match() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path();
    let mut data = vec![25; 1024 * 1024];
    fs::write(p.join("original.raw"), &data).unwrap();
    fs::write(p.join("copy.mov"), &data).unwrap();
    data[92_005] ^= 1;
    fs::write(p.join("near-miss.raw"), &data).unwrap();
    data[0] ^= 1;
    fs::write(p.join("different.raw"), &data).unwrap();
    fs::write(p.join("unique"), [7; 73]).unwrap();
    fs::write(p.join("empty"), []).unwrap();
    fs::write(p.join("empty2"), []).unwrap();
    let options = DuplicateOptions {
        minimum: 0,
        workers: 2,
    };
    let idx = scan(&[p], &ScanOptions::default(), &Control::default()).unwrap();
    let mut cache = DigestCache::default();
    let found = find_duplicates(&idx, &options, &Control::default(), &mut cache).unwrap();
    assert_eq!(found.stats.candidates, 4);
    assert_eq!(found.stats.sampled, 4);
    assert_eq!(found.stats.fully_hashed, 3);
    assert_eq!(found.stats.extra_files, 1);
    assert_eq!(found.stats.extra_bytes, 1024 * 1024);
    let mut names: Vec<_> = found.groups[0]
        .files
        .iter()
        .map(|&id| idx.name(id).to_string_lossy())
        .collect();
    names.sort_unstable();
    assert_eq!(names, vec!["copy.mov", "original.raw"]);
    let again = find_duplicates(&idx, &options, &Control::default(), &mut cache).unwrap();
    assert_eq!(again.stats.read_bytes, 0);
    assert_eq!(again.stats.cached, 7);
    assert_eq!(again.stats.extra_bytes, found.stats.extra_bytes);
}

#[test]
fn one_inode_is_not_a_duplicate_and_changed_files_are_skipped() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path();
    let file = p.join("original.md");
    fs::write(&file, b"unique").unwrap();
    fs::hard_link(&file, p.join("linked.md")).unwrap();
    fs::write(p.join("v1.txt"), b"same").unwrap();
    fs::write(p.join("v2.txt"), b"same").unwrap();
    fs::write(p.join("v3.txt"), b"same").unwrap();
    let idx = scan(&[p], &ScanOptions::default(), &Control::default()).unwrap();
    fs::write(p.join("v3.txt"), b"modified").unwrap();
    let found = find_duplicates(
        &idx,
        &DuplicateOptions {
            minimum: 1,
            workers: 1,
        },
        &Control::default(),
        &mut DigestCache::default(),
    )
    .unwrap();
    assert_eq!(found.stats.candidates, 3);
    assert_eq!(found.stats.skipped, 1);
    assert_eq!(found.stats.extra_bytes, 4);
    assert_eq!(found.groups.len(), 1);
}

#[test]
fn unique_sizes_are_never_opened() {
    let root = tempfile::tempdir().unwrap();
    for i in 1..=32 {
        fs::write(root.path().join(format!("{i}")), vec![5; i]).unwrap();
    }
    let idx = scan(&[root.path()], &ScanOptions::default(), &Control::default()).unwrap();
    let found = find_duplicates(
        &idx,
        &DuplicateOptions {
            minimum: 1,
            workers: 0,
        },
        &Control::default(),
        &mut DigestCache::default(),
    )
    .unwrap();
    assert_eq!(found.stats.read_bytes, 0);
    assert!(found.groups.is_empty());
}

#[test]
fn cached_fingerprints_require_a_live_file_matching_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["keeper", "missing", "changed"] {
        fs::write(dir.path().join(name), b"identical").unwrap();
    }
    let index = scan(&[dir.path()], &ScanOptions::default(), &Control::default()).unwrap();
    let mut cache = DigestCache::default();
    let opts = DuplicateOptions {
        minimum: 1,
        workers: 2,
    };
    let first = find_duplicates(&index, &opts, &Control::default(), &mut cache).unwrap();
    assert_eq!(first.stats.extra_files, 2);
    fs::remove_file(dir.path().join("missing")).unwrap();
    fs::write(dir.path().join("changed"), b"different size").unwrap();
    let next = find_duplicates(&index, &opts, &Control::default(), &mut cache).unwrap();
    assert_eq!(next.stats.cached, 1);
    assert_eq!(next.stats.skipped, 2);
    assert!(next.groups.is_empty());
}
