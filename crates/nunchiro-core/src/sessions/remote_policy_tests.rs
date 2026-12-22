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
/// changed by its closure. Returns, per row, whether that Lead reaches it.
fn reached_after_restart(
    tag: &str,
    rows: &[(&str, Change)],
    caller: impl Fn(&std::path::Path) -> crate::grants::Caller,
) -> Vec<bool> {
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
    let caller = caller(&home);
    let reached = rows
        .iter()
        .map(|(id, _)| {
            let get = crate::api::SessionReq::AgentGet {
                id: (*id).to_string(),
            };
            core.check_remote_agent(&caller, &get.into()).is_ok()
        })
        .collect();
    drop(core);
    let _ = fs::remove_dir_all(&home);
    reached
}
fn lead_of(epoch: &str, lead: &str, project: std::path::PathBuf) -> crate::grants::Caller {
    crate::grants::Caller {
        id: crate::machines::forwarded_caller_id(epoch, lead),
        project,
    }
}
fn git(at: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    for name in crate::process::FIXTURE_SCRUB {
        command.env_remove(name);
    }
    let out = command.arg("-C").arg(at).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
fn repository(at: &std::path::Path) {
    fs::create_dir_all(at).unwrap();
    git(at, &["init", "-q"]);
    let name = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    let commit = ["commit", "-q", "--allow-empty", "-m", "initial"];
    git(at, &[&name[..], &commit[..]].concat());
}
fn worktree(repo: &std::path::Path, at: &std::path::Path) {
    git(
        repo,
        &["worktree", "add", "-q", "--detach", at.to_str().unwrap()],
    );
}

#[test]
fn a_restart_gives_a_forwarded_lead_only_the_workers_it_was_given() {
    use crate::api::SessionState;
    let reached = reached_after_restart(
        "rows",
        &[
            ("given", &|_, _| {}),
            ("closed", &|row, _| row.state = SessionState::Closed),
            ("not-remote", &|row, _| row.remote_worker = false),
            ("no-parent", &|row, _| row.parent = None),
            ("other-form", &|row, _| row.parent = Some("lead".into())),
            // The owner's resume of a worker copies its parent; the Lead was never given that run.
            ("owner-resumed", &|row, _| {
                row.owned_from = vec!["given".into()]
            }),
        ],
        |home| lead_of(EPOCH, "lead", home.join("project")),
    );
    assert_eq!(reached, [true, false, false, false, false, false]);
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
        let reached = reached_after_restart(tag, &[("given", &|_, _| {})], |home| {
            lead_of(epoch, lead, home.join(project))
        });
        assert_eq!(reached, [expected], "{tag}");
    }
}
#[test]
fn a_restored_worker_must_still_sit_in_a_worktree_of_its_project() {
    let reached = reached_after_restart(
        "folders",
        &[
            ("worktree", &|row, home| {
                repository(&home.join("project"));
                row.cwd = home.join("wt");
                worktree(&row.project, &row.cwd);
            }),
            ("gone", &|row, home| row.cwd = home.join("gone")),
            ("plain", &|row, home| {
                row.cwd = home.join("plain");
                fs::create_dir(&row.cwd).unwrap();
            }),
            ("foreign", &|row, home| {
                repository(&home.join("foreign"));
                row.cwd = home.join("foreign-wt");
                worktree(&home.join("foreign"), &row.cwd);
            }),
        ],
        |home| lead_of(EPOCH, "lead", home.join("project")),
    );
    assert_eq!(reached, [true, false, false, false]);
}
