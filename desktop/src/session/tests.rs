use super::*;
use std::fs;
use std::time::{Duration, Instant};

fn wait_for(session: &Session, id: u64) -> Status {
    let start = Instant::now();
    loop {
        let state = session.status();
        if state.job.is_none() && state.last.as_ref().is_some_and(|j| j.id == id) {
            return state;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "worker timed out"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn pending_review_is_single_use_and_old_ids_do_not_reach_another_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("one.txt"), b"hello").unwrap();
    fs::write(tmp.path().join("two.txt"), b"hello").unwrap();
    let app = Session::default();
    let first = app.start_scan(vec![tmp.path().to_owned()], 2).unwrap();
    let state = wait_for(&app, first);
    assert!(state.last.unwrap().error.is_none());
    let snapshot = app.snapshot(first).unwrap();
    let page = snapshot.page(Query::default(), 0, 1).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    let id = page.items[0].id;
    let second = app.start_duplicates(first, 1).unwrap();
    let state = wait_for(&app, second);
    assert_eq!(state.snapshot.unwrap().duplicates.unwrap().extra_files, 1);
    let plan = app.review(first, vec![id]).unwrap();
    let new_plan = app.review(first, vec![id]).unwrap();
    assert!(app.start_cleanup(first, plan.token).is_err());
    let rescan = app.rescan(1).unwrap();
    wait_for(&app, rescan);
    assert!(app.start_cleanup(first, new_plan.token).is_err());
    assert!(app.review(first, vec![id]).is_err());
    assert!(app.snapshot(first).is_err());
    assert!(app.snapshot(rescan).is_ok());
    app.clear().unwrap();
    assert!(!app.status().can_rescan);
    assert!(app.status().snapshot.is_none());
    assert_eq!(tmp.path().read_dir().unwrap().count(), 2);
}

#[test]
fn rejects_unlisted_drive_and_failed_scan_keeps_last_good_view() {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::default();
    assert!(app.scan_drives(&["not-a-volume".into()], 0).is_err());
    let id = app.start_scan(vec![tmp.path().to_owned()], 1).unwrap();
    wait_for(&app, id);
    let bad = app.start_scan(vec![tmp.path().join("missing")], 1).unwrap();
    let state = wait_for(&app, bad);
    assert!(state.last.unwrap().error.is_some());
    assert_eq!(state.snapshot.unwrap().generation, id);
}
