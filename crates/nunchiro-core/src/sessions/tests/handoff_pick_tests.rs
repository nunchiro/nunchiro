//! OD28-01i: a hand-off names the model and effort its target starts on. They go in at the start (argv for Claude and
//! Codex, the start's config for an ACP agent), only when the target offers them; no pick starts as before.
use super::*;

/// These run in Full access. A fake agent shows no mode, and a session without one takes no work while it runs.
pub(super) fn in_full_access(core: &mut Sessions, ids: &[&str]) {
    for id in ids {
        let entry = core.entries.get_mut(*id).unwrap();
        let full = Some(crate::api::PermissionChoice::FullAccess);
        entry.meta.ran_mode = Some("full-access".into());
        (entry.meta.start_mode, entry.observer.mode) = (full, full);
    }
}

/// The window's `handoff_send` request, as the tests name its parts.
pub(super) fn handoff_send(
    registry: &std::sync::Mutex<Sessions>,
    stopping: Option<&std::sync::atomic::AtomicBool>,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    text: &str,
    (model, effort): crate::sessions::handoff::Pick,
) -> Response {
    let request = ChatReq::HandoffSend {
        from: from.into(),
        to,
        text: text.into(),
        acp_agent: acp_agent.map(Into::into),
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    };
    crate::sessions::handoff_send(registry, stopping, &request)
}

/// A Codex session to hand off from, and an approved Claude that writes its command line to `argv.log`.
fn pick_core(name: &str) -> (std::sync::Mutex<Sessions>, ScratchDir, String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    fake_agents();
    let home = scratch(name);
    let (path, log) = (home.join("my-claude"), home.join("argv.log"));
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo '2.1.310 (Claude Code)'; exit 0; }}\nprintf '%s\\n' \"$@\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\nexec cat >/dev/null\n",
        log.display()
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let kind = AgentKind::Claude;
    let check =
        crate::approval::command_check(&home, kind, path.display().to_string(), vec![], vec![])
            .unwrap();
    crate::approval::command_grant(&home, kind, check.hash.as_deref().unwrap()).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let from = cat_as(&mut core, &home, AgentKind::Codex);
    // Claude's last run, which a hand-off with no pick starts on.
    let last = cat_as(&mut core, &home, AgentKind::Claude);
    let meta = &mut core.entries.get_mut(&last).unwrap().meta;
    meta.model = Some("sonnet".into());
    meta.effort = Some("low".into());
    (std::sync::Mutex::new(core), home, from, log)
}

/// The started Claude's command line, once it has written it.
fn argv_of(log: &Path) -> Vec<String> {
    wait_for("the agent wrote its argv", &mut || log.exists());
    fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(String::from)
        .collect()
}

fn has(argv: &[String], pair: [&str; 2]) -> bool {
    argv.windows(2).any(|w| w == pair)
}

#[test]
fn handoff_with_a_model_and_effort_starts_the_target_on_them() {
    let (registry, home, from, log) = pick_core("handoff-pick-start");
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Claude,
        None,
        "go on",
        (Some("opus"), Some("high")),
    );
    let Ok(Reply::Switched { session, .. }) = reply else {
        panic!("{reply:?}");
    };
    let argv = argv_of(&log);
    assert!(has(&argv, ["--model", "opus"]), "{argv:?}");
    assert!(has(&argv, ["--effort", "high"]), "{argv:?}");
    assert!(
        !argv.iter().any(|a| a == "sonnet" || a == "low"),
        "{argv:?}"
    );
    assert_eq!(session.model.as_deref(), Some("opus"));
    assert_eq!(session.effort.as_deref(), Some("high"));
    end_handoff(registry, home);
}

#[test]
fn handoff_with_no_pick_starts_on_the_last_run_model_as_before() {
    let (registry, home, from, log) = pick_core("handoff-pick-none");
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Claude,
        None,
        "go on",
        (None, None),
    );
    assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
    let argv = argv_of(&log);
    assert!(has(&argv, ["--model", "sonnet"]), "{argv:?}");
    assert!(has(&argv, ["--effort", "low"]), "{argv:?}");
    end_handoff(registry, home);
}

#[test]
fn handoff_with_a_model_or_effort_not_offered_is_refused_and_starts_nothing() {
    let (registry, home, from, log) = pick_core("handoff-pick-refused");
    // A Codex model from the fixed list (its live list, read first, may differ in levels), with a level no list has.
    let luna = "gpt-6-luna";
    let cases: [(AgentKind, Option<&str>, Option<&str>, &str); 7] = [
        (AgentKind::Claude, Some("gpt-9-nope"), None, "unknown model"),
        (
            AgentKind::Claude,
            Some("--dangerously-skip-permissions"),
            None,
            "unknown model",
        ),
        (
            AgentKind::Claude,
            Some("opus; rm -rf /"),
            None,
            "unknown model",
        ),
        (
            AgentKind::Claude,
            Some("opus"),
            Some("ultra"),
            "unknown effort",
        ),
        (AgentKind::Claude, None, Some("--x"), "unknown effort"),
        (AgentKind::Codex, Some("opus"), None, "unknown model"),
        (
            AgentKind::Codex,
            Some(luna),
            Some("turbo"),
            "unknown effort",
        ),
    ];
    // Handing off from Claude, so Codex is another agent.
    let claude_from = {
        let mut core = registry.lock().unwrap();
        cat_as(&mut core, &home, AgentKind::Claude)
    };
    let before = handoff_leftovers(&registry, &home);
    for (to, model, effort, why) in cases {
        let from = if to == AgentKind::Codex {
            &claude_from
        } else {
            &from
        };
        let reply = handoff_send(&registry, None, from, to, None, "go on", (model, effort));
        let error = reply.err().unwrap_or_default();
        assert!(error.contains(why), "{to:?} {model:?} {effort:?}: {error}");
        assert_eq!(
            handoff_leftovers(&registry, &home),
            before,
            "{model:?} {effort:?}"
        );
    }
    assert!(!log.exists(), "no agent started");
    end_handoff(registry, home);
}

