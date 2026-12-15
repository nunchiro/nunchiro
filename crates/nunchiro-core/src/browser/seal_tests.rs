use super::*;
use crate::api::Request;

fn temp_home(name: &str) -> PathBuf {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("browser-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    home
}

fn read_features(core: &mut crate::sessions::Sessions) -> serde_json::Value {
    match core
        .handle(Request::QuitSettings {
            patch: Default::default(),
        })
        .unwrap()
    {
        Reply::QuitSettings { settings } => serde_json::to_value(settings.features).unwrap(),
        other => panic!("unexpected reply: {other:?}"),
    }
}

#[test]
fn unpicked_agent_space_is_sealed_on_new_install() {
    let home = temp_home("new-install-sealed");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let features = read_features(&mut core);
    assert_eq!(features["browser.agent_default"], "sealed");
    assert!(
        core.queue
            .owner_items()
            .iter()
            .all(|i| !i.text.contains("Agent browsers share your logins"))
    );
    // Once settings.json is created, sealed persists across restarts without raising a card.
    let patch = serde_json::from_value(serde_json::json!({"keep_awake": true})).unwrap();
    core.handle(Request::QuitSettings { patch }).unwrap();
    drop(core);
    let mut reopened = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(
        read_features(&mut reopened)["browser.agent_default"],
        "sealed"
    );
    assert!(reopened.queue.owner_items().is_empty());
    drop(reopened);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn fresh_install_keeps_sealed_after_crash_before_save() {
    let home = temp_home("new-install-sigkill");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(read_features(&mut core)["browser.agent_default"], "sealed");
    // Simulate serve_locked writing core.token and being killed (SIGKILL) before any save() or quit_settings write.
    std::fs::write(home.join("core.token"), "ephemeral-token").unwrap();
    drop(core);

    let mut reopened = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(
        read_features(&mut reopened)["browser.agent_default"],
        "sealed"
    );
    assert!(
        reopened
            .queue
            .owner_items()
            .iter()
            .all(|i| !i.text.contains("Agent browsers share your logins")),
        "fresh install must never downgrade to built-in or raise migration card after restart"
    );
    drop(reopened);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn fresh_install_keeps_sealed_after_non_quit_settings_write() {
    let home = temp_home("new-install-pr-live");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(read_features(&mut core)["browser.agent_default"], "sealed");
    // Non-quit_settings write (pr_live) writes settings.json before any save() or quit_settings patch.
    core.pr_live(Some(true), None, None).unwrap();
    drop(core);

    let mut reopened = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(
        read_features(&mut reopened)["browser.agent_default"],
        "sealed"
    );
    assert!(
        reopened
            .queue
            .owner_items()
            .iter()
            .all(|i| !i.text.contains("Agent browsers share your logins"))
    );
    drop(reopened);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn existing_install_keeps_built_in_until_card_is_answered() {
    let home = temp_home("existing-yes");
    std::fs::write(home.join("settings.json"), r#"{"keep_awake":true}"#).unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert!(read_features(&mut core)["browser.agent_default"].is_null());
    assert!(core.queue.owner_items().is_empty());
    assert!(crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    assert!(!crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    let cards = core.queue.owner_items();
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0].text,
        "Agent browsers share your logins today. Seal them?"
    );
    let card_id = cards[0].id.clone();
    drop(core);
    // Restarting before answering keeps built-in and does not duplicate the card.
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert!(read_features(&mut core)["browser.agent_default"].is_null());
    assert_eq!(core.queue.owner_items().len(), 1);
    assert!(!crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    assert_eq!(core.queue.owner_items().len(), 1);
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: card_id,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: false,
    }))
    .unwrap();
    assert_eq!(read_features(&mut core)["browser.agent_default"], "sealed");
    assert!(core.queue.owner_items().is_empty());
    drop(core);
    // Never repeats after Yes.
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(read_features(&mut core)["browser.agent_default"], "sealed");
    assert!(!crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    assert!(core.queue.owner_items().is_empty());
    drop(core);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn existing_install_card_no_writes_built_in_and_never_repeats() {
    let home = temp_home("existing-no");
    std::fs::write(home.join("settings.json"), "{}").unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert!(core.queue.owner_items().is_empty());
    assert!(crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    let card_id = core.queue.owner_items()[0].id.clone();
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: card_id,
        answer: crate::queue::Answer::Deny,
        confirmed: false,
    }))
    .unwrap();
    assert_eq!(
        read_features(&mut core)["browser.agent_default"],
        "built-in"
    );
    assert!(core.queue.owner_items().is_empty());
    drop(core);
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert_eq!(
        read_features(&mut core)["browser.agent_default"],
        "built-in"
    );
    assert!(!crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    assert!(core.queue.owner_items().is_empty());
    drop(core);
    let _ = std::fs::remove_dir_all(home);

    // An existing install with sessions.json but no settings.json also keeps built-in + deferred card.
    let home_sessions = temp_home("existing-sessions-only");
    std::fs::write(
        home_sessions.join("sessions.json"),
        r#"{"version":1,"sessions":[]}"#,
    )
    .unwrap();
    let mut core = crate::sessions::Sessions::open(&home_sessions).unwrap();
    assert!(read_features(&mut core)["browser.agent_default"].is_null());
    assert!(core.queue.owner_items().is_empty());
    assert!(crate::sessions::settings::flush_pending_seal_agent_browser_ask(&mut core));
    assert_eq!(core.queue.owner_items().len(), 1);
    drop(core);
    let _ = std::fs::remove_dir_all(home_sessions);
}

#[test]
fn session_cannot_write_agent_default() {
    let home = temp_home("session-agent-default");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let caller = crate::grants::Caller {
        id: "s1".into(),
        project: home.clone(),
    };
    for val in ["built-in", "sealed"] {
        let patch =
            serde_json::from_value(serde_json::json!({"features": {"browser.agent_default": val}}))
                .unwrap();
        assert_eq!(
            core.handle_agent(&caller, Request::QuitSettings { patch })
                .unwrap_err(),
            "operation not granted"
        );
    }
    assert_eq!(read_features(&mut core)["browser.agent_default"], "sealed");
    // Input variants: null, empty, wrong case, unknown, non-string, UTF-8, oversized are all refused.
    for bad in [
        serde_json::json!(null),
        serde_json::json!(""),
        serde_json::json!("Sealed"),
        serde_json::json!("built_in"),
        serde_json::json!("none"),
        serde_json::json!(true),
        serde_json::json!(123),
        serde_json::json!("밀봉"),
        serde_json::json!("x".repeat(5000)),
    ] {
        let patch =
            serde_json::from_value(serde_json::json!({"features": {"browser.agent_default": bad}}))
                .unwrap();
        assert!(
            core.handle(Request::QuitSettings { patch }).is_err(),
            "must refuse invalid browser.agent_default: {bad}"
        );
    }
    drop(core);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn existing_install_startup_snapshot_omits_seal_agent_browser_for_v010_compat() {
    let home = temp_home("existing-v010-compat");
    std::fs::write(home.join("core.token"), "existing-v010-token").unwrap();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    assert!(read_features(&mut core)["browser.agent_default"].is_null());
    match core
        .handle(Request::Session(crate::api::SessionReq::List))
        .unwrap()
    {
        Reply::Snapshot {
            owner_decisions, ..
        } => {
            assert!(
                owner_decisions
                    .iter()
                    .all(|d| !matches!(d.owner, Some(crate::queue::OwnerAsk::SealAgentBrowser))),
                "startup snapshot must omit seal_agent_browser before owner WS or browser action: {owner_decisions:?}"
            );
        }
        other => panic!("unexpected reply: {other:?}"),
    }
    let queue_disk = std::fs::read_to_string(home.join("queue.json")).unwrap_or_default();
    assert!(
        !queue_disk.contains("seal_agent_browser"),
        "queue.json must not contain seal_agent_browser at startup: {queue_disk}"
    );
    drop(core);
    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn you_space_still_refuses_verbs() {
    let home = temp_home("you-refuses-verbs");
    for space in [YOU, "you:a1", "you:tab99", ""] {
        let err = run(
            &home,
            space,
            Verb::Open {
                url: "https://example.com".into(),
            },
            Duration::from_millis(50),
        )
        .unwrap_err();
        assert!(
            err.contains("owner's own browser"),
            "space={space:?}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(home);
}
