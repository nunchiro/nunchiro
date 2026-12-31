use super::*;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-policy-act-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn pending(old: &str, name: &str, at: u64) -> crate::policy::PendingReplace {
    serde_json::from_value(serde_json::json!({
        "old": old,
        "name": name,
        "at": at
    }))
    .unwrap()
}

fn seat(session: &str, writes: bool, at: u64, follows: Option<&str>) -> crate::ledger::Seat {
    serde_json::from_value(serde_json::json!({
        "session": session,
        "name": session,
        "role": if writes { "builder" } else { "reviewer" },
        "writes": writes,
        "at": at,
        "follows": follows
    }))
    .unwrap()
}

#[test]
fn give_up_skips_card_when_writer_started_after_stop() {
    let home = scratch("writer-replaced");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);

    let (t1, _) = ledger
        .make(&proj, None, "Staffed B", &[], false, 1)
        .unwrap();
    let t1 = ledger
        .change_task_with_wakes(&t1.id, |t, _| {
            t.replacing = Some(pending("writer-a", "Builder A", 1_000));
            t.seats.push(seat("writer-a", true, 500, None));
            t.seats.push(seat("writer-b", true, 1_500, None));
            Ok(true)
        })
        .unwrap();
    give_up_on(&reg, &ledger, &t1, 1_000 + STOP_PROOF_MS).unwrap();
    let after1 = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == t1.id)
        .unwrap();
    assert!(
        after1.replacing.is_none(),
        "stale replacing mark must clear"
    );
    assert!(
        after1.ask.is_none(),
        "writer started after stop must suppress no-replacement ask"
    );
    assert!(
        reg.lock().unwrap().queue.owner_items().is_empty(),
        "no owner card when a writing seat already replaced the stopped writer"
    );

    // A read-only seat started after the stop is not a writing replacement: the card still comes.
    let (t2, _) = ledger
        .make(&proj, None, "Reader only", &[], false, 1)
        .unwrap();
    let t2 = ledger
        .change_task_with_wakes(&t2.id, |t, _| {
            t.replacing = Some(pending("writer-c", "Builder C", 1_000));
            t.seats.push(seat("writer-c", true, 500, None));
            t.seats.push(seat("reader-1", false, 1_500, None));
            Ok(true)
        })
        .unwrap();
    give_up_on(&reg, &ledger, &t2, 1_000 + STOP_PROOF_MS).unwrap();
    let after2 = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == t2.id)
        .unwrap();
    assert!(after2.replacing.is_none());
    assert!(
        after2
            .ask
            .as_ref()
            .is_some_and(|a| a.text.contains("no replacement started")),
        "read-only seat must not suppress the replacement card"
    );
    assert_eq!(reg.lock().unwrap().queue.owner_items().len(), 1);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn give_up_uses_write_time_and_never_moves_updated_back() {
    let home = scratch("write-time");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);

    let before = crate::queue::now_ms();
    let stale_now = before.saturating_sub(60_000);
    let old_at = stale_now.saturating_sub(STOP_PROOF_MS);
    let later = before + 60_000;

    let (t1, _) = ledger
        .make(&proj, None, "Moved later", &[], false, 1)
        .unwrap();
    let t1 = ledger
        .change_task_with_wakes(&t1.id, |t, _| {
            t.replacing = Some(pending("writer-a", "Builder A", old_at));
            t.updated = later;
            Ok(true)
        })
        .unwrap();
    give_up_on(&reg, &ledger, &t1, stale_now).unwrap();
    let after1 = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == t1.id)
        .unwrap();
    let ask1 = after1.ask.as_ref().expect("ask should be recorded");
    assert!(
        ask1.at >= before,
        "ask timestamp must use write time ({} >= {before}), not stale pass time ({stale_now})",
        ask1.at
    );
    assert_eq!(
        after1.updated, later,
        "a later task updated timestamp must not move backwards"
    );

    let (t2, _) = ledger
        .make(&proj, None, "Older task", &[], false, 1)
        .unwrap();
    let t2 = ledger
        .change_task_with_wakes(&t2.id, |t, _| {
            t.replacing = Some(pending("writer-b", "Builder B", old_at));
            t.updated = 1_000;
            Ok(true)
        })
        .unwrap();
    give_up_on(&reg, &ledger, &t2, stale_now).unwrap();
    let after2 = ledger
        .list()
        .unwrap()
        .into_iter()
        .find(|t| t.id == t2.id)
        .unwrap();
    let ask2 = after2.ask.as_ref().expect("ask should be recorded");
    assert!(ask2.at >= before);
    assert_eq!(after2.updated, ask2.at);
    let _ = std::fs::remove_dir_all(&home);
}

/// The seat keeps its first time and the first session that it followed, however often it is resumed.
#[test]
fn give_up_skips_card_when_the_stopped_writer_was_resumed() {
    let home = scratch("writer-resumed");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let reg = Mutex::new(Sessions::open(&home).unwrap());
    let ledger = Ledger::open(&home);
    let (task, _) = ledger.make(&proj, None, "Resumed", &[], false, 1).unwrap();
    let task = ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.replacing = Some(pending("writer-b", "Builder", 1_000));
            t.seats.push(seat("writer-b", true, 500, Some("writer-a")));
            Ok(true)
        })
        .unwrap();
    let marked = || {
        ledger
            .list()
            .unwrap()
            .into_iter()
            .any(|t| t.replacing.is_some())
    };
    ledger
        .reseat(&["writer-x".into()], "writer-y", false)
        .unwrap();
    assert!(marked(), "another session leaves the mark");
    ledger
        .reseat(&["writer-b".into()], "writer-c", false)
        .unwrap();
    assert!(!marked(), "the resume ends the old replacement");
    give_up_on(&reg, &ledger, &task, 1_000 + STOP_PROOF_MS).unwrap();
    let after = ledger.list().unwrap().into_iter().find(|t| t.id == task.id);
    let after = after.unwrap();
    assert!(after.replacing.is_none());
    assert!(after.ask.is_none(), "the resumed writer still writes");
    assert_eq!(after.seats[0].follows.as_deref(), Some("writer-a"));
}