#[test]
fn handoff_to_codex_takes_a_listed_model_and_level() {
    let (registry, home, _, _) = pick_core("handoff-pick-codex");
    let from = {
        let mut core = registry.lock().unwrap();
        cat_as(&mut core, &home, AgentKind::Claude)
    };
    let (_, Err(launch)) = registry
        .lock()
        .unwrap()
        .handoff_target(
            &from,
            AgentKind::Codex,
            None,
            (Some("gpt-6-luna"), Some("high")),
        )
        .unwrap()
    else {
        panic!("a new Codex starts");
    };
    assert_eq!(launch.start.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(launch.start.effort.as_deref(), Some("high"));
    drop(launch);
    end_handoff(registry, home);
}

/// An ACP agent's model and level are checked against the ones it last reported (the model chip's listing).
#[test]
fn handoff_to_an_acp_agent_takes_only_what_it_reported() {
    let (registry, home, from, _) = pick_core("handoff-pick-acp");
    let list = |values: &[&str]| {
        serde_json::json!({ "gem": values.iter().map(|v| serde_json::json!({"value": v, "label": v})).collect::<Vec<_>>() })
            .to_string()
    };
    fs::write(
        home.join("acp-models.json"),
        list(&["gem-pro", "gem-flash"]),
    )
    .unwrap();
    fs::write(home.join("acp-efforts.json"), list(&["low", "high"])).unwrap();
    let target = |pick: (Option<&str>, Option<&str>)| {
        registry
            .lock()
            .unwrap()
            .handoff_target(&from, AgentKind::Acp, Some("gem"), pick)
            .map(|(_, t)| {
                t.err()
                    .map(|l| (l.start.model.clone(), l.start.effort.clone()))
            })
    };
    assert_eq!(
        target((Some("gem-flash"), Some("high"))),
        Ok(Some((Some("gem-flash".into()), Some("high".into()))))
    );
    assert_eq!(target((None, None)), Ok(Some((None, None))), "as before");
    for (pick, why) in [
        ((Some("gem-ultra"), None), "model"),
        ((Some("gem-pro"), Some("max")), "thinking level"),
        ((None, Some("medium")), "thinking level"),
    ] {
        let error = target(pick).unwrap_err();
        assert!(
            error.contains(why) && error.contains("does not offer"),
            "{pick:?}: {error}"
        );
    }
    // An agent that reported nothing offers nothing to pick.
    let error = registry
        .lock()
        .unwrap()
        .handoff_target(
            &from,
            AgentKind::Acp,
            Some("other"),
            (Some("gem-pro"), None),
        )
        .map(|_| ())
        .unwrap_err();
    assert!(error.contains("does not offer"), "{error}");
    end_handoff(registry, home);
}

/// A target that already runs in the conversation keeps its model: a different pick is refused, not dropped; the same
/// one is reused. A resumed target starts on the pick.
#[test]
fn handoff_pick_meets_a_running_or_resumed_target() {
    let (registry, home, _, _) = pick_core("handoff-pick-running");
    let from = {
        let mut core = registry.lock().unwrap();
        cat_as(&mut core, &home, AgentKind::Claude)
    };
    let (conversation, codex) = {
        let mut core = registry.lock().unwrap();
        let id = cat_as(&mut core, &home, AgentKind::Codex);
        let conversation = store::new_id().unwrap();
        let meta = &mut core.entries.get_mut(&id).unwrap().meta;
        meta.conversation = Some(conversation.clone());
        meta.model = Some("gpt-6-sol".into());
        meta.effort = Some("high".into());
        core.entries.get_mut(&from).unwrap().meta.conversation = Some(conversation.clone());
        (conversation, id)
    };
    let before = handoff_leftovers(&registry, &home);
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "go on",
        (Some("gpt-6-luna"), None),
    );
    let error = reply.err().unwrap_or_default();
    assert!(error.contains("already runs"), "{error}");
    assert_eq!(handoff_leftovers(&registry, &home), before);
    assert!(handed(&registry, &codex).is_empty(), "nothing written");
    let same = registry.lock().unwrap().handoff_target(
        &from,
        AgentKind::Codex,
        None,
        (Some("gpt-6-sol"), Some("high")),
    );
    assert_eq!(
        same.map(|(_, t)| t.ok()),
        Ok(Some(codex.clone())),
        "the same pick is reused"
    );
    // Ended with a conversation to resume: the resume starts on the pick.
    {
        let mut core = registry.lock().unwrap();
        let meta = &mut core.entries.get_mut(&codex).unwrap().meta;
        meta.state = SessionState::Exited;
        meta.agent_session_id = Some(store::new_id().unwrap());
    }
    let (c, Err(launch)) = registry
        .lock()
        .unwrap()
        .handoff_target(
            &from,
            AgentKind::Codex,
            None,
            (Some("gpt-6-luna"), Some("low")),
        )
        .unwrap()
    else {
        panic!("a resume");
    };
    assert_eq!(c, conversation);
    assert!(launch.start.resume.is_some());
    assert_eq!(launch.start.model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(launch.start.effort.as_deref(), Some("low"));
    drop(launch);
    end_handoff(registry, home);
}

/// OD28-01i R2: the fake ACP agent `fake` (started with `modes`), as a hand-off from a Codex session starts it with
/// `pick`. It last reported the models `fast`, `smart` and `gone` (no longer live) and the levels `low` and `high`.
/// `owner`: the owner's permission for it, applied at its start. Returns the core, its home, the target and the log
/// of what the agent received.
fn acp_handoff(
    name: &str,
    modes: &[&str],
    owner: Option<crate::api::PermissionChoice>,
    pick: crate::sessions::handoff::Pick,
) -> (std::sync::Mutex<Sessions>, ScratchDir, String, PathBuf) {
    let home = scratch(name);
    let log = home.join("agent.log");
    let mut args = vec![
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/acp/fake_agent.py")
            .display()
            .to_string(),
        log.display().to_string(),
    ];
    args.extend(modes.iter().map(|m| m.to_string()));
    let toml = format!(
        "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(&home, "fake").unwrap();
    crate::approval::grant_agent(&home, "fake", &view.hash).unwrap();
    let list = |values: &[&str]| {
        serde_json::json!({ "fake": values.iter().map(|v| serde_json::json!({"value": v, "label": v})).collect::<Vec<_>>() })
            .to_string()
    };
    fs::write(
        home.join("acp-models.json"),
        list(&["fast", "smart", "gone"]),
    )
    .unwrap();
    fs::write(home.join("acp-efforts.json"), list(&["low", "high"])).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    if let Some(choice) = owner {
        core.set_agent_permission(AgentKind::Acp, choice, Some("fake"))
            .unwrap();
    }
    let from = cat_as(&mut core, &home, AgentKind::Codex);
    in_full_access(&mut core, &[&from]);
    let registry = std::sync::Mutex::new(core);
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "hand-off text",
        pick,
    );
    let Ok(Reply::Switched { session, .. }) = reply else {
        panic!("{reply:?}");
    };
    (registry, home, session.id, log)
}

/// The requests the agent received with `method`, in order.
fn received(log: &Path, method: &str) -> Vec<serde_json::Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["method"] == method)
        .collect()
}

/// Delivery passes, as the tick runs them, until `done`.
fn passes(
    registry: &std::sync::Mutex<Sessions>,
    what: &str,
    mut done: impl FnMut(&Sessions) -> bool,
) {
    wait_for(what, &mut || {
        let mut core = registry.lock().unwrap();
        core.flush_delivery().unwrap();
        done(&core)
    });
}

/// What the chat of `id` shows, one `role: text` row each.
fn chat_of(core: &Sessions, id: &str) -> String {
    core.entries[id].acp.as_ref().unwrap().read_tail(200, true)
}

/// After a pick or mode that did not apply: no prompt went in, and the hand-off text waits, stopped, in the new chat
/// (the composer's Cancel send puts it back in the box), however many passes follow.
fn assert_text_kept(registry: &std::sync::Mutex<Sessions>, id: &str, log: &Path) {
    for _ in 0..15 {
        registry.lock().unwrap().flush_delivery().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        received(log, "session/prompt").is_empty(),
        "nothing delivered"
    );
    let core = registry.lock().unwrap();
    let shown = core.snapshot_session(&core.entries[id].meta.clone());
    let row = shown
        .send_queue
        .iter()
        .find(|s| s.content.contains("hand-off text"))
        .expect("the hand-off row stays");
    assert_eq!(row.status, "queued");
    assert_eq!(shown.stopped_sends, vec![row.id.clone()], "shown stopped");
}

/// R1 MUST-FIX 1: the owner's Ask goes in first; when it cannot be set (no answer in 15 s) the seat takes no prompt,
/// sends no model or level after it, and says so; its stored mode stays the owner's.
#[test]
fn acp_handoff_startup_mode_timeout_keeps_ask_and_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-mode-timeout",
        &["modes:auto,request-review", "mode-set-hang"],
        Some(crate::api::PermissionChoice::Ask),
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the startup mode went in", |_| {
        !received(&log, "session/set_mode").is_empty()
    });
    assert!(
        received(&log, "session/set_config_option").is_empty(),
        "the mode goes before any model or level"
    );
    {
        let mut core = registry.lock().unwrap();
        let acp = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
        acp.backdate_mode_in_flight(std::time::Duration::from_secs(16));
        acp.backdate_setting(std::time::Duration::from_secs(16));
    }
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode")
    });
    assert_text_kept(&registry, &id, &log);
    assert!(received(&log, "session/set_config_option").is_empty());
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    assert_eq!(core.entries[&id].meta.ran_mode.as_deref(), Some("manual"));
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    assert!(!acp.ready());
    let refused = acp.prompt(&entry.meta, &mut core.queue, "x");
    assert!(refused.is_err(), "{refused:?}");
    drop(guard);
    end_handoff(registry, home);
}

/// R1 MUST-FIX 2: the model's set fails: no level goes onto the default model, no text goes in, and the chat says so.
#[test]
fn acp_handoff_model_error_sends_no_effort_and_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-model-error",
        &["set-model-fails"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("smart")
    });
    assert_text_kept(&registry, &id, &log);
    let sets = received(&log, "session/set_config_option");
    assert_eq!(sets.len(), 1, "the model only: {sets:?}");
    assert_eq!(sets[0]["params"]["configId"], "model");
    end_handoff(registry, home);
}

/// R1 MUST-FIX 3: a pick the agent reported once but no longer lists sends nothing, delivers nothing, and is named.
#[test]
fn acp_handoff_stale_listed_pick_delivers_nothing_and_says_so() {
    let (registry, home, id, log) = acp_handoff("acp-pick-stale", &[], None, (Some("gone"), None));
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("gone")
    });
    assert_text_kept(&registry, &id, &log);
    assert!(received(&log, "session/set_config_option").is_empty());
    end_handoff(registry, home);
}

/// R1 MUST-FIX 3: an Ok answer that leaves the agent on another model stops there too: no level, no text.
#[test]
fn acp_handoff_ok_without_change_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-ignored",
        &["set-ignores"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("smart")
    });
    assert_text_kept(&registry, &id, &log);
    assert_eq!(received(&log, "session/set_config_option").len(), 1);
    end_handoff(registry, home);
}

