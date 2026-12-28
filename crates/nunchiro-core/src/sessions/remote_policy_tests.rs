use std::collections::BTreeMap;
use std::fs;

use crate::api::LifetimePatch;
use crate::sessions::Sessions;

// Carbon R2-M2: a peer's `permission_answers: true` is a Full access right; this Mac's own lock wins.
#[test]
fn remote_policy_answers_off_while_this_macs_allow_full_access_is_off() {
    let home = std::env::temp_dir().join(format!("nunchiro-remote-policy-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let caller = crate::grants::Caller {
        id: "peer-caller".into(),
        project: home.join("proj"),
    };
    core.remote.callers.insert(
        caller.id.clone(),
        crate::machines::Caller {
            id: caller.id.clone(),
            project: caller.project.clone(),
            permission_answers: true,
            after_reading: None,
            access: None,
        },
    );
    let seen = |core: &mut Sessions| {
        core.remote_policy(&caller, |s| {
            Ok(s.settings.agent_answers.get(&caller.project).copied())
        })
        .unwrap()
    };
    assert_eq!(
        seen(&mut core),
        Some(true),
        "unlocked: the peer's yes stands"
    );
    let mut features = BTreeMap::new();
    features.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Bool(false),
    );
    core.quit_settings(LifetimePatch {
        features: Some(features),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(seen(&mut core), Some(false), "locked: never a remote yes");
    let _ = fs::remove_dir_all(&home);
}

// Carbon M1 + Fable S2: Origin enforces eff_access (clamped by allow_full_access) on relayed SetMode and raw Shift+Tab.
#[test]
fn origin_refuses_remote_set_mode_and_shift_tab_above_eff_access() {
    use crate::api::Request;
    use crate::machines::{Config, MachineAccess};

    let home = std::env::temp_dir().join(format!(
        "nunchiro-origin-set-mode-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let set_mode = |mode: &str| {
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: "s1".into(),
            mode: mode.into(),
        })
    };
    let send_keys = |k: &str| {
        Request::Chat(crate::api::ChatReq::SendKeys {
            id: "s1".into(),
            keys: vec![k.into()],
            seen: vec![],
            composer: false,
        })
    };
    let send_text = |t: &str| {
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s1".into(),
            text: t.into(),
            seen: vec![],
            composer: false,
            unheard: false,
        })
    };
    let set_box_access = |core: &mut Sessions, access: MachineAccess| {
        core.settings.machines.insert(
            "box".into(),
            Config {
                access,
                ..Default::default()
            },
        );
    };

    // 1. ApprovalRequired -> allows manual/plan; refuses accept edits, auto, bypass, and raw Shift+Tab.
    set_box_access(&mut core, MachineAccess::ApprovalRequired);
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("manual"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("plan"))
            .is_ok()
    );
    for mode in ["accept edits", "auto", "bypass permissions"] {
        assert!(
            core.remote_authorize(None, "box", None, &set_mode(mode))
                .is_err(),
            "ApprovalRequired must refuse SetMode({mode})"
        );
    }
    assert!(
        core.remote_authorize(None, "box", None, &send_keys("shift+tab"))
            .is_err(),
        "ApprovalRequired must refuse SendKeys shift+tab"
    );
    for seq in ["\x1b[Z", "\x1b[9;2u", "\u{9b}Z"] {
        assert!(
            core.remote_authorize(None, "box", None, &send_text(seq))
                .is_err(),
            "ApprovalRequired must refuse SendText {seq:?}"
        );
    }
    assert!(
        core.remote_authorize(None, "box", None, &send_text("hello"))
            .is_ok()
    );

    // 2. AutoAcceptEdits -> allows accept edits; refuses auto, bypass, raw Shift+Tab.
    set_box_access(&mut core, MachineAccess::AutoAcceptEdits);
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("accept edits"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("auto"))
            .is_err()
    );
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("bypass permissions"))
            .is_err()
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_keys("shift+tab"))
            .is_err()
    );

    // 3. Auto -> allows auto; refuses bypass and raw Shift+Tab.
    set_box_access(&mut core, MachineAccess::Auto);
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("auto"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("bypass permissions"))
            .is_err()
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_text("\x1b[Z"))
            .is_err()
    );

    // 4. FullAccess with allow_full_access=true -> allows bypass and raw Shift+Tab.
    set_box_access(&mut core, MachineAccess::FullAccess);
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("bypass permissions"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_keys("shift+tab"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_text("\x1b[Z"))
            .is_ok()
    );

    // 5. FullAccess with allow_full_access=false -> clamped to Auto: refuses bypass and raw Shift+Tab!
    let mut features = BTreeMap::new();
    features.insert(
        crate::caps::ALLOW_FULL_ACCESS_KEY.into(),
        serde_json::Value::Bool(false),
    );
    core.quit_settings(LifetimePatch {
        features: Some(features),
        ..Default::default()
    })
    .unwrap();
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("auto"))
            .is_ok()
    );
    assert!(
        core.remote_authorize(None, "box", None, &set_mode("bypass permissions"))
            .is_err(),
        "FullAccess link with allow_full_access=false must refuse SetMode(bypass permissions)"
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_keys("shift+tab"))
            .is_err(),
        "FullAccess link with allow_full_access=false must refuse raw Shift+Tab"
    );
    assert!(
        core.remote_authorize(None, "box", None, &send_text("\x1b[Z"))
            .is_err(),
        "FullAccess link with allow_full_access=false must refuse raw Shift+Tab escape"
    );

    let _ = fs::remove_dir_all(&home);
}

