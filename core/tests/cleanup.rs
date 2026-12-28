use lumadisk_core::{
    CleanupPlan, Control, DigestCache, DuplicateOptions, Id, Index, ScanOptions, find_duplicates,
    scan,
};
use std::fs::{self, File, FileTimes};
use std::path::Path;

fn tree(p: &Path) -> Index {
    scan(&[p], &ScanOptions::default(), &Control::default()).unwrap()
}
fn named(idx: &Index, name: &str) -> Id {
    idx.iter().find(|(id, _)| idx.name(*id) == name).unwrap().0
}
fn find(idx: &Index) -> lumadisk_core::Duplicates {
    find_duplicates(
        idx,
        &DuplicateOptions {
            minimum: 1,
            workers: 2,
        },
        &Control::default(),
        &mut DigestCache::default(),
    )
    .unwrap()
}

#[test]
fn roots_aliases_and_protected_descendants_are_locked() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir_all(p.join("project/.git")).unwrap();
    fs::write(p.join("project/.git/config"), b"private").unwrap();
    fs::write(p.join("a"), b"file").unwrap();
    fs::hard_link(p.join("a"), p.join("b")).unwrap();
    let idx = tree(p);
    for id in [
        0,
        1,
        named(&idx, "project"),
        named(&idx, "config"),
        named(&idx, "a"),
        named(&idx, "b"),
        u32::MAX,
    ] {
        assert!(CleanupPlan::prepare(&idx, None, &[id]).is_err());
    }
}

#[test]
fn coalesces_overlapping_choices_and_rejects_new_children() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("archive");
    fs::create_dir(&d).unwrap();
    fs::write(d.join("a"), b"abcd").unwrap();
    let idx = tree(tmp.path());
    let parent = named(&idx, "archive");
    let file = named(&idx, "a");
    let plan = CleanupPlan::prepare(&idx, None, &[file, parent, file]).unwrap();
    assert_eq!(plan.ids(), &[parent]);
    assert_eq!(plan.bytes(), 4);
    plan.validate(&idx, &Control::default()).unwrap();
    fs::write(d.join("new"), b"important").unwrap();
    assert!(
        plan.execute(&idx, &Control::default(), |_| panic!(
            "must not move anything"
        ))
        .is_err()
    );
}

#[test]
fn selection_through_parent_cannot_remove_every_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("nested")).unwrap();
    fs::write(p.join("nested/a"), b"some data").unwrap();
    fs::write(p.join("b"), b"some data").unwrap();
    let idx = tree(p);
    let duplicates = find(&idx);
    assert_eq!(duplicates.groups.len(), 1);
    let parent = named(&idx, "nested");
    let b = named(&idx, "b");
    assert!(CleanupPlan::prepare(&idx, Some(&duplicates), &[parent, b]).is_err());
    let plan = CleanupPlan::prepare(&idx, Some(&duplicates), &[parent]).unwrap();
    assert_eq!(plan.duplicate_checks(), 1);
    plan.validate(&idx, &Control::default()).unwrap();
    fs::rename(p.join("b"), p.join("gone")).unwrap();
    assert!(
        plan.execute(&idx, &Control::default(), |_| panic!("missing keeper"))
            .is_err()
    );
}

#[test]
fn compare_bytes_even_if_a_files_size_and_timestamp_stay_the_same() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    let f = p.join("file1");
    fs::write(&f, b"hello").unwrap();
    fs::write(p.join("file2"), b"hello").unwrap();
    let idx = tree(p);
    let dupes = find(&idx);
    let plan = CleanupPlan::prepare(&idx, Some(&dupes), &[named(&idx, "file2")]).unwrap();
    let stamp = f.metadata().unwrap().modified().unwrap();
    fs::write(&f, b"world").unwrap();
    let handle = File::options().write(true).open(&f).unwrap();
    handle
        .set_times(FileTimes::new().set_modified(stamp))
        .unwrap();
    drop(handle);
    let err = plan.validate(&idx, &Control::default()).unwrap_err();
    assert!(err.to_string().contains("内容已不同"), "{err}");
}

#[test]
fn fails_closed_on_partial_native_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    for item in ["one", "two", "three"] {
        fs::write(p.join(item), b"x").unwrap();
    }
    let idx = tree(p);
    let items: Vec<_> = idx.get(1).unwrap().children().collect();
    let plan = CleanupPlan::prepare(&idx, None, &items).unwrap();
    let mut attempts = 0;
    let report = plan
        .execute(&idx, &Control::default(), |_path| {
            attempts += 1;
            if attempts == 1 {
                Ok(())
            } else {
                Err("offline".into())
            }
        })
        .unwrap();
    assert_eq!(attempts, 2);
    assert_eq!(report.moved, 1);
    assert!(report.stopped.is_some());
}

#[cfg(unix)]
#[test]
fn refuses_link_substitution_after_scan() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("dir")).unwrap();
    fs::write(p.join("dir/file"), b"hello").unwrap();
    let idx = tree(p);
    let plan = CleanupPlan::prepare(&idx, None, &[named(&idx, "file")]).unwrap();
    fs::rename(p.join("dir"), p.join("elsewhere")).unwrap();
    symlink(p.join("elsewhere"), p.join("dir")).unwrap();
    assert!(
        plan.execute(&idx, &Control::default(), |_| panic!("must refuse symlink"))
            .is_err()
    );
}

#[test]
fn stops_when_the_retained_copy_disappears_mid_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::create_dir(p.join("folder")).unwrap();
    for name in ["keep", "one", "folder/two"] {
        fs::write(p.join(name), b"duplicate").unwrap();
    }
    let idx = tree(p);
    let dupes = find(&idx);
    let plan = CleanupPlan::prepare(
        &idx,
        Some(&dupes),
        &[
            named(&idx, "one"),
            named(&idx, "folder"),
            named(&idx, "two"),
        ],
    )
    .unwrap();
    assert_eq!(plan.duplicate_checks(), 2);
    let mut attempts = 0;
    let report = plan
        .execute(&idx, &Control::default(), |_| {
            attempts += 1;
            if attempts == 1 {
                fs::rename(p.join("keep"), p.join("moved")).unwrap();
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(attempts, 1);
    assert_eq!(report.moved, 1);
    assert!(report.stopped.is_some());
}