/// R1 MUST-FIX 4: while a running target's start pick is in flight, a hand-off compares with that pick, not with the
/// agent's default it reports meanwhile.
#[test]
fn acp_handoff_running_pick_compares_the_pick_in_flight() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-in-flight",
        &["set-hang"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the model set is in flight", |_| {
        !received(&log, "session/set_config_option").is_empty()
    });
    let from = {
        let core = registry.lock().unwrap();
        let conversation = core.entries[&id].meta.conversation.clone();
        core.entries
            .values()
            .find(|e| e.meta.id != id && e.meta.conversation == conversation)
            .unwrap()
            .meta
            .id
            .clone()
    };
    let target = |pick| {
        registry
            .lock()
            .unwrap()
            .handoff_target(&from, AgentKind::Acp, Some("fake"), pick)
            .map(|(_, t)| t.ok())
    };
    assert_eq!(
        target((Some("smart"), Some("low"))),
        Ok(Some(id.clone())),
        "the same pick"
    );
    let error = target((Some("fast"), None)).unwrap_err();
    assert!(
        error.contains("still switching"),
        "the default meanwhile: {error}"
    );
    end_handoff(registry, home);
}

/// R1 PRE-EXISTING 6: `Acp::prompt` itself refuses while the start's model is still being set.
#[test]
fn acp_prompt_refuses_while_the_start_pick_is_pending() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-prompt-gate",
        &["set-hang"],
        None,
        (Some("smart"), None),
    );
    passes(&registry, "the model set is in flight", |_| {
        !received(&log, "session/set_config_option").is_empty()
    });
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    let refused = acp.prompt(&entry.meta, &mut core.queue, "x");
    assert!(refused.is_err(), "{refused:?}");
    drop(guard);
    assert!(received(&log, "session/prompt").is_empty());
    end_handoff(registry, home);
}

/// The happy path: the owner's Ask, then the model, then the level, then the hand-off text, once.
#[test]
fn acp_handoff_pick_applies_then_delivers_once_in_the_owners_mode() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-happy",
        &["modes:auto,request-review"],
        Some(crate::api::PermissionChoice::Ask),
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the hand-off text went in", |_| {
        !received(&log, "session/prompt").is_empty()
    });
    for _ in 0..10 {
        registry.lock().unwrap().flush_delivery().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let methods: Vec<String> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v["method"].as_str().map(String::from))
        .filter(|m| m != "initialize" && m != "session/new")
        .collect();
    assert_eq!(
        methods,
        [
            "session/set_mode",
            "session/set_config_option",
            "session/set_config_option",
            "session/prompt"
        ],
        "mode, model, level, then the text once"
    );
    let core = registry.lock().unwrap();
    let meta = &core.entries[&id].meta;
    assert_eq!(meta.model.as_deref(), Some("smart"));
    assert_eq!(meta.effort.as_deref(), Some("low"));
    assert_eq!(meta.ran_mode.as_deref(), Some("manual"));
    assert_eq!(
        core.entries[&id].acp.as_ref().unwrap().current_mode(),
        Some("request-review")
    );
    drop(core);
    end_handoff(registry, home);
}

/// R1 MUST-FIX 1, the refused case: the owner's Ask is refused at the start, so the seat takes nothing and sets no
/// model; a mode change the agent takes later lets new messages in, while the stopped hand-off text stays stopped.
#[test]
fn acp_handoff_startup_mode_refused_blocks_until_a_mode_change_succeeds() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-mode-refused",
        &["modes:auto,request-review", "mode-set-fails-once"],
        Some(crate::api::PermissionChoice::Ask),
        (Some("smart"), None),
    );
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual is not in effect")
    });
    assert_text_kept(&registry, &id, &log);
    assert!(received(&log, "session/set_config_option").is_empty());
    registry
        .lock()
        .unwrap()
        .set_mode("user", &id, "manual")
        .unwrap();
    passes(&registry, "the owner's mode change", |core| {
        core.entries[&id].acp.as_ref().unwrap().ready()
    });
    assert_text_kept(&registry, &id, &log);
    end_handoff(registry, home);
}

fn acp_of<'a>(core: &'a mut Sessions, id: &str) -> &'a mut crate::acp::Acp {
    core.entries.get_mut(id).unwrap().acp.as_mut().unwrap()
}

/// Every set the agent has not answered (or not reported) for is 16 s old now.
fn sixteen_seconds_on(registry: &std::sync::Mutex<Sessions>, id: &str) {
    let mut core = registry.lock().unwrap();
    let acp = acp_of(&mut core, id);
    acp.backdate_mode_in_flight(std::time::Duration::from_secs(16));
    acp.backdate_setting(std::time::Duration::from_secs(16));
}

/// The session `id` was handed off from.
fn source_of(registry: &std::sync::Mutex<Sessions>, id: &str) -> String {
    let core = registry.lock().unwrap();
    let conversation = core.entries[id].meta.conversation.clone();
    (core.entries.values())
        .find(|e| e.meta.id != id && e.meta.conversation == conversation)
        .map(|e| e.meta.id.clone())
        .unwrap()
}

/// R2 MUST-FIX 1: a pick that fails at once (the agent no longer lists it) never loses its failure to a pass that
/// runs before the hand-off row exists: 20 starts at the same time, none delivers.
#[test]
fn acp_handoff_stale_pick_never_delivers_in_20_parallel_starts() {
    let runs: Vec<_> = (0..20)
        .map(|n| {
            std::thread::spawn(move || {
                let (registry, home, id, log) = acp_handoff(
                    &format!("acp-pick-stale-{n}"),
                    &[],
                    None,
                    (Some("gone"), None),
                );
                passes(&registry, "the pick notice", |core| {
                    chat_of(core, &id).contains("gone")
                });
                assert_text_kept(&registry, &id, &log);
                end_handoff(registry, home);
            })
        })
        .collect();
    let failed = runs.into_iter().filter_map(|r| r.join().err()).count();
    assert_eq!(failed, 0, "of 20 starts");
}

/// R2 MUST-FIX 2: an Ok answer that reports nothing is not the pick in effect: the core claims no model, sends no
/// level and delivers nothing; with no report in 15 s the pick did not apply.
#[test]
fn acp_handoff_empty_set_reply_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-empty-reply",
        &["set-empty"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the model set went in", |_| {
        !received(&log, "session/set_config_option").is_empty()
    });
    for _ in 0..15 {
        let mut core = registry.lock().unwrap();
        core.flush_delivery().unwrap();
        assert_ne!(core.entries[&id].meta.model.as_deref(), Some("smart"));
        drop(core);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(received(&log, "session/prompt").is_empty());
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("smart")
    });
    assert_text_kept(&registry, &id, &log);
    assert_eq!(received(&log, "session/set_config_option").len(), 1);
    end_handoff(registry, home);
}

/// The same empty answer with the report after it: the pick is in effect then, and the text goes in once.
#[test]
fn acp_handoff_empty_set_reply_waits_for_the_report() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-late-report",
        &["set-empty-late"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the hand-off text went in", |core| {
        let sent = !received(&log, "session/prompt").is_empty();
        let meta = &core.entries[&id].meta;
        assert!(
            !sent
                || (meta.model.as_deref(), meta.effort.as_deref()) == (Some("smart"), Some("low"))
        );
        sent
    });
    assert_eq!(received(&log, "session/prompt").len(), 1);
    end_handoff(registry, home);
}

/// R2 MUST-FIX 2, the second probe: the level's answer says the agent went back to its first model.
#[test]
fn acp_handoff_effort_reply_that_resets_the_model_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-effort-resets",
        &["effort-resets-model"],
        None,
        (Some("smart"), Some("low")),
    );
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("smart")
    });
    assert_text_kept(&registry, &id, &log);
    let core = registry.lock().unwrap();
    assert_eq!(core.entries[&id].meta.model.as_deref(), Some("fast"));
    drop(core);
    end_handoff(registry, home);
}

