//! OD28-01i: a hand-off names the model and effort its target starts on. They go in at the start (argv for Claude and
//! Codex, the start's config for an ACP agent), only when the target offers them; no pick starts as before.
use super::*;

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
