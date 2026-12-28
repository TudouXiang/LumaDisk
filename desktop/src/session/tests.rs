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

#[test]
fn matching_progress_polls_omit_the_snapshot_until_completion() {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::default();
    let first = app.start_scan(vec![tmp.path().to_owned()], 1).unwrap();
    wait_for(&app, first);
    let (id, ctl) = app.inner().begin(Kind::Scan).unwrap();
    ctl.pause(true);
    let pulse = app.status_for(Some(id));
    assert!(pulse.progress_only && pulse.snapshot.is_none());
    assert!(pulse.job.unwrap().progress.paused);
    assert!(!app.status_for(Some(first)).progress_only);
    app.control(id, "resume").unwrap();
    assert!(!app.current_job().unwrap().progress.paused);
    app.control(id, "cancel").unwrap();
    assert!(ctl.is_cancelled());
    app.inner().job = None;
    let finished = app.status_for(Some(id));
    assert!(!finished.progress_only);
    assert_eq!(finished.snapshot.unwrap().generation, first);
}

#[test]
fn raising_minimum_or_losing_a_keeper_cannot_erase_duplicate_protection() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    fs::write(&a, b"same").unwrap();
    fs::write(&b, b"same").unwrap();
    let app = Session::default();
    let generation = app.start_scan(vec![tmp.path().to_owned()], 1).unwrap();
    wait_for(&app, generation);
    let find = |min| {
        let id = app.start_duplicates(generation, min).unwrap();
        wait_for(&app, id).snapshot.unwrap().duplicates.unwrap()
    };
    assert_eq!(find(1).groups, 1);
    let (snapshot, matches) = app.matched(generation).unwrap();
    let ids = matches.groups[0].files.clone();
    let first = *ids
        .iter()
        .find(|&&id| snapshot.index.name(id) == "a")
        .unwrap();
    assert_eq!(find(100).groups, 0);
    assert!(app.review(generation, ids.clone()).is_err());
    assert_eq!(
        app.review(generation, vec![first])
            .unwrap()
            .duplicate_checks,
        1
    );
    // A file that became unreadable cannot silently relax the earlier plan.
    fs::remove_file(b).unwrap();
    assert_eq!(find(1).groups, 0);
    assert!(app.review(generation, ids).is_err());
    assert_eq!(
        app.review(generation, vec![first])
            .unwrap()
            .duplicate_checks,
        1
    );
    assert!(a.exists());
}

#[test]
fn native_completion_notifies_outside_the_lock_even_after_a_fast_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let id = app.start_scan(vec![tmp.path().to_owned()], 1).unwrap();
    let probe = app.clone();
    app.on_finish(id, move || tx.send(probe.status().job.is_none()).unwrap());
    assert!(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    let (late, result) = std::sync::mpsc::channel();
    app.on_finish(id, move || late.send(()).unwrap());
    result.try_recv().unwrap();
}

#[test]
fn enlarging_a_cached_result_retains_totals_and_stable_page_boundaries() {
    let tmp = tempfile::tempdir().unwrap();
    for i in 0..549 {
        fs::write(tmp.path().join(format!("item-{i:03}")), b"").unwrap();
    }
    let app = Session::default();
    let id = app.start_scan(vec![tmp.path().to_owned()], 2).unwrap();
    wait_for(&app, id);
    let snap = app.snapshot(id).unwrap();
    let q = Query {
        ascending: true,
        sort: lumadisk_core::Sort::Name,
        ..Default::default()
    };
    let first = snap.page(q.clone(), 0, 80).unwrap();
    assert_eq!(first.total, 549);
    assert_eq!(first.items[0].name, "item-000");
    let tail = snap.page(q.clone(), 480, 80).unwrap();
    assert_eq!(tail.items.len(), 69);
    assert_eq!(tail.items[0].name, "item-480");
    assert_eq!(tail.items.last().unwrap().name, "item-548");
    assert_eq!(
        snap.page(q.clone(), 0, 1).unwrap().items[0].id,
        first.items[0].id
    );
    let beyond = snap.page(q, usize::MAX, 1).unwrap();
    assert_eq!(beyond.offset, 549);
    assert!(beyond.items.is_empty());
}