/// R2 MUST-FIX 3: the owner's Ask was set, then the model's answer (its mode option, or the mode update beside it)
/// says the agent is in Auto: nothing goes in, the chat says why, and the stored mode stays the owner's.
#[test]
fn acp_handoff_model_reply_that_resets_the_mode_delivers_nothing() {
    for (name, modes) in [
        ("acp-pick-mode-reset", "modes:auto,request-review"),
        ("acp-pick-mode-reset-cfg", "mode-config:auto,request-review"),
    ] {
        let (registry, home, id, log) = acp_handoff(
            name,
            &[modes, "model-resets-mode:auto"],
            Some(crate::api::PermissionChoice::Ask),
            (Some("smart"), None),
        );
        passes(&registry, "the mode notice", |core| {
            chat_of(core, &id).contains("permission mode manual")
        });
        assert_text_kept(&registry, &id, &log);
        let mut guard = registry.lock().unwrap();
        let core = &mut *guard;
        let entry = core.entries.get_mut(&id).unwrap();
        assert_eq!(entry.meta.ran_mode.as_deref(), Some("manual"));
        let acp = entry.acp.as_mut().unwrap();
        assert_eq!(acp.current_mode(), Some("auto"), "{modes}");
        assert!(acp.prompt(&entry.meta, &mut core.queue, "x").is_err());
        drop(guard);
        end_handoff(registry, home);
    }
}

/// R2 MUST-FIX 3, the other way: the mode's answer says the model changed. It is kept, so a pick of the model the
/// agent no longer runs on is set, not skipped.
#[test]
fn acp_handoff_mode_reply_that_changes_the_model_is_reconciled() {
    for (name, pick, ends) in [
        ("acp-pick-mode-model", (Some("fast"), None), "fast"),
        ("acp-pick-mode-model-none", (None, None), "smart"),
    ] {
        let (registry, home, id, log) = acp_handoff(
            name,
            &["modes:auto,request-review", "mode-resets-model"],
            Some(crate::api::PermissionChoice::Ask),
            pick,
        );
        passes(&registry, "the hand-off text went in", |_| {
            !received(&log, "session/prompt").is_empty()
        });
        let core = registry.lock().unwrap();
        assert_eq!(
            core.entries[&id].meta.model.as_deref(),
            Some(ends),
            "{name}"
        );
        drop(core);
        let sets = received(&log, "session/set_config_option").len();
        assert_eq!(sets, usize::from(pick.0.is_some()), "{name}");
        end_handoff(registry, home);
    }
}

