use super::super::CHANGE;
use super::{TaskAsk, TaskContext, Who, op_profile, watch_on};
use crate::api::Reply;
use crate::ledger::Ledger;
use crate::sessions::Sessions;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-profile-clear-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

fn interactive_ask(proj: &Path) -> TaskAsk {
    TaskAsk {
        operation: "profile".into(),
        id: None,
        text: "interactive".into(),
        accept: vec![],
        project: Some(proj.to_path_buf()),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}

fn owner_who(proj: &Path) -> Who {
    Who {
        conversation: None,
        place: Some(proj.to_path_buf()),
        lead: None,
        decides: true,
        session: None,
        name: "owner".into(),
    }
}

#[test]
fn profile_clear_reads_old_rules_inside_same_write() {
    let home = scratch("atomic");
    let proj = home.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let reg = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let ledger = Ledger::open(&home);

    ledger
        .set_rule(&proj, |p| {
            p.profile = Some("unattended".into());
            p.proof = "core".into();
            p.deny_after_min = Some(15);
            Ok(())
        })
        .unwrap();

    let watch = watch_on(TaskContext {
        registry: &reg,
        home: &home,
        ledger: &ledger,
    })
    .unwrap();
    let stale_was = ledger.try_place(&proj).unwrap();
    let mut updated_was = stale_was.clone();
    updated_was.proof = "claim".into();
    let stale_msg = crate::policy::run::cleared(&stale_was, watch);
    let expected_msg = crate::policy::run::cleared(&updated_was, watch);
    assert_ne!(
        expected_msg, stale_msg,
        "changing proof from core to claim must change what the clear reports"
    );

    let guard = CHANGE.lock().unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let worker = {
        let reg = Arc::clone(&reg);
        let home = home.clone();
        let proj = proj.clone();
        let barrier = Arc::clone(&barrier);
        std::thread::spawn(move || {
            let ledger = Ledger::open(&home);
            let ctx = TaskContext {
                registry: &reg,
                home: &home,
                ledger: &ledger,
            };
            let who = owner_who(&proj);
            let ask = interactive_ask(&proj);
            barrier.wait();
            op_profile(ctx, &who, &ask)
        })
    };

    barrier.wait();
    // Give an unpatched op_profile time to finish its pre-lock try_place read and park on CHANGE.
    std::thread::sleep(Duration::from_millis(50));

    let ledger_file = home.join("ledger.json");
    let mut disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&ledger_file).unwrap()).unwrap();
    let key = proj.to_string_lossy().into_owned();
    disk["places"][&key]["proof"] = serde_json::json!("claim");
    std::fs::write(&ledger_file, serde_json::to_vec_pretty(&disk).unwrap()).unwrap();
    drop(guard);

    let reply = worker.join().unwrap().unwrap();
    let Reply::Text { text } = reply else {
        panic!("expected Reply::Text, got {reply:?}");
    };
    assert_eq!(
        text, expected_msg,
        "clear message must describe the rules read inside the clearing write"
    );

    let again = op_profile(
        TaskContext {
            registry: &reg,
            home: &home,
            ledger: &ledger,
        },
        &owner_who(&proj),
        &interactive_ask(&proj),
    )
    .unwrap();
    assert!(matches!(
        again,
        Reply::Text { text } if text == "This project has no old mode."
    ));

    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let noop = op_profile(
        TaskContext {
            registry: &reg,
            home: &home,
            ledger: &ledger,
        },
        &owner_who(&other),
        &interactive_ask(&other),
    )
    .unwrap();
    assert!(matches!(
        noop,
        Reply::Text { text } if text == "This project has no old mode."
    ));
    assert!(
        !ledger.places().unwrap().iter().any(|(p, _)| p == &other),
        "no-op clear must not store an empty place entry"
    );
    let _ = std::fs::remove_dir_all(&home);
}