// Carbon S1.2 + S2: check_route_mismatch covers all newly forwardable session ops, and route_owner_request
// applies the listed-alias guard before dispatching / calling remember().
#[test]
fn route_mismatch_covers_remote_chat_ops_and_route_owner_guards_unlisted_alias() {
    use crate::api::Request;
    use crate::machines::{self, policy};

    let home = std::env::temp_dir().join(format!(
        "nunchiro-route-guard-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    core.settings
        .machines
        .insert("macbook".into(), machines::Config::default());
    assert!(core.remote.routes.record("s-rem", "macbook", None, None, 1));

    // Carbon S1.2: every newly forwardable session-targeted op must trigger route mismatch against "other".
    let ops: Vec<Request> = vec![
        Request::Chat(crate::api::ChatReq::ChatPage {
            id: "s-rem".into(),
            before: None,
            after: None,
            generation: None,
        }),
        Request::Chat(crate::api::ChatReq::SessionContext {
            id: "s-rem".into(),
            refresh: false,
        }),
        Request::PrChip { id: "s-rem".into() },
        Request::Permission(crate::api::PermissionReq::SetMode {
            id: "s-rem".into(),
            mode: "plan".into(),
        }),
        Request::Chat(crate::api::ChatReq::HandoffPreview {
            id: "s-rem".into(),
            through: None,
            last_five: true,
        }),
        Request::Chat(crate::api::ChatReq::DiffList {
            session: "s-rem".into(),
            scope: Default::default(),
            git: false,
            fresh: false,
        }),
        Request::Chat(crate::api::ChatReq::DiffFile {
            session: "s-rem".into(),
            path: "a.rs".into(),
            scope: Default::default(),
        }),
        Request::FilesList {
            root: "s-rem".into(),
            path: String::new(),
        },
        Request::FileRead {
            root: "s-rem".into(),
            path: "a.rs".into(),
        },
        Request::FilesSearch {
            root: "s-rem".into(),
            query: "fn".into(),
            path: String::new(),
            names: false,
        },
    ];
    for req in &ops {
        let err = machines::check_route_mismatch(&core, "other", req)
            .expect_err(&format!("expected mismatch for {req:?}"));
        assert_eq!(err, "session s-rem is on macbook", "{req:?}");
        assert!(machines::check_route_mismatch(&core, "macbook", req).is_ok());
    }
    // root == "data" is local data folder, never a session mismatch.
    assert!(
        machines::check_route_mismatch(
            &core,
            "other",
            &Request::FilesList {
                root: "data".into(),
                path: String::new()
            }
        )
        .is_ok()
    );

    // Carbon S2: route_owner_request must NOT route to an unlisted ghost alias!
    assert!(core.remote.routes.record("s-ghost", "ghost", None, None, 2));
    assert_eq!(
        machines::route_owner_request(
            &core,
            &Request::Chat(crate::api::ChatReq::ChatPage {
                id: "s-ghost".into(),
                before: None,
                after: None,
                generation: None,
            })
        ),
        None,
        "unlisted alias must be rejected by route_owner_request"
    );

    // A listed ReadOnly alias in v2 IS allowed to route!
    let mut v2 = policy::load_v2(&home).unwrap();
    v2.machines.entry("ro-box".into()).or_default().read_only = Some(policy::ReadOnlyLink {
        host: Some("ro.local".into()),
        ..Default::default()
    });
    policy::save_v2(&home, &v2).unwrap();
    assert!(core.remote.routes.record("s-ro", "ro-box", None, None, 3));
    assert_eq!(
        machines::route_owner_request(
            &core,
            &Request::Chat(crate::api::ChatReq::ChatPage {
                id: "s-ro".into(),
                before: None,
                after: None,
                generation: None,
            })
        ),
        Some("ro-box".into())
    );

    let _ = fs::remove_dir_all(&home);
}

const EPOCH: &str = "12345678-1234-1234-1234-1234567890ab";

type Change<'a> = &'a dyn Fn(&mut crate::api::Session, &std::path::Path);

/// A core that opened on `rows`, as after a restart; each row is a worker a forwarded Lead started in `project`,
/// changed by its closure.
fn after_restart<T>(
    tag: &str,
    rows: &[(&str, Change)],
    look: impl FnOnce(&mut Sessions, &std::path::Path) -> T,
) -> T {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-remote-link-{tag}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(home.join("project")).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    let project = home.join("project");
    let mut core = Sessions::open(&home).unwrap();
    for (id, change) in rows {
        let mut row = crate::sessions::start::tests_seed_meta(
            id,
            crate::api::AgentKind::Claude,
            &project,
            false,
            false,
            None,
        );
        row.remote_worker = true;
        row.parent = Some(crate::machines::forwarded_caller_id(EPOCH, "lead"));
        row.state = crate::api::SessionState::Exited;
        change(&mut row, &home);
        core.insert_test_entry(row);
    }
    core.save().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    let seen = look(&mut core, &home);
    drop(core);
    let _ = fs::remove_dir_all(&home);
    seen
}
fn reaches(core: &mut Sessions, caller: &crate::grants::Caller, id: &str) -> bool {
    let get = crate::api::SessionReq::AgentGet { id: id.into() };
    core.check_remote_agent(caller, &get.into()).is_ok()
}
fn lead_of(epoch: &str, lead: &str, project: std::path::PathBuf) -> crate::grants::Caller {
    crate::grants::Caller {
        id: crate::machines::forwarded_caller_id(epoch, lead),
        project,
    }
}

#[test]
fn a_restart_gives_a_forwarded_lead_only_the_workers_it_was_given() {
    use crate::api::SessionState;
    let rows: &[(&str, Change)] = &[
        ("given", &|_, _| {}),
        ("closed", &|row, _| row.state = SessionState::Closed),
        ("not-remote", &|row, _| row.remote_worker = false),
        ("no-parent", &|row, _| row.parent = None),
        ("other-form", &|row, _| row.parent = Some("lead".into())),
        // The owner's resume of a worker copies its parent; the Lead was never given that run.
        ("owner-resumed", &|row, _| {
            row.owned_from = vec!["given".into()]
        }),
    ];
    let (reached, linked) = after_restart("rows", rows, |core, home| {
        let lead = lead_of(EPOCH, "lead", home.join("project"));
        let reached: Vec<_> = rows
            .iter()
            .map(|(id, _)| reaches(core, &lead, id))
            .collect();
        (reached, core.grants.parents.clone())
    });
    assert_eq!(reached, [true, false, false, false, false, false]);
    // No link at all for the others: a parent of another form names no caller this Lead could be refused as.
    assert_eq!(linked.into_keys().collect::<Vec<_>>(), ["given"]);
}
#[test]
fn a_restored_worker_answers_only_the_same_lead_core_run_and_project() {
    let other_epoch = "22345678-1234-1234-1234-1234567890ab";
    for (tag, caller, expected) in [
        ("same", (EPOCH, "lead", "project"), true),
        ("lead", (EPOCH, "lead-2", "project"), false),
        ("epoch", (other_epoch, "lead", "project"), false),
        ("project", (EPOCH, "lead", "other"), false),
    ] {
        let (epoch, lead, project) = caller;
        let reached = after_restart(tag, &[("given", &|_, _| {})], |core, home| {
            reaches(core, &lead_of(epoch, lead, home.join(project)), "given")
        });
        assert_eq!(reached, expected, "{tag}");
    }
}
/// The right before the restart never looked at the worker's folder, so the start of the core does not either: a volume
/// that does not answer would hold it. A folder condition loses these rows; a full snapshot of an ended row, which
/// reads its folder, is counted.
#[test]
fn the_start_restores_a_forwarded_worker_without_its_folder() {
    let rows: &[(&str, Change)] = &[
        ("gone", &|row, home| row.cwd = home.join("gone")),
        ("plain", &|row, home| {
            row.cwd = home.join("plain");
            fs::create_dir(&row.cwd).unwrap();
        }),
        ("subfolder", &|row, home| {
            row.project = home.join("project/sub");
            row.cwd = home.join("gone/sub");
        }),
    ];
    after_restart("folders", rows, |core, home| {
        let built = core.snapshots.load(std::sync::atomic::Ordering::SeqCst);
        for (id, project) in [
            ("gone", "project"),
            ("plain", "project"),
            ("subfolder", "project/sub"),
        ] {
            let lead = lead_of(EPOCH, "lead", home.join(project));
            assert!(reaches(core, &lead, id), "{id}");
            // The state it ended in counts as told, as for a worker of a local parent.
            let seq = core.queue.attention(id).completion_seq;
            let told = [(crate::sessions::wake::Reached::Exited, seq)];
            assert!(core.wakes[id].iter().eq(&told), "{id}");
        }
        assert_eq!(built, 0, "the start built snapshots of ended rows");
    });
}
/// The same for a worker that ran on while no core did: its finished turn counts as told, and no snapshot is built.
#[test]
fn the_start_restores_a_running_forwarded_worker_without_a_snapshot() {
    use crate::api::{AgentKind, Request, SessionState};
    crate::sessions::tests::fake_agents();
    // A short name: the holder's socket is bound under this home.
    let home = std::env::temp_dir().join(format!("ns-rl-{}-0", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(home.join("project")).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    let lead = lead_of(EPOCH, "lead", home.join("project"));
    let mut core = Sessions::open(&home).unwrap();
    let worker = crate::sessions::tests::cat_as(&mut core, &lead.project, AgentKind::Claude);
    let meta = &mut core.entry(&worker).unwrap().meta;
    meta.parent = Some(lead.id.clone());
    meta.remote_worker = true;
    core.queue.acp_turn(&worker, true).unwrap();
    core.queue.acp_turn(&worker, false).unwrap();
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    let built = core.snapshots.load(std::sync::atomic::Ordering::SeqCst);
    let state = core.entry(&worker).unwrap().meta.state;
    let reached = reaches(&mut core, &lead, &worker);
    let told = core.wakes.get(&worker).cloned().unwrap_or_default();
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(&home);
    assert_eq!(state, SessionState::Running);
    assert!(reached);
    let done = [(crate::sessions::wake::Reached::Done, 1)];
    assert!(told.iter().eq(&done), "{told:?}");
    assert_eq!(built, 0, "the start built a snapshot of the running row");
}
/// The owner resumes the worker from another Mac: the run is marked as started from there and copies the parent, but
/// the Lead was not given it, before or after a restart.
#[test]
fn an_owners_resume_from_another_mac_gives_the_earlier_lead_nothing() {
    use crate::api::{AgentKind, MachineReq, Reply, Request, SessionReq};
    crate::sessions::tests::fake_agents();
    let home = std::env::temp_dir().join(format!(
        "nunchiro-remote-resume-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(home.join("project")).unwrap();
    let home = fs::canonicalize(&home).unwrap();
    let project = home.join("project");
    let lead = lead_of(EPOCH, "lead", project.clone());
    let conversation = crate::store::new_id().unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let worker = crate::sessions::tests::cat_as(&mut core, &project, AgentKind::Claude);
    let meta = &mut core.entry(&worker).unwrap().meta;
    meta.agent_session_id = Some(conversation.clone());
    meta.parent = Some(lead.id.clone());
    meta.remote_worker = true;
    core.grants.parents.insert(worker.clone(), lead.id.clone());
    assert!(reaches(&mut core, &lead, &worker));
    core.handle(SessionReq::Close { id: worker.clone() }.into())
        .unwrap();
    let registry = std::sync::Mutex::new(core);
    let start = SessionReq::Start {
        session: crate::api::StartSession {
            kind: AgentKind::Claude,
            project,
            worktree: false,
            label: "resumed".into(),
            args: vec![],
            model: None,
            effort: None,
            resume: Some(conversation),
            account: None,
            permission_mode: None,
        },
        folder: None,
        env: BTreeMap::new(),
        receipt: None,
    };
    let admitted = Request::Machine(MachineReq::Admit {
        cap: Some(4),
        start: Box::new(Request::Machine(MachineReq::MachineStart {
            access: crate::machines::MachineAccess::FullAccess,
            start: Box::new(start.into()),
        })),
    });
    let reply = crate::server::dispatch_destination_start_for_test(&registry, &home, "", admitted);
    let mut core = registry.into_inner().unwrap();
    let before = reply.as_ref().ok().map(|reply| {
        let Reply::Started { session, .. } = reply else {
            panic!("not started: {reply:?}")
        };
        (session.id.clone(), reaches(&mut core, &lead, &session.id))
    });
    core.handle(Request::Stop).unwrap();
    drop(core);
    let (resumed, before) = before.unwrap_or_else(|| panic!("{reply:?}"));
    let mut core = Sessions::open(&home).unwrap();
    let row = core.entry(&resumed).unwrap().meta.clone();
    let after = reaches(&mut core, &lead, &resumed);
    drop(core);
    let _ = fs::remove_dir_all(&home);
    // Only `owned_from` tells this row from one the Lead was given.
    assert!(row.remote_worker);
    assert_ne!(row.state, crate::api::SessionState::Closed);
    assert_eq!(row.parent, Some(lead.id));
    assert_eq!(row.owned_from, [worker]);
    assert_eq!((before, after), (false, false));
}