/// ACP's answer to session/set_mode has no field for the mode, and Gemini CLI reports nothing after it: its Ok is the
/// mode in effect, at the start and for a live switch.
#[test]
fn acp_mode_set_with_a_bare_ok_is_in_effect() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-mode-silent",
        &["modes:auto,request-review,accept-edits", "mode-set-silent"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    passes(&registry, "the hand-off text went in", |core| {
        received(&log, "session/prompt").len() == 1
            && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    let mode = |core: &Sessions| {
        let acp = core.entries[&id].acp.as_ref().unwrap();
        acp.current_mode().map(String::from)
    };
    assert_eq!(
        mode(&registry.lock().unwrap()).as_deref(),
        Some("request-review")
    );
    (registry.lock().unwrap())
        .set_mode("user", &id, "accept-edits")
        .unwrap();
    passes(&registry, "the live switch", |core| {
        mode(core).as_deref() == Some("accept-edits")
    });
    end_handoff(registry, home);
}

/// An Ok answer to the startup mode from an agent that reported another mode meanwhile is not that mode in effect:
/// held, then blocked after 15 s.
#[test]
fn acp_handoff_mode_reply_after_another_report_delivers_nothing() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-mode-contrary",
        &["modes:auto,request-review", "mode-set-contrary"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    passes(&registry, "the startup mode went in", |_| {
        !received(&log, "session/set_mode").is_empty()
    });
    for _ in 0..15 {
        let mut core = registry.lock().unwrap();
        core.flush_delivery().unwrap();
        assert_eq!(acp_of(&mut core, &id).current_mode(), Some("auto"));
        drop(core);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    assert_text_kept(&registry, &id, &log);
    end_handoff(registry, home);
}

/// R2 MUST-FIX 4: a seat blocked on its permission mode refuses a model switch and says what comes first, so nothing
/// waits on anything; the mode change still goes through, and the switch after it.
#[test]
fn acp_model_switch_on_a_mode_blocked_seat_is_refused_until_the_mode_is_set() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-mode-first",
        &["modes:auto,request-review", "mode-set-fails-once"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual is not in effect")
    });
    let switch =
        |model: &str| (registry.lock().unwrap()).switch_model(&id, Some(model.into()), None);
    let refused = switch("smart").unwrap_err();
    assert!(refused.contains("permission mode first"), "{refused}");
    (registry.lock().unwrap())
        .set_mode("user", &id, "manual")
        .unwrap();
    passes(&registry, "the owner's mode change", |core| {
        core.entries[&id].acp.as_ref().unwrap().ready()
    });
    switch("smart").unwrap();
    passes(&registry, "the model switch", |core| {
        core.entries[&id].meta.model.as_deref() == Some("smart")
    });
    assert_text_kept(&registry, &id, &log);
    end_handoff(registry, home);
}

/// The mode counts after the start too: a running chat whose agent goes to a looser mode by itself takes no message
/// until the owner sets a mode; the waiting message goes in then.
#[test]
fn acp_agent_that_leaves_the_owners_mode_takes_no_prompt_until_it_is_set_again() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mode-drift",
        &["modes:auto,request-review"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    let send = |text: &str| {
        (registry.lock().unwrap())
            .send("user", &id, text.into(), vec![], true)
            .unwrap()
    };
    send("spoof-mode:auto");
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    send("after the drift");
    for _ in 0..15 {
        registry.lock().unwrap().flush_delivery().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(prompts(), 2, "the message waits");
    (registry.lock().unwrap())
        .set_mode("user", &id, "manual")
        .unwrap();
    passes(&registry, "the waiting message went in", |_| prompts() == 3);
    end_handoff(registry, home);
}

/// R2 MUST-FIX 5: while a live model switch runs, a hand-off that picks anything else is refused; the same pick is
/// taken, and its text is stopped when that switch does not apply.
#[test]
fn acp_handoff_during_a_live_switch_takes_only_the_same_pick() {
    let (registry, home, id, log) =
        acp_handoff("acp-pick-live-switch", &["set-hang"], None, (None, None));
    passes(&registry, "the first hand-off went in", |core| {
        !received(&log, "session/prompt").is_empty()
            && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    let from = source_of(&registry, &id);
    let again = |pick| {
        handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "hand-off text",
            pick,
        )
    };
    (registry.lock().unwrap())
        .switch_model(&id, Some("smart".into()), None)
        .unwrap();
    for pick in [(Some("fast"), Some("high")), (Some("smart"), Some("low"))] {
        let error = again(pick).err().unwrap_or_default();
        assert!(error.contains("still switching"), "{pick:?}: {error}");
    }
    let taken = again((Some("smart"), Some("high")));
    assert!(matches!(&taken, Ok(Reply::Switched { session, .. }) if session.id == id));
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("model smart")
    });
    for _ in 0..10 {
        registry.lock().unwrap().flush_delivery().unwrap();
    }
    assert_eq!(received(&log, "session/prompt").len(), 1, "only the first");
    let core = registry.lock().unwrap();
    let shown = core.snapshot_session(&core.entries[&id].meta.clone());
    assert_eq!(shown.stopped_sends.len(), 1);
    drop(core);
    end_handoff(registry, home);
}

/// A pick belongs to its hand-off: one that matched when it was sent, to a target whose agent changes its model
/// before the text goes in, is stopped.
#[test]
fn acp_handoff_pick_is_checked_when_its_text_goes_in() {
    let (registry, home, id, log) = acp_handoff("acp-pick-at-delivery", &[], None, (None, None));
    passes(&registry, "the first hand-off went in", |core| {
        !received(&log, "session/prompt").is_empty()
            && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    let from = source_of(&registry, &id);
    // The hand-off reads the agent first, so the agent keeps its model until the text waits.
    let gate = home.join("become-smart");
    let prompt = format!("become-smart:{}", gate.display());
    (registry.lock().unwrap())
        .send("user", &id, prompt, vec![], true)
        .unwrap();
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "hand-off text",
        (Some("fast"), Some("high")),
    );
    assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
    fs::write(&gate, "").unwrap();
    passes(&registry, "the pick notice", |core| {
        chat_of(core, &id).contains("model fast")
    });
    assert_eq!(
        received(&log, "session/prompt").len(),
        2,
        "not the hand-off"
    );
    end_handoff(registry, home);
}

/// A model switch that waits for the turn's end: no pick is taken, neither the model that runs nor the one to come.
#[test]
fn acp_handoff_pick_is_refused_while_a_switch_waits_for_the_turn() {
    let (registry, home, id, log) = acp_handoff("acp-pick-waiting", &[], None, (None, None));
    passes(&registry, "the first hand-off went in", |core| {
        !received(&log, "session/prompt").is_empty()
            && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    let from = source_of(&registry, &id);
    (registry.lock().unwrap())
        .send("user", &id, "hold".into(), vec![], true)
        .unwrap();
    let request = Request::Session(SessionReq::SwitchModel {
        id: id.clone(),
        model: Some("smart".into()),
        effort: None,
        fast: None,
        ultracode: None,
    });
    crate::sessions::switch_model(&registry, request).unwrap();
    let target = |pick| {
        (registry.lock().unwrap())
            .handoff_target(&from, AgentKind::Acp, Some("fake"), pick)
            .map(|(_, t)| t.ok())
    };
    for model in ["fast", "smart"] {
        let error = target((Some(model), None)).unwrap_err();
        assert!(error.contains("still switching"), "{model}: {error}");
    }
    assert_eq!(target((None, None)), Ok(Some(id)), "no pick");
    end_handoff(registry, home);
}

/// Delivery passes for a while: what does not go in now would have.
fn settle(registry: &std::sync::Mutex<Sessions>) {
    for _ in 0..20 {
        registry.lock().unwrap().flush_delivery().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
}

/// R3 item 1: the agent says auto in its config options, then answers the mode set with a bare Ok. The Ok proves the
/// mode asked for only when nothing newer was reported, so the seat is in auto and takes nothing.
#[test]
fn acp_mode_ok_after_a_config_report_of_another_mode_is_not_that_mode() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mode-config-contrary",
        &[
            "modes:auto,request-review",
            "mode-config:auto,request-review",
            "mode-set-config-contrary",
        ],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    assert_text_kept(&registry, &id, &log);
    end_handoff(registry, home);
}

/// R3 items 1 and 6, the other order: a bare Ok is the mode asked for, and a looser one the agent reports after it
/// is the mode it is in.
#[test]
fn acp_mode_ok_then_a_looser_report_holds_the_text() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mode-then-leaves",
        &["modes:auto,request-review", "mode-set-then-leaves"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    wait_for("the mode set went in", &mut || {
        registry.lock().unwrap().refresh().unwrap();
        !received(&log, "session/set_mode").is_empty()
    });
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    assert_text_kept(&registry, &id, &log);
    end_handoff(registry, home);
}

/// R3 item 2: a model set's answer that the core reads after its 15 s ends no set, but the mode in it is the agent's
/// now, whether it waited unread when the 15 s ended or came after them: the next text does not go in under it.
#[test]
fn acp_answer_after_its_15_s_still_tells_the_mode() {
    for (name, comes_after) in [("acp-late-unread", false), ("acp-late-after", true)] {
        let mut modes = vec!["mode-config:request-review,auto", "model-resets-mode:auto"];
        modes.extend(comes_after.then_some("set-waits"));
        let (registry, home, id, log) = acp_handoff(
            name,
            &modes,
            Some(crate::api::PermissionChoice::Ask),
            (None, None),
        );
        passes(&registry, "the first hand-off went in", |core| {
            received(&log, "session/prompt").len() == 1
                && core.entries[&id].acp.as_ref().unwrap().ready()
        });
        (registry.lock().unwrap())
            .switch_model(&id, Some("smart".into()), None)
            .unwrap();
        wait_for("the model set is at the agent", &mut || {
            !received(&log, "session/set_config_option").is_empty()
        });
        if comes_after {
            sixteen_seconds_on(&registry, &id);
            registry.lock().unwrap().refresh().unwrap();
            fs::write(home.join("agent.log.answer"), "").unwrap();
        } else {
            // Not a wait the result depends on: it lets the answer reach the channel, so the pass that ends the 15 s
            // finds it there. An answer slower than this takes the other path, with the same result.
            std::thread::sleep(std::time::Duration::from_millis(250));
            sixteen_seconds_on(&registry, &id);
        }
        passes(&registry, "the mode notice", |core| {
            chat_of(core, &id).contains("permission mode manual")
        });
        let from = source_of(&registry, &id);
        let reply = handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Acp,
            Some("fake"),
            "second hand-off",
            (None, None),
        );
        assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
        settle(&registry);
        assert_eq!(received(&log, "session/prompt").len(), 1, "{name}");
        let mut core = registry.lock().unwrap();
        assert_eq!(core.entries[&id].meta.model.as_deref(), Some("smart"));
        assert_eq!(acp_of(&mut core, &id).current_mode(), Some("auto"));
        drop(core);
        end_handoff(registry, home);
    }
}

/// R3 item 3: a seat that started with no owner mode takes the owner's live Ask as its mode from then on: when the
/// agent goes to auto by itself, the next text does not go in.
#[test]
fn acp_live_ask_on_a_seat_with_no_owner_mode_holds_after_a_drift() {
    let (registry, home, id, log) = acp_handoff(
        "acp-live-ask",
        &["modes:auto,request-review"],
        None,
        (None, None),
    );
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    passes(&registry, "the first hand-off went in", |core| {
        received(&log, "session/prompt").len() == 1 && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "manual")
        .unwrap();
    passes(&registry, "Ask is in effect", |core| {
        core.entries[&id].meta.ran_mode.as_deref() == Some("manual") && idle(core)
    });
    (registry.lock().unwrap())
        .send("user", &id, "spoof-mode:auto".into(), vec![], true)
        .unwrap();
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    let from = source_of(&registry, &id);
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Acp,
        Some("fake"),
        "second hand-off",
        (None, None),
    );
    assert!(matches!(reply, Ok(Reply::Switched { .. })), "{reply:?}");
    settle(&registry);
    assert_eq!(received(&log, "session/prompt").len(), 2, "not the second");
    end_handoff(registry, home);
}

/// R3 item 5: the owner puts the seat in Plan; the agent asks to leave it and the owner allows that, so the looser
/// mode it reports next is the owner's choice and the seat goes on. A still looser one nobody allowed holds the text.
#[test]
fn acp_plan_exit_the_owner_allows_does_not_block() {
    let (registry, home, id, log) = acp_handoff(
        "acp-plan-exit",
        &["modes:auto,request-review,plan,accept-edits"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let mode_is = |core: &Sessions, mode: &str| {
        let acp = core.entries[&id].acp.as_ref().unwrap();
        acp.current_mode() == Some(mode) && acp.ready()
    };
    let send = |text: &str| {
        (registry.lock().unwrap())
            .send("user", &id, text.into(), vec![], true)
            .unwrap()
    };
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && mode_is(core, "request-review")
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "plan")
        .unwrap();
    passes(&registry, "Plan is in effect", |core| mode_is(core, "plan"));
    send("leave-plan:accept-edits");
    let mut item = None;
    passes(&registry, "the agent asks to leave Plan", |core| {
        item = core.queue.items_of(&id).first().map(|i| i.id.clone());
        item.is_some()
    });
    (registry.lock().unwrap())
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: item.unwrap(),
            answer: queue::Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    passes(&registry, "the agent left Plan", |core| {
        mode_is(core, "accept-edits")
    });
    send("after the plan");
    passes(&registry, "the next message went in", |_| prompts() == 3);
    assert!(!chat_of(&registry.lock().unwrap(), &id).contains("takes no messages"));
    passes(&registry, "idle again", |core| {
        mode_is(core, "accept-edits")
    });
    send("spoof-mode:auto");
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode")
    });
    send("after the drift");
    settle(&registry);
    assert_eq!(prompts(), 4, "the message waits");
    end_handoff(registry, home);
}

/// R3 item 5, the other side: a looser mode the agent goes to from Plan with no ask the owner allowed holds the text.
#[test]
fn acp_plan_exit_nobody_allowed_holds_the_text() {
    let (registry, home, id, log) = acp_handoff(
        "acp-plan-drift",
        &["modes:auto,request-review,plan,accept-edits"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    let send = |text: &str| {
        (registry.lock().unwrap())
            .send("user", &id, text.into(), vec![], true)
            .unwrap()
    };
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "plan")
        .unwrap();
    passes(&registry, "Plan is in effect", |core| {
        acp_mode(core, &id) == Some("plan") && idle(core)
    });
    send("spoof-mode:accept-edits");
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode plan")
    });
    send("after the drift");
    settle(&registry);
    assert_eq!(prompts(), 2, "the message waits");
    end_handoff(registry, home);
}

fn acp_mode<'a>(core: &'a Sessions, id: &str) -> Option<&'a str> {
    core.entries[id].acp.as_ref().unwrap().current_mode()
}

