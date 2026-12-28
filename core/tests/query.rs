use lumadisk_core::{Control, Kind, Query, ScanOptions, Sort, Space, TimeField, now_seconds, scan};
use std::fs::{self, File, FileTimes};
use std::time::{Duration, SystemTime};

fn dated(path: &std::path::Path, age: u64, used: u64, len: u64) {
    let file = File::create(path).unwrap();
    file.set_len(len).unwrap();
    let stamp = |days| SystemTime::now() - Duration::from_secs(days * 86_400u64);
    file.set_times(
        FileTimes::new()
            .set_modified(stamp(age))
            .set_accessed(stamp(used)),
    )
    .unwrap();
}

#[test]
fn an_old_folder_with_a_recent_descendant_is_not_idle() {
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("stale");
    fs::create_dir_all(&sub).unwrap();
    dated(&sub.join("old.RAW"), 200, 1, 7000);
    dated(&sub.join("照片.raw"), 220, 220, 2000);
    dated(&sub.join("new.txt"), 1, 1, 9000);
    let idx = scan(&[dir.path()], &ScanOptions::default(), &Control::default()).unwrap();
    let mut q = Query {
        before: now_seconds() - 90 * 86_400,
        min_bytes: 1000,
        ..Default::default()
    };
    let found = idx.query(&q).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(idx.name(found[0]), "old.RAW");
    q.time = TimeField::LastUse;
    assert_eq!(idx.query(&q).unwrap().len(), 1);
    q.time = TimeField::Modified;
    q.text = "Old".into();
    q.extension = ".raw".into();
    assert_eq!(idx.query(&q).unwrap().len(), 1);
    q.text = "照片".into();
    assert_eq!(idx.query(&q).unwrap().len(), 1);
    q.kind = Kind::Folder;
    assert!(idx.query(&q).unwrap().is_empty());
    let chart = idx.chart(idx.home(), Space::Logical).unwrap();
    assert_eq!(chart.value, 18000);
    assert_eq!(chart.children[0].children[0].name, "new.txt");
    assert_eq!(chart.children[0].children[0].value, 9000);
}

#[test]
fn small_chart_does_not_hide_items_from_the_directory_list() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..71 {
        dated(&dir.path().join(format!("pic{i}")), 3, 3, i + 1);
    }
    let idx = scan(&[dir.path()], &ScanOptions::default(), &Control::default()).unwrap();
    let chart = idx.chart(1, Space::Logical).unwrap();
    assert_eq!(chart.children.len(), 36);
    assert_eq!(chart.children[0].value, 71);
    let q = Query {
        folder: Some(1),
        sort: Sort::Size,
        ascending: true,
        ..Default::default()
    };
    let result = idx.query(&q).unwrap();
    assert_eq!(result.len(), 71);
    assert_eq!(idx.get(result[0]).unwrap().size, 1);
    assert!(idx.chart(result[0], Space::Logical).is_err());
}
