use lumadisk_core::{Control, Entry, Error, Index, ScanOptions, Space, scan};
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn tree(p: &Path) -> Index {
    scan(&[p], &ScanOptions::default(), &Control::default()).unwrap()
}

#[test]
fn nested_names_and_sibling_ranges_are_lossless() {
    let dir = tempfile::tempdir().unwrap();
    let mut deep = dir.path().to_owned();
    for _ in 0..42 {
        deep.push("x");
    }
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("🎞 片段.bin"), b"abcde").unwrap();
    fs::write(dir.path().join("a.txt"), b"xyz").unwrap();
    let idx = tree(dir.path());
    assert_eq!(idx.stats.files, 2);
    assert_eq!(idx.stats.folders, 42);
    assert_eq!(idx.get(idx.home()).unwrap().size, 8);
    assert_eq!(idx.get(idx.home()).unwrap().child_count(), 2);
    for (id, e) in idx.iter().skip(1) {
        let path = idx.path(id).unwrap();
        assert!(path.exists(), "{path:?}");
        assert_eq!(e.is_dir(), path.is_dir());
        if e.is_dir() {
            let total = e
                .children()
                .map(|child| {
                    let sub = idx.get(child).unwrap();
                    assert_eq!(sub.parent, id);
                    sub.bytes(Space::Logical)
                })
                .sum::<u64>();
            assert_eq!(total, e.size);
        }
    }
    assert!(idx.entry(u32::MAX).is_none());
    assert!(idx.path(0).is_none());
    assert!(std::mem::size_of::<Entry>() <= 56);
}

#[test]
fn overlapping_roots_are_rejected_and_siblings_form_a_forest() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    for name in [&a, &b] {
        fs::create_dir(name).unwrap();
        fs::write(name.join("f"), b"helloworld").unwrap();
    }
    let opts = ScanOptions::default();
    let ctl = Control::default();
    for pair in [[dir.path(), &a], [&a, dir.path()], [&a, &a]] {
        assert!(matches!(scan(&pair, &opts, &ctl), Err(Error::Invalid(_))));
    }
    let idx = scan(&[&a, &b], &opts, &ctl).unwrap();
    assert_eq!(idx.home(), 0);
    assert_eq!(idx.get(0).unwrap().size, 20);
    assert_eq!(idx.get(0).unwrap().child_count(), 2);
    assert!(
        idx.iter()
            .filter(|(_, e)| e.is_root())
            .all(|(_, e)| e.lock_reason().is_some())
    );
}

#[test]
fn hard_links_count_once_and_neither_is_offered_for_removal() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("one");
    fs::write(&first, b"123").unwrap();
    fs::hard_link(&first, dir.path().join("two")).unwrap();
    let idx = tree(dir.path());
    assert_eq!(idx.stats.hard_links, 1);
    assert_eq!(idx.get(idx.home()).unwrap().size, 3);
    assert_eq!(idx.iter().filter(|(_, e)| e.linked()).count(), 2);
    assert_eq!(idx.iter().filter(|(_, e)| e.alias()).count(), 1);
    assert!(
        idx.iter()
            .filter(|(_, e)| e.linked())
            .all(|(_, e)| e.lock_reason().is_some())
    );
}

#[test]
fn batch_matches_portable_on_a_directory_larger_than_one_buffer() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..1500 {
        fs::write(dir.path().join(format!("test-{i:04}")), vec![7; i % 113]).unwrap();
    }
    let a = tree(dir.path());
    let b = scan(
        &[dir.path()],
        &ScanOptions {
            workers: 1,
            portable: true,
        },
        &Control::default(),
    )
    .unwrap();
    assert_eq!(a.stats.files, 1500);
    assert_eq!(a.stats.errors, 0);
    assert_eq!(a.get(1).unwrap().size, b.get(1).unwrap().size);
    let entries = |idx: &Index| {
        let mut rows: Vec<_> = idx
            .iter()
            .skip(2)
            .map(|(id, e)| (idx.name(id).to_owned(), e.size, e.modified()))
            .collect();
        rows.sort_unstable();
        rows
    };
    assert_eq!(entries(&a), entries(&b));
}

#[test]
fn pause_and_cancel_wake_waiting_workers() {
    let dir = tempfile::tempdir().unwrap();
    let control = Arc::new(Control::default());
    control.pause(true);
    let ctl = control.clone();
    let handle = std::thread::spawn(move || scan(&[dir.path()], &ScanOptions::default(), &ctl));
    control.cancel();
    assert!(matches!(handle.join().unwrap(), Err(Error::Cancelled)));
}

#[test]
fn excluded_tree_marks_ancestors_partial() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("work/.Trash")).unwrap();
    fs::write(dir.path().join("work/.Trash/file"), b"abc").unwrap();
    let idx = tree(dir.path());
    assert_eq!(idx.stats.skipped, 1);
    assert_eq!(idx.stats.files, 0);
    assert!(idx.get(1).unwrap().incomplete());
    assert!(idx.get(2).unwrap().lock_reason().is_some());
}

#[cfg(unix)]
#[test]
fn ignores_symbolic_links_and_preserves_native_names() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    // APFS requires valid UTF-8. Linux also exercises an undecodable filename.
    let bytes: &[u8] = if cfg!(target_os = "macos") {
        "作品-🪐".as_bytes()
    } else {
        b"bad\xff"
    };
    let file = dir.path().join(std::ffi::OsStr::from_bytes(bytes));
    fs::write(&file, b"1234").unwrap();
    symlink(dir.path(), dir.path().join("loop")).unwrap();
    let idx = tree(dir.path());
    assert_eq!(idx.stats.files, 1);
    assert_eq!(idx.stats.skipped, 1);
    assert_eq!(idx.path(2).unwrap(), file.canonicalize().unwrap());
}