/// R3 item 7: a seat blocked on its mode keeps an ordinary message too, and sends it once a mode change succeeds.
#[test]
fn acp_blocked_seat_keeps_an_ordinary_message_until_a_mode_is_set() {
    let (registry, home, id, log) = acp_handoff(
        "acp-blocked-ordinary",
        &["modes:auto,request-review", "mode-set-fails-once"],
        Some(crate::api::PermissionChoice::Ask),
        (Some("smart"), None),
    );
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    (registry.lock().unwrap())
        .send("user", &id, "ordinary".into(), vec![], true)
        .unwrap();
    assert_text_kept(&registry, &id, &log);
    (registry.lock().unwrap())
        .set_mode("user", &id, "manual")
        .unwrap();
    passes(&registry, "the ordinary message went in", |_| {
        !received(&log, "session/prompt").is_empty()
    });
    let prompts = received(&log, "session/prompt");
    end_handoff(registry, home);
    assert_eq!(prompts.len(), 1, "the stopped hand-off stays stopped");
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "ordinary");
}

/// R3 item 3, the other way: a looser mode the owner picks counts once the agent took it. One the agent refuses allows
/// nothing new, so a drift to it later still holds the text.
#[test]
fn acp_looser_pick_the_agent_refuses_allows_nothing_new() {
    let (registry, home, id, log) = acp_handoff(
        "acp-pick-refused",
        &["modes:request-review,accept-edits", "mode-set-fails"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && core.entries[&id].acp.as_ref().unwrap().ready()
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "accept-edits")
        .unwrap();
    passes(&registry, "the pick is refused", |core| {
        chat_of(core, &id).contains("Mode change failed")
    });
    let send = |text: &str| {
        (registry.lock().unwrap())
            .send("user", &id, text.into(), vec![], true)
            .unwrap()
    };
    send("spoof-mode:accept-edits");
    passes(&registry, "the mode notice", |core| {
        chat_of(core, &id).contains("permission mode manual")
    });
    send("after the drift");
    settle(&registry);
    assert_eq!(prompts(), 2, "the message waits");
    end_handoff(registry, home);
}

/// A `switch_mode` permission ask is always card-gated for the owner, even when project `permission_answers`
/// is enabled and the seat was switched to Plan.
#[test]
fn acp_switch_mode_ask_is_never_auto_allowed_when_permission_answers_enabled() {
    let (registry, home, id, log) = acp_handoff(
        "acp-switch-mode-card",
        &["modes:auto,request-review,plan,accept-edits"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    {
        let mut core = registry.lock().unwrap();
        let project = core.entries[&id].meta.project.clone();
        core.permission_answers(&project, true).unwrap();
        assert!(
            crate::sessions::refresh::acp_answers_permissions(
                &core.settings,
                &core.home,
                &core.entries[&id].meta,
                None,
            ),
            "project permission_answers must be active"
        );
    }
    let prompts = || received(&log, "session/prompt").len();
    let mode_is = |core: &Sessions, mode: &str| {
        let acp = core.entries[&id].acp.as_ref().unwrap();
        acp.current_mode() == Some(mode) && acp.ready()
    };
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && mode_is(core, "request-review")
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "plan")
        .unwrap();
    passes(&registry, "Plan is in effect", |core| mode_is(core, "plan"));
    (registry.lock().unwrap())
        .send("user", &id, "leave-plan:accept-edits".into(), vec![], true)
        .unwrap();
    passes(&registry, "the switch_mode prompt went in", |_| {
        prompts() == 2
    });
    settle(&registry);
    let core = registry.lock().unwrap();
    let items = core.queue.items_of(&id);
    assert!(
        !items.is_empty(),
        "switch_mode ask must enqueue an owner decision card, not auto-allow"
    );
    assert_eq!(
        acp_mode(&core, &id),
        Some("plan"),
        "agent must stay in Plan until owner approves the card"
    );
    drop(core);
    end_handoff(registry, home);
}

/// Approving a `switch_mode` ask out of Auto leaves no stale allowance that could later override an
/// explicit owner switch to Plan when the agent refuses `session/set_mode("plan")`.
#[test]
fn acp_explicit_mode_switch_clears_stale_switch_allowed() {
    let (registry, home, id, log) = acp_handoff(
        "acp-stale-switch-allowed",
        &["modes:request-review,accept-edits,plan", "mode-set-fails"],
        Some(crate::api::PermissionChoice::Auto),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && acp_mode(core, &id) == Some("request-review") && idle(core)
    });
    (registry.lock().unwrap())
        .send("user", &id, "leave-plan:accept-edits".into(), vec![], true)
        .unwrap();
    let mut item = None;
    passes(&registry, "the switch_mode ask queued", |core| {
        item = core.queue.items_of(&id).first().map(|i| i.id.clone());
        item.is_some()
    });
    (registry.lock().unwrap())
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: item.unwrap(),
            answer: queue::Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    passes(&registry, "the turn ended in Accept edits", |core| {
        prompts() == 2 && acp_mode(core, &id) == Some("accept-edits") && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "plan")
        .unwrap();
    passes(
        &registry,
        "the refused Plan switch blocks the seat",
        |core| chat_of(core, &id).contains("permission mode plan is not in effect"),
    );
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    assert!(!acp.ready(), "seat must block after refused Plan switch");
    assert!(
        acp.prompt(&entry.meta, &mut core.queue, "blocked").is_err(),
        "prompt must be refused while agent stays in Accept edits"
    );
    drop(guard);
    end_handoff(registry, home);
}

/// A late `session/set_mode` reply carrying `currentModeId` (with no `configOptions` and no `session/update`)
/// arriving after the 15 s timeout still updates the reported mode and blocks the seat when it is looser than allowed.
#[test]
fn acp_late_set_mode_reply_with_current_mode_id_blocks_seat() {
    let (registry, home, id, log) = acp_handoff(
        "acp-late-set-mode-reply",
        &["modes:request-review,accept-edits", "mode-set-late-reply"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && acp_mode(core, &id) == Some("request-review") && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "accept-edits")
        .unwrap();
    passes(&registry, "set_mode went in", |_| {
        !received(&log, "session/set_mode").is_empty()
    });
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the timeout expired", |core| {
        chat_of(core, &id).contains("timed out")
    });
    // Now release the late reply carrying only `{"currentModeId": "accept-edits"}` (no `session/update`).
    fs::write(home.join("agent.log.answer"), "").unwrap();
    settle(&registry);
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    assert!(
        chat_of(core, &id).contains("permission mode manual"),
        "seat must report blocked manual mode"
    );
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    assert_eq!(
        acp.reported_mode(),
        Some("accept-edits"),
        "reported mode must update from late set_mode reply"
    );
    assert!(
        acp.mode_unmet(),
        "mode_unmet must be true for auto > manual"
    );
    assert!(!acp.ready(), "seat must block when late reply reports auto");
    assert!(
        acp.prompt(&entry.meta, &mut core.queue, "blocked").is_err(),
        "subsequent prompt must be blocked"
    );
    drop(guard);
    end_handoff(registry, home);
}

/// Approving one `switch_mode` ask from Plan authorizes only the first report, even a repeat of Plan,
/// never a subsequent escalation (`auto`) arriving in the same `pump()` pass.
#[test]
fn acp_switch_mode_approval_consumes_on_first_report_and_blocks_same_pass_escalation() {
    for (name, sequence, allowed) in [
        (
            "acp-mf1-two-step",
            "leave-plan:accept-edits,auto",
            "accept-edits",
        ),
        (
            "acp-mf1-redundant-plan",
            "leave-plan:plan,accept-edits,auto",
            "plan",
        ),
    ] {
        let (registry, home, id, log) = acp_handoff(
            name,
            &["modes:auto,request-review,plan,accept-edits"],
            Some(crate::api::PermissionChoice::Ask),
            (None, None),
        );
        let prompts = || received(&log, "session/prompt").len();
        let mode_is = |core: &Sessions, mode: &str| {
            let acp = core.entries[&id].acp.as_ref().unwrap();
            acp.current_mode() == Some(mode) && acp.ready()
        };
        passes(&registry, "the hand-off text went in", |core| {
            prompts() == 1 && mode_is(core, "request-review")
        });
        (registry.lock().unwrap())
            .set_mode("user", &id, "plan")
            .unwrap();
        passes(&registry, "Plan is in effect", |core| mode_is(core, "plan"));
        (registry.lock().unwrap())
            .send("user", &id, sequence.into(), vec![], true)
            .unwrap();
        let mut item = None;
        passes(&registry, "the agent asks to leave Plan", |core| {
            item = core.queue.items_of(&id).first().map(|i| i.id.clone());
            item.is_some()
        });
        (registry.lock().unwrap())
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: item.unwrap(),
                answer: queue::Answer::AllowOnce,
                confirmed: true,
            }))
            .unwrap();
        // Wait until the agent has written all mode updates + TurnEnd in one burst, then let the reader
        // queue them before running one pump pass.
        wait_for("agent sent mode burst", &mut || {
            home.join("agent.log.burst").exists()
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        registry.lock().unwrap().flush_delivery().unwrap();
        let mut guard = registry.lock().unwrap();
        let core = &mut *guard;
        assert!(
            chat_of(core, &id).contains(&format!("permission mode {allowed} is not in effect")),
            "{name}: seat must lock allowed={allowed} and block auto, chat={}",
            chat_of(core, &id)
        );
        let entry = core.entries.get_mut(&id).unwrap();
        let acp = entry.acp.as_mut().unwrap();
        assert_eq!(acp.reported_mode(), Some("auto"), "{name}");
        assert!(
            acp.mode_unmet(),
            "{name}: auto must violate allowed={allowed}"
        );
        assert!(!acp.ready(), "{name}: seat must block subsequent prompts");
        assert!(
            acp.prompt(&entry.meta, &mut core.queue, "blocked").is_err(),
            "{name}: prompt must be refused in unapproved auto"
        );
        drop(guard);
        end_handoff(registry, home);
    }
}

