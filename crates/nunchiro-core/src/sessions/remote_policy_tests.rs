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
