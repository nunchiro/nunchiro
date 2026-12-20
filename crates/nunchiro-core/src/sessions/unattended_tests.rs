//! U3 in a registry: an owner-held item's prompt is never denied (MF-7), and a prompt the core cannot deny is raised
//! once, not retried every second (SF-6).
use super::*;

/// A registry with one live writer seat (`/bin/sleep`, read as Claude) on an open task of the home's own place, set to
/// `profile`.
fn seated(profile: &str) -> (PathBuf, Sessions, String, String) {
    let home = std::env::temp_dir().join(format!("ns-u3-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let home = std::fs::canonicalize(home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.clone(),
            worktree: false,
            label: String::new(),
            args: vec!["/bin/sleep".into(), "300".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    let ledger = crate::ledger::Ledger::open(&home);
    ledger
        .set_rule(&home, |p| {
            p.profile = Some(profile.into());
            Ok(())
        })
        .unwrap();
    let (task, _) = ledger.make(&home, None, "x", &[], true, 1).unwrap();
    ledger
        .seat_on(&task.id, &id, "Builder", None, 1, &|_| true)
        .unwrap();
    (home, core, id, task.id)
}

fn done(mut core: Sessions, home: PathBuf) {
    let _ = core.handle(crate::api::Request::Stop);
    drop(core);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn policy_mf7_sf6_u3_skips_owner_custody_and_raises_an_undeniable_prompt_once() {
    let (home, mut core, id, task) = seated("unattended");
    let ledger = crate::ledger::Ledger::open(&home);
    let hold = |holder: CustodyHolder| {
        ledger
            .change_task_with_wakes(&task, |t, _| {
                t.custody.holder = holder;
                Ok(true)
            })
            .unwrap();
    };
    // An ACP-sourced prompt with no ACP client: the core cannot deny it (no protocol, no screen proof).
    core.queue
        .acp_ask(&id, queue::Kind::Permission, "Run cargo test".into())
        .unwrap();
    let late = queue::now_ms() + 11 * 60_000;
    hold(CustodyHolder::Owner);
    assert!(
        core.unattended_denies(late).is_empty(),
        "the owner holds the item"
    );
    hold(CustodyHolder::default());
    let first = core.unattended_denies(late);
    assert_eq!(first, vec![(id.clone(), UNDENIED)]);
    assert!(
        core.unattended_denies(late + 1_000).is_empty(),
        "not retried every second"
    );
    done(core, home);
}

/// SF-1: the U2 gate blocks a dirty writer's turn end only where the policy drives; a `classic` place with its
/// bundle is still `advance.rs`'s.
#[test]
fn policy_sf1_settle_gate_leaves_a_classic_place_to_auto_advance() {
    for (profile, blocks) in [("classic", false), ("unattended", true)] {
        let (home, core, id, _) = seated(profile);
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
                .args(args)
                .current_dir(&home)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(home.join("a.txt"), "1").unwrap();
        git(&["add", "a.txt"]);
        git(&["commit", "-qm", "one"]);
        std::fs::write(home.join("a.txt"), "2").unwrap();
        let registry = std::sync::Mutex::new(core);
        let block = crate::policy::gate::on_stop(&home, &registry, &id, "Stop");
        assert_eq!(block.is_some(), blocks, "{profile}");
        done(registry.into_inner().unwrap(), home);
    }
}

/// SF-3: the policy's `needs_you` never replaces an ask already open on the item; with none open it raises its own,
/// asked as `policy:<place>`.
#[test]
fn policy_sf3_needs_you_keeps_an_open_ask() {
    for agent_asked in [true, false] {
        let (home, mut core, id, task) = seated("unattended");
        core.queue
            .acp_ask(&id, queue::Kind::Permission, "Run cargo test".into())
            .unwrap();
        let ledger = crate::ledger::Ledger::open(&home);
        if agent_asked {
            let ask =
                crate::ledger::Ask::new("ask-a", "Which file?", vec![], id.clone(), 1).unwrap();
            ledger
                .change_task_with_wakes(&task, |t, _| {
                    t.set_ask(ask.clone())?;
                    Ok(true)
                })
                .unwrap();
        }
        let registry = std::sync::Mutex::new(core);
        crate::policy::run::pass(&registry, &home, queue::now_ms() + 11 * 60_000);
        let now = ledger
            .list()
            .unwrap()
            .into_iter()
            .find(|t| t.id == task)
            .unwrap();
        let ask = now.ask.expect("the item reads needs_you");
        match agent_asked {
            true => assert_eq!(ask.id, "ask-a", "the agent's question stays"),
            false => assert_eq!(ask.by, crate::policy::identity(&home)),
        }
        done(registry.into_inner().unwrap(), home);
    }
}

/// MF-4: a pending replacement is stored on the item, so a core that restarts still follows it up: with no exit
/// proof past `STOP_PROOF_MS` the item reads `needs_you` (stop_unknown) and the record goes; an item the owner holds
/// gets no replacement and no ask.
#[test]
fn policy_mf4_a_stored_pending_replacement_is_followed_up_after_a_restart() {
    for owner in [false, true] {
        let (home, core, _, task) = seated("unattended");
        let ledger = crate::ledger::Ledger::open(&home);
        let pending = crate::policy::PendingReplace {
            old: "gone-session".into(),
            name: "Builder".into(),
            kind: None,
            proc_id: None,
            at: 1,
        };
        ledger
            .change_task_with_wakes(&task, |t, _| {
                t.replacing = Some(pending.clone());
                if owner {
                    t.custody.holder = CustodyHolder::Owner;
                }
                Ok(true)
            })
            .unwrap();
        let read = || {
            ledger
                .list()
                .unwrap()
                .into_iter()
                .find(|t| t.id == task)
                .unwrap()
        };
        assert_eq!(read().replacing, Some(pending.clone()), "stored");
        let registry = std::sync::Mutex::new(core);
        // A clock just past the proof wait (and far before the seat's own activity: nothing else fires).
        crate::policy::run::pass(&registry, &home, 1 + 2 * 60_000);
        let now = read();
        assert_eq!(now.replacing, None, "followed up once");
        match owner {
            false => assert!(now.ask.unwrap().text.contains("stop_unknown")),
            true => assert!(now.ask.is_none(), "the owner holds it"),
        }
        done(registry.into_inner().unwrap(), home);
    }
}