/// A late reply carrying both `configOptions` and `currentModeId` landing at event #256 (`EVENTS_PER_PASS`)
/// must apply both atomically in one `pump()` pass so `delivery_pass` cannot release a queued prompt under
/// the stale permission mode.
#[test]
fn acp_late_reply_with_config_and_mode_at_batch_boundary_blocks_before_deliver() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mf2-late-boundary",
        &["modes:request-review,accept-edits", "mode-set-late-burst"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && acp_mode(core, &id) == Some("request-review") && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "accept-edits")
        .unwrap();
    passes(&registry, "set_mode went in", |_| {
        !received(&log, "session/set_mode").is_empty()
    });
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the timeout expired", |core| {
        chat_of(core, &id).contains("timed out")
    });
    // Drain any residual events before the 255-event + late-reply burst.
    registry.lock().unwrap().refresh().unwrap();
    fs::write(home.join("agent.log.answer"), "").unwrap();
    wait_for("agent sent 255 updates plus late reply", &mut || {
        home.join("agent.log.burst").exists()
    });
    std::thread::sleep(std::time::Duration::from_millis(120));
    {
        let mut core = registry.lock().unwrap();
        core.begin_send(
            "user",
            &id,
            "should-not-deliver-on-stale-mode".into(),
            vec![],
            true,
            "queued",
        )
        .unwrap();
        core.delivery_pass().unwrap();
    }
    // Give the writer thread a moment in case a prompt was mistakenly written.
    std::thread::sleep(std::time::Duration::from_millis(80));
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    assert_eq!(
        core.entries[&id].meta.model.as_deref(),
        Some("smart"),
        "configOptions from event #256 must have been applied in this pass"
    );
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    assert_eq!(
        acp.reported_mode(),
        Some("accept-edits"),
        "currentModeId from event #256 must be applied in the same pass as configOptions"
    );
    assert!(
        acp.mode_unmet(),
        "mode_unmet must already be enforced on the same pass"
    );
    assert!(
        !acp.ready(),
        "seat must already be blocked before deliver() runs"
    );
    assert_eq!(
        prompts(),
        1,
        "delivery_pass must not release the queued prompt under the stale Manual mode"
    );
    drop(guard);
    end_handoff(registry, home);
}

/// A queued terminal hand-off pinned to model/effort A refuses conflicting deferred or immediate model
/// switches while queued, and if carried onto a mismatched replacement seat is stopped rather than
/// delivered on model B.
#[test]
fn terminal_queued_handoff_preserves_pick_across_deferred_switch_and_carry_over() {
    let (registry, home, _, _) = pick_core("handoff-mf3-terminal-pick");
    let (from, codex) = {
        let mut core = registry.lock().unwrap();
        core.settings.features.insert(
            "agents.custom_models".into(),
            serde_json::json!({
                "codex": [{"id": "codex-model-a"}, {"id": "codex-model-b"}]
            }),
        );
        let from = cat_as(&mut core, &home, AgentKind::Claude);
        let codex = cat_as(&mut core, &home, AgentKind::Codex);
        in_full_access(&mut core, &[&from, &codex]);
        let conversation = store::new_id().unwrap();
        core.entries.get_mut(&from).unwrap().meta.conversation = Some(conversation.clone());
        let entry = core.entries.get_mut(&codex).unwrap();
        entry.meta.conversation = Some(conversation);
        entry.meta.model = Some("codex-model-a".into());
        entry.meta.effort = Some("high".into());
        // Mark Codex busy so both the hand-off row and a switch attempt see an active turn.
        core.queue
            .observe(
                &codex,
                "UserPromptSubmit",
                &serde_json::json!({}),
                "hook",
                queue::now_ms(),
            )
            .unwrap();
        (from, codex)
    };
    let reply = handoff_send(
        &registry,
        None,
        &from,
        AgentKind::Codex,
        None,
        "pinned terminal handoff",
        (Some("codex-model-a"), Some("high")),
    );
    let Ok(Reply::Switched { session, send }) = reply else {
        panic!("expected queued hand-off on busy Codex seat, got {reply:?}");
    };
    assert_eq!(session.id, codex);
    assert_eq!(send.status, "queued");

    // Part A: conflicting deferred switch (different model or different effort) while busy must be refused.
    for (model, effort, label) in [
        (Some("codex-model-b"), Some("high"), "different model"),
        (Some("codex-model-a"), Some("low"), "different effort"),
        (None, None, "default model/effort"),
    ] {
        let err = crate::sessions::switch_model(
            &registry,
            Request::Session(SessionReq::SwitchModel {
                id: codex.clone(),
                model: model.map(String::from),
                effort: effort.map(String::from),
                fast: None,
                ultracode: None,
            }),
        )
        .unwrap_err();
        assert!(
            err.contains("queued hand-off"),
            "{label}: expected refusal for conflicting queued hand-off, got: {err}"
        );
        assert!(
            registry.lock().unwrap().entries[&codex]
                .delivery
                .next_switch
                .is_none(),
            "{label}: refused switch must not queue next_switch"
        );
    }

    // Part B: immediate switch when at rest while pinned hand-off is still queued must also be refused.
    {
        let mut core = registry.lock().unwrap();
        core.queue
            .observe(
                &codex,
                "Stop",
                &serde_json::json!({}),
                "hook",
                queue::now_ms(),
            )
            .unwrap();
        let err = core
            .switch_model(&codex, Some("codex-model-b".into()), Some("high".into()))
            .unwrap_err();
        assert!(
            err.contains("queued hand-off"),
            "immediate switch must refuse conflicting queued hand-off, got: {err}"
        );
    }

    // Part C: defense-in-depth: carrying the queued hand-off onto a mismatched model-B replacement seat
    // must stop it rather than delivering it onto model B.
    let replacement = {
        let mut core = registry.lock().unwrap();
        let repl = cat_as(&mut core, &home, AgentKind::Codex);
        let entry = core.entries.get_mut(&repl).unwrap();
        entry.meta.model = Some("codex-model-b".into());
        entry.meta.effort = Some("high".into());
        entry
            .observer
            .screen
            .feed("› \r\n\r\n  codex-model-b high · /tmp\r\n".as_bytes());
        entry.observer.behind = false;
        entry.observer.unlisted = false;
        entry.observer.before_box = false;
        let carried = crate::sessions::next_switch::take(&mut core, &codex);
        crate::sessions::next_switch::carry_over(&mut core, &codex, &repl, carried);
        core.deliver().unwrap();
        let snap = core.snapshot_session(&core.entries[&repl].meta.clone());
        assert!(
            snap.stopped_sends.contains(&send.id),
            "mismatched carried hand-off must be marked stopped, stopped={:?}",
            snap.stopped_sends
        );
        assert!(
            core.entries[&repl].delivery.pending_enter.is_none()
                && core.entries[&repl].delivery.inflight.is_none(),
            "mismatched carried hand-off must never be pasted or submitted into model-B seat"
        );
        assert!(
            !core.entries[&repl]
                .meta
                .send_log
                .iter()
                .any(|s| s.id == send.id),
            "mismatched carried hand-off must not be recorded as delivered in send_log"
        );
        let row = core.entries[&repl]
            .meta
            .send_queue
            .iter()
            .find(|s| s.id == send.id)
            .expect("stopped hand-off remains queued for user cancellation");
        assert_eq!(row.status, "queued");
        repl
    };
    let _ = replacement;
    end_handoff(registry, home);
}

