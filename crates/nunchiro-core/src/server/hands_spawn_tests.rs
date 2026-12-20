//! A Yes whose thread does not start: the Step ends as one that never ran, and its session hears so.
use super::*;
use crate::api::{AgentKind, StartSession};
use crate::hands::{allowlist::AllowlistStore, lease, steer, step};
use std::sync::{Arc, Mutex};

#[test]
fn a_yes_without_a_thread_gives_the_step_back() {
    let home = std::env::temp_dir().join(crate::store::new_id().unwrap());
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let app = "com.apple.TextEdit";
    AllowlistStore::with_lock(&home, |s| s.allow(app, "APPLE", false, false, 1_000)).unwrap();
    let registry: Registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let sid = {
        let mut core = registry.lock().unwrap();
        let args = ["/bin/sh", "-c", "exec /bin/sleep 30"];
        let mut launch = core
            .launch(StartSession {
                account: None,
                kind: AgentKind::Shell,
                project: home.clone(),
                worktree: false,
                label: String::new(),
                args: args.map(String::from).to_vec(),
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .prepare()
            .unwrap();
        let session = core.start(&launch).unwrap();
        launch.committed = true;
        crate::sessions::hands_steer::seen(&mut core, &session.id);
        session.id
    };
    // Session startup and card creation can advance the lease clock.
    let leases = lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    leases
        .grant(&sid, app, "APPLE", crate::queue::now_ms())
        .unwrap();

    let verb = nunchiro_wire::HandVerb::Press { index: 2 };
    let hash = "a".repeat(64);
    let ask = step::build_step_card(
        &sid,
        app,
        "APPLE",
        Some("snap-1".into()),
        &verb,
        &step::LiveElementWitness {
            role: "AXButton".into(),
            title: "Send".into(),
            label: "Send".into(),
            ..Default::default()
        },
        hash.clone(),
        None,
    );
    let new = step::NewStep {
        session_id: sid.clone(),
        bundle_id: app.into(),
        team_id: "APPLE".into(),
        snapshot_id: "snap-1".into(),
        act: crate::hands::step::StepAct::Verb(verb),
        state_hash: hash,
        stamp: steer::stamp(&home, &sid),
    };
    let outbox = RegistryOutbox {
        sessions: &registry,
        caller_key: sid.clone(),
    };
    let card = crate::hands::OutboxBridge::ask_hands_step(&outbox, ask, new).unwrap();
    let claimed = crate::sessions::hands::claim_hands_yes(
        &mut registry.lock().unwrap(),
        &card,
        crate::sessions::hands::AnswerOrigin::LocalWindow,
        false,
        crate::queue::now_ms(),
    );
    let run = match claimed {
        Ok(crate::sessions::hands::Claimed::Run(run)) => run,
        other => panic!("a Step's Yes runs it: {other:?}"),
    };
    let ops = || leases.list(Some(&sid), crate::queue::now_ms())[0].ops_left;
    assert_eq!(ops(), lease::LEASE_OPS - 1);

    let no_thread = |_job| Err(std::io::Error::other("no more threads"));
    let told = start_approved_with(&registry, *run, no_thread).unwrap_err();
    assert!(told.contains("nothing ran"), "{told}");
    assert_eq!(ops(), lease::LEASE_OPS, "the op goes back to the lease");
    let mut core = registry.lock().unwrap();
    let row = core.session_of(&sid).unwrap();
    let heard = row.send_queue.iter().chain(&row.send_log);
    assert!(
        heard.clone().any(|s| s.content.contains("nothing ran")),
        "{:?}",
        heard.collect::<Vec<_>>()
    );
    let _ = core.handle(crate::api::Request::Stop);
    drop(core);
    let _ = std::fs::remove_dir_all(&home);
}