/// Approving `switch_mode` from Plan consumes the single approval on the same-rank transition to Manual
/// (`request-review`), so a subsequent escalation to `auto` in the same pass is blocked.
#[test]
fn acp_switch_mode_plan_to_manual_consumes_approval_and_blocks_auto() {
    for (name, sequence, allowed) in [
        (
            "acp-mf1-plan-manual-auto",
            "leave-plan:request-review,auto",
            "manual",
        ),
        (
            "acp-mf1-plan-echo-manual-auto",
            "leave-plan:plan,request-review,auto",
            "plan",
        ),
    ] {
        let (registry, home, id, log) = acp_handoff(
            name,
            &["modes:auto,request-review,plan,accept-edits"],
            Some(crate::api::PermissionChoice::Ask),
            (None, None),
        );
        let prompts = || received(&log, "session/prompt").len();
        let mode_is = |core: &Sessions, mode: &str| {
            let acp = core.entries[&id].acp.as_ref().unwrap();
            acp.current_mode() == Some(mode) && acp.ready()
        };
        passes(&registry, "the hand-off text went in", |core| {
            prompts() == 1 && mode_is(core, "request-review")
        });
        (registry.lock().unwrap())
            .set_mode("user", &id, "plan")
            .unwrap();
        passes(&registry, "Plan is in effect", |core| mode_is(core, "plan"));
        (registry.lock().unwrap())
            .send("user", &id, sequence.into(), vec![], true)
            .unwrap();
        let mut item = None;
        passes(&registry, "the agent asks to leave Plan", |core| {
            item = core.queue.items_of(&id).first().map(|i| i.id.clone());
            item.is_some()
        });
        (registry.lock().unwrap())
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: item.unwrap(),
                answer: queue::Answer::AllowOnce,
                confirmed: true,
            }))
            .unwrap();
        wait_for("agent sent mode burst", &mut || {
            home.join("agent.log.burst").exists()
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        registry.lock().unwrap().flush_delivery().unwrap();
        let mut guard = registry.lock().unwrap();
        let core = &mut *guard;
        assert!(
            chat_of(core, &id).contains(&format!("permission mode {allowed} is not in effect")),
            "{name}: seat must lock allowed={allowed} and block auto, chat={}",
            chat_of(core, &id)
        );
        let entry = core.entries.get_mut(&id).unwrap();
        let acp = entry.acp.as_mut().unwrap();
        assert_eq!(acp.reported_mode(), Some("auto"), "{name}");
        assert!(
            acp.mode_unmet(),
            "{name}: auto must violate allowed={allowed}"
        );
        assert!(!acp.ready(), "{name}: seat must block subsequent prompts");
        assert!(
            acp.prompt(&entry.meta, &mut core.queue, "blocked").is_err(),
            "{name}: prompt must be refused in unapproved auto"
        );
        drop(guard);
        end_handoff(registry, home);
    }
}

/// An unused `switch_mode` approval must be cleared on `TurnEnd` so a later spontaneous escalation to `auto`
/// after the turn ends is blocked.
#[test]
fn acp_switch_mode_approval_does_not_survive_turn_end() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mf1-turn-end-clears-approval",
        &["modes:auto,request-review,plan,accept-edits"],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let mode_is = |core: &Sessions, mode: &str| {
        let acp = core.entries[&id].acp.as_ref().unwrap();
        acp.current_mode() == Some(mode) && acp.ready()
    };
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && mode_is(core, "request-review")
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "plan")
        .unwrap();
    passes(&registry, "Plan is in effect", |core| mode_is(core, "plan"));
    (registry.lock().unwrap())
        .send("user", &id, "leave-plan-unused:auto".into(), vec![], true)
        .unwrap();
    let mut item = None;
    passes(&registry, "the agent asks to leave Plan", |core| {
        item = core.queue.items_of(&id).first().map(|i| i.id.clone());
        item.is_some()
    });
    (registry.lock().unwrap())
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item: item.unwrap(),
            answer: queue::Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    wait_for("turn ended without mode change", &mut || {
        home.join("agent.log.turn-ended").exists()
    });
    passes(
        &registry,
        "turn end processed while still in Plan",
        |core| prompts() == 2 && mode_is(core, "plan"),
    );
    // Now the agent spontaneously reports `auto` after TurnEnd with no new prompt or approval.
    fs::write(home.join("agent.log.send-mode"), "").unwrap();
    wait_for("agent sent post-turn auto", &mut || {
        home.join("agent.log.mode-sent-after-turn").exists()
    });
    passes(&registry, "post-turn auto reported", |core| {
        core.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("auto")
    });
    let mut guard = registry.lock().unwrap();
    let core = &mut *guard;
    assert!(
        chat_of(core, &id).contains("permission mode plan is not in effect"),
        "post-turn auto must be blocked against allowed=plan, chat={}",
        chat_of(core, &id)
    );
    let entry = core.entries.get_mut(&id).unwrap();
    let acp = entry.acp.as_mut().unwrap();
    assert_eq!(acp.reported_mode(), Some("auto"));
    assert!(
        acp.mode_unmet(),
        "auto must violate allowed=plan after TurnEnd"
    );
    assert!(!acp.ready(), "seat must block subsequent prompts");
    assert!(
        acp.prompt(&entry.meta, &mut core.queue, "blocked").is_err(),
        "prompt must be refused in unapproved auto after TurnEnd"
    );
    drop(guard);
    end_handoff(registry, home);
}

/// A late reply carrying both an acknowledged model in `configOptions` AND a contrary `currentModeId: "auto"`
/// must apply `currentModeId` BEFORE `config_reported()` so a pending effort step is NOT dispatched.
#[test]
fn acp_late_reply_applies_contrary_mode_before_dispatching_pending_effort() {
    let (registry, home, id, log) = acp_handoff(
        "acp-mf2-late-reply-effort-order",
        &[
            "modes:request-review,accept-edits",
            "mode-set-late-config-mode",
            "set-empty",
        ],
        Some(crate::api::PermissionChoice::Ask),
        (None, None),
    );
    let prompts = || received(&log, "session/prompt").len();
    let idle = |core: &Sessions| core.entries[&id].acp.as_ref().unwrap().ready();
    passes(&registry, "the hand-off text went in", |core| {
        prompts() == 1 && acp_mode(core, &id) == Some("request-review") && idle(core)
    });
    (registry.lock().unwrap())
        .set_mode("user", &id, "accept-edits")
        .unwrap();
    passes(&registry, "set_mode went in", |_| {
        !received(&log, "session/set_mode").is_empty()
    });
    sixteen_seconds_on(&registry, &id);
    passes(&registry, "the timeout expired", |core| {
        chat_of(core, &id).contains("timed out") && idle(core)
    });
    // Start a model + effort switch; `set-empty` answers `{}` to the model step so it stays acked-waiting
    // with the effort step (`think = low`) still pending in `want`.
    (registry.lock().unwrap())
        .switch_model(&id, Some("smart".into()), Some("low".into()))
        .unwrap();
    passes(&registry, "model set_config_option sent", |_| {
        received(&log, "session/set_config_option")
            .iter()
            .any(|m| m["params"]["configId"] == "model" && m["params"]["value"] == "smart")
    });
    // Let the `{}` reply to `model = smart` arrive and mark the setting as acked.
    settle(&registry);
    // Release the late set_mode reply carrying BOTH `configOptions` (model = smart) AND `currentModeId: "accept-edits"`.
    fs::write(home.join("agent.log.answer"), "").unwrap();
    passes(&registry, "late reply applied contrary mode", |core| {
        core.entries[&id].acp.as_ref().unwrap().reported_mode() == Some("accept-edits")
    });
    settle(&registry);
    let sets = received(&log, "session/set_config_option");
    assert!(
        !sets.iter().any(|m| m["params"]["configId"] == "think"),
        "pending effort step must NOT be dispatched when late reply reports contrary currentModeId=accept-edits; sets={sets:?}"
    );
    let core = registry.lock().unwrap();
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert_eq!(acp.reported_mode(), Some("accept-edits"));
    assert!(acp.mode_unmet(), "contrary auto mode must block seat");
    assert!(!acp.ready(), "seat must not be ready in unapproved auto");
    drop(core);
    end_handoff(registry, home);
}
