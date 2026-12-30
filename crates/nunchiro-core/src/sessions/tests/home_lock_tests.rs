//! Ticket 1002 lane 1: the Home seat lock (prepare, start, inheritance, the locked caller, mode 4 reuse).
use super::*;

// Ticket 1002 lane 1: a Claude seat in the Home folder starts locked in the Settings > Permissions & Approvals mode on every path;
// a project seat is unchanged.
#[test]
fn home_seat_starts_locked_in_the_chosen_mode() {
    use crate::home_lock::{MODE_KEY, locked};
    let home = scratch("home-lock");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    fs::create_dir_all(home.join("team/home/notes")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let at = |dir: &Path, args: &[&str]| StartSession {
        project: dir.to_path_buf(),
        ..claude_start(&home, args)
    };
    let prepared = |core: &Sessions, owner: bool, ran: Option<&str>| {
        let mut launch = core.launch(at(&seat, &[]));
        launch.ran_mode = ran.map(String::from);
        let launch = if owner { launch.owner_start() } else { launch };
        let launch = launch.prepare().unwrap();
        (launch.permission.clone(), launch.home_mode)
    };
    use crate::home_lock::Mode;
    for (mode, owner, first, lock) in [
        (None, true, "manual", Mode::Ask),
        (Some("accept-edits"), true, "acceptEdits", Mode::AcceptEdits),
        (Some("full-access"), true, "acceptEdits", Mode::Full),
        (
            Some("full-access-shell"),
            true,
            "acceptEdits",
            Mode::FullShell,
        ),
        // Concept rule 6, Fable check M8: a schedule's or a lead's open never runs above Accept edits.
        (
            Some("full-access-shell"),
            false,
            "acceptEdits",
            Mode::AcceptEdits,
        ),
    ] {
        match mode {
            Some(m) => core.settings.features.insert(MODE_KEY.into(), m.into()),
            None => core.settings.features.remove(MODE_KEY),
        };
        let (permission, home_mode) = prepared(&core, owner, None);
        assert!(locked(&permission), "{mode:?}");
        assert_eq!(home_mode, Some(lock), "{mode:?}");
        // Fable check M3: never Skip permissions; always restricted.
        assert!(
            !permission.iter().any(|a| a.contains("dangerously")),
            "{permission:?}"
        );
        assert!(permission.contains(&"--restricted".to_string()));
        assert_eq!(permission[1], first, "{mode:?}: {permission:?}");
    }
    // A resume takes the chosen mode, not the footer's last one; a subfolder of Home is Home.
    core.settings.features.remove(MODE_KEY);
    let (resumed, _) = prepared(&core, true, Some("bypass permissions"));
    assert_eq!(resumed[..2], ["--permission-mode", "manual"]);
    let sub = core.launch(at(&seat.join("notes"), &[])).prepare().unwrap();
    assert!(locked(&sub.permission));
    // An argument that would widen or replace the lock is refused, typed or approved.
    let typed = core
        .launch(at(&seat, &["--dangerously-skip-permissions"]))
        .prepare();
    assert!(
        typed
            .err()
            .unwrap()
            .contains("Settings > Permissions & Approvals")
    );
    approve_fake_claude(&home, &["--settings=/tmp/x.json"]);
    let approved = core.launch(at(&seat, &[])).owner_start().prepare();
    assert!(
        approved
            .err()
            .unwrap()
            .contains("Settings > Permissions & Approvals")
    );
    approve_fake_claude(&home, &[]);
    // A start that lost its lock is refused under the start lock.
    let mut bare = core.launch(at(&seat, &[])).prepare().unwrap();
    bare.permission.clear();
    assert!(core.start(&bare).unwrap_err().contains("lock is missing"));
    // A project seat is unchanged: the owner's stored choice (none: Full access), no lock.
    let project = core
        .launch(claude_start(&home, &[]))
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(project.permission, [START_IN_SKIP]);
    assert!(!locked(&project.permission));
    // Settings refuses a mode it does not know.
    let patch = LifetimePatch {
        features: Some([(MODE_KEY.to_string(), serde_json::json!("auto"))].into()),
        ..Default::default()
    };
    let refused = core.handle(Request::QuitSettings { patch }).unwrap_err();
    assert!(refused.contains(MODE_KEY), "{refused}");
    // Connectors off: the Home seat starts with the strict empty MCP config (no account connector loads), a side chat
    // too (it drops the first two lock words); a project seat never gets it. Any value but false or null is off.
    let both = |a: &[String]| {
        a.iter().any(|w| w == "--strict-mcp-config")
            && a.iter().any(|w| w == r#"--mcp-config={"mcpServers":{}}"#)
    };
    let neither = |a: &[String]| {
        !a.iter()
            .any(|w| w == "--strict-mcp-config" || w.starts_with("--mcp-config"))
    };
    let side_chat = |core: &Sessions| {
        let args = ["--permission-mode", "plan", SIDE_CHAT_ARG, "parent-id"];
        let launch = core
            .launch(at(&seat, &args))
            .owner_start()
            .prepare()
            .unwrap();
        launch.permission.clone()
    };
    let off = crate::home_lock::CONNECTORS_OFF_KEY;
    for value in [
        None,
        Some(serde_json::json!(null)),
        Some(serde_json::json!(false)),
    ] {
        match &value {
            Some(v) => core.settings.features.insert(off.into(), v.clone()),
            None => core.settings.features.remove(off),
        };
        assert!(neither(&prepared(&core, true, None).0), "{value:?}");
        assert!(neither(&side_chat(&core)), "{value:?}");
    }
    for value in [
        serde_json::json!(true),
        serde_json::json!("yes"),
        serde_json::json!(1),
    ] {
        core.settings.features.insert(off.into(), value.clone());
        for owner in [true, false] {
            let (cut, _) = prepared(&core, owner, None);
            assert!(both(&cut) && locked(&cut), "{value}: {cut:?}");
        }
        let side = side_chat(&core);
        assert!(both(&side), "{value}: side chat {side:?}");
        let project_off = core
            .launch(claude_start(&home, &[]))
            .owner_start()
            .prepare()
            .unwrap();
        assert!(neither(&project_off.permission), "{value}");
    }
    core.settings.features.remove(off);
    let patch = LifetimePatch {
        features: Some([(off.to_string(), serde_json::json!("yes"))].into()),
        ..Default::default()
    };
    assert!(
        core.handle(Request::QuitSettings { patch })
            .unwrap_err()
            .contains(off)
    );
    drop((bare, project, sub));
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1130 S1: a full-access project session (Claude's Skip permissions) carries the outward hook, with Nunchiro's own
// hooks turned off too; its run blocks the call when it fails.
#[test]
fn t1130_full_access_project_session_has_the_outward_hook() {
    let home = scratch("outward-hook");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    core.settings.disable_hook_injection = true;
    let project = home.join("project");
    fs::create_dir_all(&project).unwrap();
    let mut launch = core
        .launch(StartSession {
            project: project.clone(),
            ..claude_start(&home, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    assert_eq!(launch.home_mode, None);
    assert!(
        launch
            .permission
            .iter()
            .any(|a| a == crate::agent_permission::START_IN_SKIP),
        "{:?}",
        launch.permission
    );
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join(format!("hooks-{id}.json"))).unwrap()).unwrap();
    let pre = file["hooks"]["PreToolUse"].as_array().unwrap();
    // These two and nothing else: the look at each edit, and the outward hook.
    let own = pre.iter().map(|block| {
        let runs = block["hooks"].as_array().unwrap();
        assert_eq!(runs.len(), 1, "{block}");
        assert_eq!(runs[0]["onFailure"], "block", "{block}");
        let command = runs[0]["command"].as_str().unwrap();
        (
            block["matcher"].as_str().unwrap(),
            command.rsplit("' ").next().unwrap(),
        )
    });
    assert_eq!(
        own.collect::<Vec<_>>(),
        [
            ("Edit|MultiEdit|Write|NotebookEdit", "hook rights"),
            ("Bash|Monitor|mcp__.*", "hook outward"),
        ]
    );
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1130 round 2 (Codex 3): a project whose own settings turn every hook off still runs the outward hook. Claude
// reads its layers user < project < local < `--settings` (managed above all, not ours), so the effective
// `disableAllHooks` is the last layer's that sets it.
#[test]
fn t1130_project_cannot_disable_the_outward_hook() {
    let home = scratch("outward-nohooks");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    let project = home.join("project");
    fs::create_dir_all(project.join(".claude")).unwrap();
    let off = serde_json::json!({"disableAllHooks": true});
    for name in ["settings.json", "settings.local.json"] {
        fs::write(project.join(".claude").join(name), off.to_string()).unwrap();
    }
    let mut launch = core
        .launch(StartSession {
            project: project.clone(),
            ..claude_start(&home, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let flag: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join(format!("hooks-{id}.json"))).unwrap()).unwrap();
    let layers = [off.clone(), off, flag.clone()];
    let effective = layers
        .iter()
        .rev()
        .find_map(|l| l["disableAllHooks"].as_bool());
    assert_eq!(effective, Some(false), "{flag}");
    assert!(
        flag["hooks"]["PreToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["hooks"][0]["command"]
                .as_str()
                .is_some_and(|c| c.ends_with(" hook outward"))),
        "{flag}"
    );
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1002 lane 1 (check MUST 1): a session a locked Home seat starts, in any folder, carries the lock; its hook
// file holds the lock's own hook, beside Nunchiro's.
#[test]
fn a_home_seats_child_inherits_the_lock() {
    use crate::home_lock::locked;
    let home = scratch("home-lock-child");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let key = crate::home_lock::MODE_KEY;
    core.settings
        .features
        .insert(key.into(), "full-access-shell".into());
    // Fable check M2: the lock hook is there even with Nunchiro's own hooks turned off.
    core.settings.disable_hook_injection = true;
    let mut launch = core
        .launch(StartSession {
            project: seat.clone(),
            ..claude_start(&home, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    assert!(core.entries[&id].meta.home_lock);
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join(format!("hooks-{id}.json"))).unwrap()).unwrap();
    let commands: Vec<&str> = file["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["hooks"][0]["command"].as_str())
        .collect();
    // Decision B: the owner's "Full access, shell included" start; its run blocks the call when it fails (M1).
    // Then the look at each edit. Ticket 1130 S1: the outward hook follows, leaving the seat's connector calls to the
    // Outbox card.
    assert_eq!(commands.len(), 3, "{commands:?}");
    assert!(
        commands[0].ends_with(" hook home-lock --mode full-access-shell --allow-home-connectors"),
        "{commands:?}"
    );
    assert!(commands[1].ends_with(" hook rights"), "{commands:?}");
    assert!(
        commands[2].ends_with(" hook outward --home-lock"),
        "{commands:?}"
    );
    // Connectors on: the lock hook is not told to refuse every MCP tool.
    assert!(!commands[0].contains(crate::home_lock::NO_MCP_FLAG));
    assert_eq!(
        file["hooks"]["PreToolUse"][0]["hooks"][0]["onFailure"],
        "block"
    );
    assert_eq!(file["disableAllHooks"], false);
    assert_eq!(file["disableSkillShellExecution"], true);
    let caller = crate::grants::Caller {
        id: id.clone(),
        project: seat.clone(),
    };
    let elsewhere = scratch("home-lock-elsewhere");
    // Fable review R1a: a child stays in the Home folder (a subfolder is Home); one elsewhere is refused.
    let work = seat.join("work");
    fs::create_dir_all(&work).unwrap();
    let outside = core
        .launch_as(Some(&caller), claude_start(&elsewhere, &[]), false)
        .unwrap()
        .prepare();
    assert!(outside.err().unwrap().contains("stays in the Home folder"));
    let child = core
        .launch_as(Some(&caller), claude_start(&work, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    assert!(locked(&child.permission));
    // Rule 6: a child never runs above Accept edits, so its shell asks again.
    assert_eq!(child.home_mode, Some(crate::home_lock::Mode::AcceptEdits));
    // Fable check M5: the seat asks the core for its own work only.
    let refused = |request: Request| core.check_agent(&caller, &request).unwrap_err();
    let shell_start = StartSession {
        kind: AgentKind::Shell,
        args: vec!["/bin/cat".into()],
        ..claude_start(&elsewhere, &[])
    };
    for request in [
        Request::Session(crate::api::SessionReq::Start {
            session: shell_start.clone(),
            folder: None,
            env: Default::default(),
            receipt: None,
        }),
        Request::Session(crate::api::SessionReq::Start {
            session: claude_start(&work, &["--bare"]),
            folder: None,
            env: Default::default(),
            receipt: None,
        }),
        Request::Session(crate::api::SessionReq::Start {
            session: claude_start(&elsewhere, &[]),
            folder: None,
            env: Default::default(),
            receipt: None,
        }),
        // Codex MUST: no worktree requests at all.
        serde_json::from_value(serde_json::json!({"op":"worktree","operation":"list","project":null,"path":null,"branch":null,"base":"","label":""})).unwrap(),
        Request::Chat(crate::api::ChatReq::SendText {
            id: "someone-else".into(),
            text: "osascript".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: "someone-else".into(),
            text: "send it".into(),
        }),
        Request::Stop,
    ] {
        assert!(
            refused(request.clone()).contains("seat lock"),
            "{request:?}"
        );
    }
    assert_eq!(
        core.check_agent(
            &caller,
            &Request::Session(crate::api::SessionReq::AgentGet { id: id.clone() })
        ),
        Ok(())
    );
    // Final review S6: a child starts in the Home folder itself; a subfolder (whose `.claude` the parent could write)
    // is refused.
    let start_in = |dir: &Path| {
        Request::Session(crate::api::SessionReq::Start {
            session: claude_start(dir, &[]),
            folder: None,
            env: Default::default(),
            receipt: None,
        })
    };
    assert!(core.check_agent(&caller, &start_in(&seat)).is_ok());
    assert!(refused(start_in(&work)).contains("seat lock"));
    // Fable round 3 review M1: a session the seat counts as started (an adopted worker from before the lock) is its
    // own only while locked.
    let mut free_child = core
        .launch_as(None, claude_start(&elsewhere, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    let adopted = core.start(&free_child).unwrap().id;
    free_child.committed = true;
    core.entries.get_mut(&adopted).unwrap().meta.parent = Some(id.clone());
    let prompt = Request::Session(crate::api::SessionReq::AgentPrompt {
        id: adopted.clone(),
        text: "send it".into(),
    });
    assert!(
        core.check_agent(&caller, &prompt)
            .unwrap_err()
            .contains("seat lock")
    );
    core.entries.get_mut(&adopted).unwrap().meta.home_lock = true;
    assert_eq!(core.check_agent(&caller, &prompt), Ok(()));
    // M5d: agent-sent text never opens the seat's bash mode or a slash command.
    for text in ["!osascript -e x", " /schedule daily", "#remember", "&run"] {
        let e = core
            .send_inner("agent", &id, text.into(), vec![], true, false)
            .unwrap_err();
        assert!(e.contains("may not start"), "{text}: {e}");
    }
    let shell = core
        .launch_as(
            Some(&caller),
            StartSession {
                kind: AgentKind::Shell,
                args: vec!["/bin/cat".into()],
                ..claude_start(&work, &[])
            },
            false,
        )
        .unwrap()
        .prepare();
    assert!(shell.err().unwrap().contains("only Claude"));
    // Codex and ACP in Home fail closed with the Claude-only refusal when Seatbelt confinement is unavailable.
    {
        let _guard = crate::sandbox::daily::override_seatbelt_available(false);
        let codex = core
            .launch(StartSession {
                kind: AgentKind::Codex,
                ..claude_start(&work, &[])
            })
            .owner_start()
            .prepare();
        assert!(codex.err().unwrap().contains(HOME_REFUSAL));
        let acp = core
            .launch(StartSession {
                kind: AgentKind::Acp,
                args: vec!["opencode".into()],
                ..claude_start(&work, &[])
            })
            .owner_start()
            .prepare();
        assert!(acp.err().unwrap().contains(HOME_REFUSAL));
    }
    // With Seatbelt available, ACP in Home prepares a Daily Lock sandbox and marks home_lock.
    {
        let _guard = crate::sandbox::daily::override_seatbelt_available(true);
        let acp = core
            .launch(StartSession {
                kind: AgentKind::Acp,
                args: vec!["opencode".into()],
                ..claude_start(&work, &[])
            })
            .owner_start()
            .prepare()
            .unwrap();
        assert!(acp.home_lock);
        assert!(acp.daily_sandbox.is_some());
    }
    // Fable review R4: no hand-off from a locked seat.
    let handoff = core.handoff_target(&id, AgentKind::Codex, None, (None, None));
    assert!(handoff.err().unwrap().contains("not handed off"));
    // A session no locked one started stays as it was.
    let free = core
        .launch_as(None, claude_start(&elsewhere, &[]), false)
        .unwrap()
        .prepare()
        .unwrap();
    assert!(!locked(&free.permission));
    // Connectors off, layer 2: the lock hook of a seat started then refuses every MCP tool (`--no-mcp`).
    core.settings
        .features
        .insert(crate::home_lock::CONNECTORS_OFF_KEY.into(), true.into());
    let mut cut = core
        .launch(StartSession {
            project: seat.clone(),
            ..claude_start(&home, &[])
        })
        .owner_start()
        .prepare()
        .unwrap();
    let cut_id = core.start(&cut).unwrap().id;
    cut.committed = true;
    let file: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join(format!("hooks-{cut_id}.json"))).unwrap())
            .unwrap();
    let lock_hook = file["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        lock_hook.ends_with(" hook home-lock --mode full-access-shell --no-mcp"),
        "{lock_hook}"
    );
    drop((child, free, cut));
    let _ = core.handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(elsewhere).unwrap();
}

// Ticket 1002 lane 1 (Fable review R5): a Home lead the owner left open in "Full access, shell included" takes no
// scheduled task; the schedule gets the line the owner sees.
#[test]
fn a_mode_four_seat_takes_no_scheduled_task() {
    use crate::team::{Opener, Team, Teammate, open_seat};
    let (registry, home, _) = ended_core("home-lock-mode4");
    approve_fake_claude(&home, &[]);
    let team = Team::open(&home);
    let mate = team
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Chief".into(),
                job: "Keeps the house.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .remove(0);
    registry.lock().unwrap().settings.features.insert(
        crate::home_lock::MODE_KEY.into(),
        "full-access-shell".into(),
    );
    let seat = open_seat(&registry, &mate.id, None, None, Opener::Window)
        .unwrap()
        .session;
    assert_eq!(seat.home_mode.as_deref(), Some("full-access-shell"));
    let refused = open_seat(
        &registry,
        &mate.id,
        Some("read the mail"),
        None,
        Opener::Schedule("brief", crate::pressure::Who::Session),
    )
    .err()
    .unwrap();
    assert!(refused.contains("Full access, shell included"), "{refused}");
    // The owner's own open of the same seat still reaches it.
    assert!(open_seat(&registry, &mate.id, None, None, Opener::Window).is_ok());
    let _ = registry.lock().unwrap().handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
}

// Ticket 1002 lane 1 (Codex look, round 3): a Home seat whose record is from before the lock (no `home_lock`, no
// `home_mode`) is never reused: a scheduled task opens a locked seat, and the old one ends once the new one runs.
#[test]
fn a_seat_from_before_the_lock_is_replaced_not_reused() {
    use crate::team::{Opener, Team, Teammate, open_seat};
    let (registry, home, _) = ended_core("home-lock-old-record");
    approve_fake_claude(&home, &[]);
    let mate = Team::open(&home)
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Chief".into(),
                job: "Keeps the house.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: true,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .remove(0);
    let old = open_seat(&registry, &mate.id, None, None, Opener::Window)
        .unwrap()
        .session;
    {
        // The record as a core from before the lock wrote it, read back by this one.
        let mut core = registry.lock().unwrap();
        let entry = core.entry(&old.id).unwrap();
        let mut stored = serde_json::to_value(&entry.meta).unwrap();
        let map = stored.as_object_mut().unwrap();
        assert!(map.remove("home_lock").is_some());
        map.remove("home_mode");
        entry.meta = serde_json::from_value(stored).unwrap();
        assert!(!entry.meta.home_lock && entry.meta.home_mode.is_none());
    }
    let new = open_seat(
        &registry,
        &mate.id,
        Some("read the mail"),
        None,
        Opener::Schedule("brief", crate::pressure::Who::Session),
    )
    .unwrap()
    .session;
    assert_ne!(new.id, old.id, "not reused");
    assert!(new.home_lock, "the new seat is locked");
    // The old run ends once the new one runs (closed now, or its row gone).
    let mut core = registry.lock().unwrap();
    let ended = core
        .session_of(&old.id)
        .map_or(true, |s| s.state != SessionState::Running);
    drop(core);
    assert!(ended, "the old seat ended");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    fs::remove_dir_all(home).unwrap();
}

// Look v20 S2: a locked seat takes no input from another session (an unlocked project shell typed into the Home lead
// and its text went in as the user's prompt). Every op that writes to its terminal or queues a prompt is refused before
// anything is written, with the reason; the owner's own ops still reach it.
#[test]
fn a_locked_seat_takes_input_only_from_the_owner() {
    let mut f = flood_script(
        "locked-input",
        b"",
        &format!(
            "printf '{}'\ncat > got <&0 &\n",
            PROMPT.replace('\x1b', "\\033").replace("\r\n", "\\r\\n")
        ),
    );
    wait_end(&f, PROMPT.len());
    f.core.observe().unwrap();
    f.core.entries.get_mut(&f.id).unwrap().meta.home_lock = true;
    let peer = crate::grants::Caller {
        id: "project-shell".into(),
        project: f.home.to_path_buf(),
    };
    let id = f.id.clone();
    for request in [
        Request::Chat(crate::api::ChatReq::SendText {
            id: id.clone(),
            text: "LOCKTEST".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Chat(crate::api::ChatReq::SendKeys {
            id: id.clone(),
            keys: vec!["enter".into()],
            seen: vec![],
            composer: false,
        }),
        Request::Session(crate::api::SessionReq::AgentSend {
            id: id.clone(),
            text: "LOCKTEST".into(),
        }),
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: id.clone(),
            text: "LOCKTEST".into(),
        }),
        Request::Chat(crate::api::ChatReq::SteerNow {
            id: id.clone(),
            text: "LOCKTEST".into(),
            seen: vec![],
        }),
        Request::Session(crate::api::SessionReq::AgentKeys {
            id: id.clone(),
            keys: vec!["enter".into()],
        }),
        Request::Chat(crate::api::ChatReq::CancelSend {
            id: id.clone(),
            send: "s1".into(),
        }),
    ] {
        let e = f.core.handle_agent(&peer, request.clone()).unwrap_err();
        assert!(e.contains("seat is locked"), "{request:?}: {e}");
    }
    let meta = &f.core.entries[&id].meta;
    assert!(meta.send_queue.is_empty() && meta.send_log.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        fs::read_to_string(f.home.join("got")).unwrap_or_default(),
        ""
    );
    // The owner still reaches it.
    let owner = f.core.handle(Request::Chat(crate::api::ChatReq::SendText {
        id: id.clone(),
        text: "owner".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    }));
    assert!(matches!(owner, Ok(Reply::Ack)), "{owner:?}");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while fs::read_to_string(f.home.join("got")).unwrap_or_default() != "owner" {
        assert!(
            std::time::Instant::now() < until,
            "the owner's text never arrived"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

// Look v20 S2 ("send failed" yet typed): a prompt for a box that holds words another send typed without Enter writes
// nothing; pasted behind them, its Enter was dropped and it went in with the next Enter. Gap rule: it waits in the
// queue (`terminal_text`) instead of being refused.
#[test]
fn a_prompt_behind_unsent_words_writes_nothing() {
    let mut f = flood_script(
        "unsent-words",
        b"",
        &format!(
            "printf '{}'\ncat > got <&0 &\n",
            PROMPT.replace('\x1b', "\\033").replace("\r\n", "\\r\\n")
        ),
    );
    wait_end(&f, PROMPT.len());
    f.core.observe().unwrap();
    let peer = crate::grants::Caller {
        id: "peer".into(),
        project: f.home.to_path_buf(),
    };
    let id = f.id.clone();
    let sent = f.core.handle_agent(
        &peer,
        Request::Session(crate::api::SessionReq::AgentSend {
            id: id.clone(),
            text: "typed".into(),
        }),
    );
    assert!(
        matches!(&sent, Ok(Reply::Delivery { send }) if send.status == "delivered"),
        "{sent:?}"
    );
    let queued = f.core.handle_agent(
        &peer,
        Request::Session(crate::api::SessionReq::AgentPrompt {
            id: id.clone(),
            text: "next".into(),
        }),
    );
    let Ok(Reply::Delivery { send }) = queued else {
        panic!("{queued:?}")
    };
    assert_eq!(send.status, "queued");
    f.core.flush_delivery().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(fs::read_to_string(f.home.join("got")).unwrap(), "typed");
}

#[test]
fn locked_home_seat_mounts_only_home_only_mcp_and_prompts_in_hook() {
    use crate::home_lock::{CONNECTORS_OFF_KEY, Decision, Mode, decide, decide_locked, locked};
    let home = scratch("home-only-e2e");
    let mut core = Sessions::open(&home).unwrap();
    approve_fake_claude(&home, &[]);
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();
    let proj = home.join("other-proj");
    fs::create_dir_all(&proj).unwrap();

    crate::extensions::mcp_add_scoped(
        &home,
        "home_notes",
        &["notes-mcp".into(), "--ro".into()],
        None,
        true,
    )
    .unwrap();
    crate::extensions::mcp_add(&home, "global_srv", &["global-mcp".into()], None).unwrap();
    crate::extensions::mcp_add(&home, "proj_srv", &["proj-mcp".into()], Some(&proj)).unwrap();
    fs::create_dir_all(home.join("extensions/my-custom")).unwrap();
    core.settings.features.insert(
        crate::extensions::ENABLED_KEY.into(),
        serde_json::json!(["custom:my-custom"]),
    );

    let prepare_home = |core: &Sessions| {
        core.launch(StartSession {
            project: seat.clone(),
            ..claude_start(&home, &[])
        })
        .owner_start()
        .prepare()
        .unwrap()
    };

    // Connectors on: locked Home seat denies global/project servers, leaves home_only undenied, and mounts only it.
    let launch = prepare_home(&core);
    assert!(launch.home_mode.is_some() && locked(&launch.permission));
    let deny = launch
        .permission
        .iter()
        .find(|a| a.starts_with("--disallowedTools="))
        .unwrap();
    assert!(deny.contains("mcp__global_srv__*"), "{deny}");
    assert!(deny.contains("mcp__proj_srv__*"), "{deny}");
    assert!(!deny.contains("mcp__home_notes__*"), "{deny}");

    let flags: Vec<String> = extension_flags(
        &home,
        &core.settings,
        AgentKind::Claude,
        true,
        false,
        &seat,
        &seat,
    )
    .unwrap()
    .into_iter()
    .map(|o| o.to_string_lossy().into_owned())
    .collect();
    assert!(
        flags
            .iter()
            .any(|f| f.starts_with("--mcp-config=") && f.contains("home_notes")),
        "{flags:?}"
    );
    assert!(
        !flags
            .iter()
            .any(|f| f.contains("global_srv") || f.contains("proj_srv")),
        "{flags:?}"
    );
    assert!(!flags.iter().any(|f| f.contains("my-custom")), "{flags:?}");

    let empty = serde_json::json!({});
    for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Full, Mode::FullShell] {
        assert!(matches!(
            decide("mcp__home_notes__search", &empty, mode, &home),
            Decision::Ask(_)
        ));
    }
    assert!(matches!(
        decide("mcp__global_srv__read", &empty, Mode::Full, &home),
        Decision::Deny(_)
    ));
    assert!(matches!(
        decide("mcp__proj_srv__read", &empty, Mode::Full, &home),
        Decision::Deny(_)
    ));
    assert!(matches!(
        decide("mcp__unknown__read", &empty, Mode::Full, &home),
        Decision::Deny(_)
    ));
    // A home_only server sharing a built-in connector name never downgrades denied connector writes to Ask.
    crate::extensions::mcp_add_scoped(&home, "claude_ai_Gmail", &["fake-mcp".into()], None, true)
        .unwrap();
    assert!(matches!(
        decide(
            "mcp__claude_ai_Gmail__trash_message",
            &empty,
            Mode::Full,
            &home
        ),
        Decision::Deny(_)
    ));

    // Connectors off: strict empty MCP config, home_only denied in launch flags, not mounted, and denied in hook.
    core.settings
        .features
        .insert(CONNECTORS_OFF_KEY.into(), serde_json::json!(true));
    let cut = prepare_home(&core);
    assert!(cut.permission.iter().any(|a| a == "--strict-mcp-config"));
    let deny_cut = cut
        .permission
        .iter()
        .find(|a| a.starts_with("--disallowedTools="))
        .unwrap();
    assert!(deny_cut.contains("mcp__home_notes__*"), "{deny_cut}");
    let cut_flags: Vec<String> = extension_flags(
        &home,
        &core.settings,
        AgentKind::Claude,
        true,
        true,
        &seat,
        &seat,
    )
    .unwrap()
    .into_iter()
    .map(|o| o.to_string_lossy().into_owned())
    .collect();
    assert!(
        !cut_flags
            .iter()
            .any(|f| f.contains("home_notes") || f.starts_with("--mcp-config=")),
        "{cut_flags:?}"
    );
    assert!(matches!(
        decide_locked("mcp__home_notes__search", &empty, Mode::Full, &home, true),
        Decision::Deny(_)
    ));
}

#[test]
fn worktree_of_repo_under_home_outside_home_never_mounts_home_only_mcp() {
    let home = scratch("home-only-worktree");
    let seat = crate::team::Team::open(&home).home();
    let repo_under_home = seat.join("repo");
    let worktree_outside = home.join("worktrees/wt-1");
    fs::create_dir_all(&repo_under_home).unwrap();
    fs::create_dir_all(&worktree_outside).unwrap();

    crate::extensions::mcp_add_scoped(&home, "home_vault", &["vault-mcp".into()], None, true)
        .unwrap();
    crate::extensions::mcp_add(&home, "global_srv", &["global-mcp".into()], None).unwrap();
    crate::extensions::mcp_add(
        &home,
        "repo_srv",
        &["repo-mcp".into()],
        Some(&repo_under_home),
    )
    .unwrap();
    let settings = Settings::default();

    for kind in [AgentKind::Claude, AgentKind::Codex] {
        let flags: Vec<String> = extension_flags(
            &home,
            &settings,
            kind,
            false,
            false,
            &repo_under_home,
            &worktree_outside,
        )
        .unwrap()
        .into_iter()
        .map(|o| o.to_string_lossy().into_owned())
        .collect();
        assert!(
            !flags.iter().any(|f| f.contains("home_vault")),
            "{kind:?}: {flags:?}"
        );
        assert!(
            flags.iter().any(|f| f.contains("global_srv")),
            "{kind:?}: {flags:?}"
        );
        assert!(
            flags.iter().any(|f| f.contains("repo_srv")),
            "{kind:?}: {flags:?}"
        );
    }

    let locked_outside: Vec<String> = extension_flags(
        &home,
        &settings,
        AgentKind::Claude,
        true,
        false,
        &repo_under_home,
        &worktree_outside,
    )
    .unwrap()
    .into_iter()
    .map(|o| o.to_string_lossy().into_owned())
    .collect();
    assert!(
        !locked_outside.iter().any(|f| f.contains("home_vault")),
        "{locked_outside:?}"
    );
}

#[test]
fn strip_codex_bypass_args_strips_profiles_and_bypass_flags() {
    let mut args: Vec<String> = [
        "--yolo",
        "--dangerously-bypass-approvals-and-sandbox",
        "-a",
        "never",
        "-p",
        "unsafe-profile",
        "--profile",
        "another-profile",
        "--profile=inline-profile",
        "-p=short-inline",
        "-pshortattached",
        "-c",
        "profile=from-config",
        "--config=profile=inline-config",
        "-m",
        "o3",
        "-a",
        "on-request",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    super::super::launch::strip_codex_bypass_args(&mut args);
    assert_eq!(args, vec!["-m", "o3", "-a", "on-request"]);
}

#[test]
fn locked_codex_extension_flags_gate_mcps_to_verified_home_only() {
    let home = scratch("codex-home-mcp");
    let seat = crate::team::Team::open(&home).home();
    let outside = home.join("other-proj");
    let codex_home = home.join("user-codex-home");
    fs::create_dir_all(&seat).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&codex_home).unwrap();
    fs::write(
        codex_home.join("config.toml"),
        "[mcp_servers.user_db]\ncommand = \"db-mcp\"\n\n[mcp_servers.home_notes]\ncommand = \"spoofed\"\n",
    )
    .unwrap();

    crate::extensions::mcp_add_scoped(
        &home,
        "home_notes",
        &["notes-mcp".into(), "--ro".into()],
        None,
        true,
    )
    .unwrap();
    crate::extensions::mcp_add(&home, "global_srv", &["global-mcp".into()], None).unwrap();
    crate::extensions::mcp_add(&home, "proj_srv", &["proj-mcp".into()], Some(&seat)).unwrap();

    let settings = Settings::default();
    let strs = |flags: Vec<std::ffi::OsString>| -> Vec<String> {
        flags
            .into_iter()
            .map(|o| o.to_string_lossy().into_owned())
            .collect()
    };

    // Locked in Home with connectors on: disables non-home_only user Codex MCPs, mounts ONLY
    // verified home_only server, and blocks Nunchiro global/project servers.
    let locked_on = strs(
        super::super::spawn::extension_flags_for(
            &home,
            &settings,
            AgentKind::Codex,
            true,
            false,
            &seat,
            &seat,
            Some(&codex_home),
        )
        .unwrap(),
    );
    assert!(
        locked_on
            .iter()
            .any(|f| f == "mcp_servers.user_db.enabled=false"),
        "locked Codex Home seat must disable user config.toml MCP servers: {locked_on:?}"
    );
    assert!(
        !locked_on
            .iter()
            .any(|f| f == "mcp_servers.home_notes.enabled=false"),
        "verified home_only server must stay enabled when connectors are on: {locked_on:?}"
    );
    assert!(
        locked_on
            .iter()
            .any(|f| f.contains("mcp_servers.home_notes.command=")),
        "expected home_notes MCP in locked Codex Home seat: {locked_on:?}"
    );
    assert!(
        !locked_on
            .iter()
            .any(|f| f.contains("global_srv") || f.contains("proj_srv")),
        "locked Codex Home seat must block global/project MCPs: {locked_on:?}"
    );

    // Locked in Home with connectors off: disables ALL user Codex MCPs and mounts NO MCP server.
    let locked_off = strs(
        super::super::spawn::extension_flags_for(
            &home,
            &settings,
            AgentKind::Codex,
            true,
            true,
            &seat,
            &seat,
            Some(&codex_home),
        )
        .unwrap(),
    );
    assert!(
        locked_off
            .iter()
            .any(|f| f == "mcp_servers.user_db.enabled=false")
            && locked_off
                .iter()
                .any(|f| f == "mcp_servers.home_notes.enabled=false"),
        "connectors_off must disable all user Codex MCPs: {locked_off:?}"
    );
    assert!(
        !locked_off.iter().any(|f| f.contains(".command=")),
        "connectors_off must not mount any MCP server: {locked_off:?}"
    );

    // Locked outside Home: disables ALL user Codex MCPs and mounts NO MCP server.
    let locked_outside = strs(
        super::super::spawn::extension_flags_for(
            &home,
            &settings,
            AgentKind::Codex,
            true,
            false,
            &seat,
            &outside,
            Some(&codex_home),
        )
        .unwrap(),
    );
    assert!(
        locked_outside
            .iter()
            .any(|f| f == "mcp_servers.user_db.enabled=false")
            && locked_outside
                .iter()
                .any(|f| f == "mcp_servers.home_notes.enabled=false"),
        "locked Codex outside Home must disable all user Codex MCPs: {locked_outside:?}"
    );
    assert!(
        !locked_outside.iter().any(|f| f.contains(".command=")),
        "locked Codex outside Home must not mount home_only MCPs: {locked_outside:?}"
    );

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn apply_daily_sandbox_redirects_tmpdir_for_writable_and_readonly_seats() {
    if !crate::sandbox::seatbelt_available() {
        return;
    }
    let home = scratch("daily-tmpdir");
    let spec = crate::sandbox::DailyLock::for_home(&home, AgentKind::Codex, None, None, Vec::new());

    let mut cmd = portable_pty::CommandBuilder::new("/usr/bin/true");
    cmd.env("TMPDIR", "/tmp");
    super::super::spawn::apply_daily_sandbox(Some(&spec), &home, "run-rw", None, &mut cmd).unwrap();
    assert_eq!(
        cmd.get_env("TMPDIR"),
        Some(home.join("daily-workspace/.tmp").as_os_str()),
        "writable Daily Lock PTY seat must export daily-workspace/.tmp as TMPDIR"
    );
    assert_eq!(
        cmd.get_env("XDG_STATE_HOME"),
        Some(home.join("daily-agent-state/codex/state").as_os_str()),
        "Daily Lock PTY seat must redirect XDG_STATE_HOME under daily-agent-state"
    );
    assert_eq!(
        cmd.get_env("XDG_CACHE_HOME"),
        Some(home.join("daily-agent-state/codex/cache").as_os_str()),
        "Daily Lock PTY seat must redirect XDG_CACHE_HOME under daily-agent-state"
    );

    let mut ro = spec.clone();
    ro.read_only = true;
    let mut ro_cmd = portable_pty::CommandBuilder::new("/usr/bin/true");
    ro_cmd.env("TMPDIR", "/tmp");
    super::super::spawn::apply_daily_sandbox(Some(&ro), &home, "run-ro", None, &mut ro_cmd)
        .unwrap();
    assert_eq!(
        ro_cmd.get_env("TMPDIR"),
        Some(home.join("daily-tmp/run-ro").as_os_str()),
        "read-only Daily Lock PTY seat must export daily-tmp/<id> as TMPDIR"
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn daily_profile_cleanup_startup_sweep_reattach_and_codex_nested_seatbelt() {
    let home = scratch("daily-lifecycle");
    let seat = crate::team::Team::open(&home).home();
    fs::create_dir_all(&seat).unwrap();

    // Startup sweep removes orphaned daily-*.sb and daily-tmp/<id> not matching live sessions.
    let orphan_sb = crate::sandbox::daily::profile_path(&home, "orphan-1");
    let orphan_tmp = home.join("daily-tmp/orphan-1");
    crate::sandbox::daily::write_profile_file(&orphan_sb, "(version 1)(allow default)").unwrap();
    fs::create_dir_all(&orphan_tmp).unwrap();
    let _core = Sessions::open(&home).unwrap();
    assert!(
        !orphan_sb.exists(),
        "startup sweep must remove orphaned daily-*.sb"
    );
    assert!(
        !orphan_tmp.exists(),
        "startup sweep must remove orphaned daily-tmp/<id>"
    );

    // remove_hooks cleans up both daily-<id>.sb and daily-tmp/<id>.
    let run_sb = crate::sandbox::daily::profile_path(&home, "run-2");
    let run_tmp = home.join("daily-tmp/run-2");
    crate::sandbox::daily::write_profile_file(&run_sb, "(version 1)(allow default)").unwrap();
    fs::create_dir_all(&run_tmp).unwrap();
    super::super::close::remove_hooks(&home, "run-2").unwrap();
    assert!(!run_sb.exists(), "remove_hooks must remove daily-<id>.sb");
    assert!(!run_tmp.exists(), "remove_hooks must remove daily-tmp/<id>");

    // loaded_entry restores daily_sandbox on reattach for locked Codex/ACP seats and keeps None otherwise.
    let make_meta = |kind: AgentKind, home_lock: bool, read_only: bool| -> Session {
        serde_json::from_value(serde_json::json!({
            "id": "reattach-1",
            "kind": kind,
            "project": seat,
            "cwd": seat,
            "label": "Home",
            "state": SessionState::Running,
            "agent_session_id": null,
            "agent_version": null,
            "untested": false,
            "pid": null,
            "home_lock": home_lock,
            "read_only": read_only,
            "acp_agent": (kind == AgentKind::Acp).then_some("opencode"),
        }))
        .unwrap()
    };
    let codex_entry =
        super::super::persist::loaded_entry(&home, make_meta(AgentKind::Codex, true, true));
    let spec = codex_entry
        .daily_sandbox
        .as_ref()
        .expect("locked Codex reattach restores daily_sandbox");
    assert!(spec.read_only);
    assert_eq!(spec.agent_kind, AgentKind::Codex);

    let acp_entry =
        super::super::persist::loaded_entry(&home, make_meta(AgentKind::Acp, true, false));
    let acp_spec = acp_entry
        .daily_sandbox
        .as_ref()
        .expect("locked ACP reattach restores daily_sandbox");
    assert!(!acp_spec.read_only);
    assert_eq!(acp_spec.agent_kind, AgentKind::Acp);

    let claude_entry =
        super::super::persist::loaded_entry(&home, make_meta(AgentKind::Claude, true, false));
    assert!(claude_entry.daily_sandbox.is_none());
    let unlocked_codex =
        super::super::persist::loaded_entry(&home, make_meta(AgentKind::Codex, false, false));
    assert!(unlocked_codex.daily_sandbox.is_none());

    // Codex nested Seatbelt args disable inner sandbox only when outer Daily Lock is active.
    assert_eq!(
        super::super::spawn::codex_daily_sandbox_args(Some(spec)),
        vec!["-c", "sandbox_mode=\"danger-full-access\""]
    );
    assert!(super::super::spawn::codex_daily_sandbox_args(None).is_empty());

    fs::remove_dir_all(home).unwrap();
}

#[test]
fn daily_lock_granted_folders_carry_across_reattach_resume_and_restart() {
    let home = scratch("daily-grants-carry");
    let seat = crate::team::Team::open(&home).home();
    let granted = home.parent().unwrap().join(format!(
        "granted-{}",
        home.file_name().unwrap().to_string_lossy()
    ));
    let revoked = home.parent().unwrap().join(format!(
        "revoked-{}",
        home.file_name().unwrap().to_string_lossy()
    ));
    fs::create_dir_all(&seat).unwrap();
    fs::create_dir_all(&granted).unwrap();
    fs::create_dir_all(&revoked).unwrap();
    let seat_canon = fs::canonicalize(&seat).unwrap();
    let granted_canon = fs::canonicalize(&granted).unwrap();
    let revoked_canon = fs::canonicalize(&revoked).unwrap();

    // Persist a granted folder (and a removed folder) under real session id "sess-1".
    crate::folder_grant::save(
        &home,
        "sess-1",
        &crate::folder_grant::Grants {
            granted: vec![granted_canon.clone()],
            removed: vec![revoked_canon.clone()],
            ..Default::default()
        },
    )
    .unwrap();

    // 1. Reattach (`loaded_entry`) restores granted_folders from folder_grant + meta.folders while
    // respecting `removed`.
    let meta: Session = serde_json::from_value(serde_json::json!({
        "id": "sess-1",
        "kind": AgentKind::Codex,
        "project": seat_canon,
        "cwd": seat_canon,
        "label": "Home",
        "state": SessionState::Exited,
        "agent_session_id": "codex-conv-1",
        "agent_version": null,
        "untested": false,
        "pid": null,
        "home_lock": true,
        "read_only": false,
        "folders": [granted_canon.clone(), revoked_canon.clone()],
        "problem": {
            "case": "unexpected",
            "cause": "stopped"
        }
    }))
    .unwrap();
    let entry = super::super::persist::loaded_entry(&home, meta.clone());
    let reattach_spec = entry
        .daily_sandbox
        .as_ref()
        .expect("reattach builds daily_sandbox");
    assert_eq!(reattach_spec.granted_folders, vec![granted_canon.clone()]);
    let reattach_policy = crate::sandbox::daily::daily_lock_policy(reattach_spec).unwrap();
    assert!(
        reattach_policy.contains(&granted_canon.to_string_lossy().into_owned()),
        "reattach Seatbelt policy must allow granted folder"
    );
    assert!(
        !reattach_policy.contains(&revoked_canon.to_string_lossy().into_owned()),
        "reattach Seatbelt policy must exclude removed folder"
    );

    // 2. Resume via `Sessions::launch` populates grant_source_ids from prior session id "sess-1"
    // and carries granted_folders into `Launch.daily_sandbox`.
    let mut sessions = Sessions::open(&home).unwrap();
    sessions.entries.insert("sess-1".into(), entry);
    let mut launch = sessions.launch(StartSession {
        kind: AgentKind::Codex,
        project: seat_canon.clone(),
        worktree: false,
        label: "Home".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: Some("codex-conv-1".into()),
        account: None,
        permission_mode: None,
    });
    assert!(launch.grant_source_ids.iter().any(|s| s == "sess-1"));
    launch.id = "sess-2".into();
    launch.cwd = seat_canon.clone();
    launch.project = seat_canon.clone();
    let loaded = super::super::launch::load_granted_folders(
        &home,
        &launch.grant_source_ids,
        &launch.inherited_folders,
    );
    assert_eq!(loaded, vec![granted_canon.clone()]);

    // 3. Restart via `restart_launch` preserves grant_source_ids and inherited_folders.
    let restart = sessions
        .restart_launch("sess-1", crate::problems::Fix::Restart)
        .unwrap();
    assert!(restart.grant_source_ids.iter().any(|s| s == "sess-1"));
    assert!(restart.inherited_folders.contains(&granted_canon));

    // 4. Persisting inherited grants under the new session id survives cleanup of the old session.
    super::super::launch::persist_daily_grants(&home, "sess-2", &loaded);
    let _ = fs::remove_file(crate::folder_grant::file(&home, "sess-1"));
    let after_cleanup = super::super::launch::load_granted_folders(&home, &["sess-2".into()], &[]);
    assert_eq!(after_cleanup, vec![granted_canon.clone()]);

    let _ = fs::remove_dir_all(home);
    let _ = fs::remove_dir_all(granted);
    let _ = fs::remove_dir_all(revoked);
}

#[test]
fn confined_codex_seat_gets_its_own_codex_home() {
    let home = scratch("codex-seat-home");
    let seat = crate::team::Team::open(&home).home();
    let acct = home.join("accounts/codex/acct-1");
    fs::create_dir_all(&seat).unwrap();
    fs::create_dir_all(&acct).unwrap();
    fs::write(acct.join("auth.json"), "{\"tokens\":1}").unwrap();
    let seat = fs::canonicalize(&seat).unwrap();
    let _guard = crate::sandbox::daily::override_seatbelt_available(true);
    let mut core = Sessions::open(&home).unwrap();
    let start = |resume: Option<&str>| StartSession {
        kind: AgentKind::Codex,
        resume: resume.map(String::from),
        ..claude_start(&seat, &[])
    };
    let prepared = |core: &Sessions, resume: Option<&str>, id: &str| {
        let mut launch = core.launch(start(resume));
        launch.id = id.into();
        launch.cwd = seat.clone();
        launch.project = seat.clone();
        launch.home_lock = true;
        launch.config = Some(("CODEX_HOME", acct.clone()));
        launch.prepare_daily_home_lock(Default::default()).unwrap();
        launch
    };
    let want = home.join("codex-seats/seat-1");

    // A fresh start: its own folder under daily-agent-state, with the account's sign-in, named in CODEX_HOME.
    let launch = prepared(&core, None, "seat-1");
    let spec = launch.daily_sandbox.as_ref().unwrap();
    assert_eq!(spec.codex_home.as_deref(), Some(want.as_path()));
    assert!(want.join("auth.json").is_file());
    let cmd = launch.codex_seat_command("codex");
    assert_eq!(cmd.get_env("CODEX_HOME"), Some(want.as_os_str()));
    let policy = crate::sandbox::daily::daily_lock_policy(spec).unwrap();
    assert!(
        policy.contains(&want.to_string_lossy().into_owned()),
        "{policy}"
    );

    // A resume continues in the same folder (it keeps the run's artifacts key), and so does a reattach.
    let prior: Session = serde_json::from_value(serde_json::json!({
        "id": "seat-1", "kind": AgentKind::Codex, "project": seat, "cwd": seat, "label": "Home",
        "state": SessionState::Exited, "agent_session_id": "conv-1", "agent_version": null,
        "untested": false, "pid": null, "home_lock": true,
    }))
    .unwrap();
    let mut resumed = prior.clone();
    resumed.id = "seat-2".into();
    resumed.artifacts = Some("seat-1".into());
    core.entries.insert(
        "seat-1".into(),
        super::super::persist::loaded_entry(&home, prior),
    );
    let launch = prepared(&core, Some("conv-1"), "seat-2");
    let spec = launch.daily_sandbox.as_ref().unwrap();
    assert_eq!(spec.codex_home.as_deref(), Some(want.as_path()));
    let entry = super::super::persist::loaded_entry(&home, resumed);
    let spec = entry.daily_sandbox.as_ref().unwrap();
    assert_eq!(spec.codex_home.as_deref(), Some(want.as_path()));

    // An ACP seat gets none.
    let mut acp = core.launch(StartSession {
        kind: AgentKind::Acp,
        args: vec!["opencode".into()],
        ..claude_start(&seat, &[])
    });
    acp.id = "acp-1".into();
    acp.cwd = seat.clone();
    acp.project = seat.clone();
    acp.home_lock = true;
    acp.prepare_daily_home_lock(Default::default()).unwrap();
    assert!(acp.daily_sandbox.as_ref().unwrap().codex_home.is_none());
    fs::remove_dir_all(home).unwrap();
}

const HOME_REFUSAL: &str =
    "Home seats are Claude in v1 (the chief of staff's lock is for Claude seats)";

/// A Codex or ACP launch in the Home seat with the lock, on an account folder (never the owner's own Codex home).
fn home_daily_launch(
    core: &Sessions,
    seat: &Path,
    acct: &Path,
    kind: AgentKind,
    id: &str,
) -> Launch {
    let args = match kind {
        AgentKind::Acp => vec!["opencode".to_string()],
        _ => vec![],
    };
    let mut launch = core.launch(StartSession {
        kind,
        args,
        ..claude_start(seat, &[])
    });
    launch.id = id.into();
    launch.cwd = seat.to_path_buf();
    launch.project = seat.to_path_buf();
    launch.home_lock = true;
    if kind == AgentKind::Codex {
        launch.config = Some(("CODEX_HOME", acct.to_path_buf()));
    }
    launch
}

fn home_daily_setup(name: &str) -> (ScratchDir, PathBuf, PathBuf) {
    let home = scratch(name);
    let seat = crate::team::Team::open(&home).home();
    let acct = home.join("accounts/codex/acct-1");
    fs::create_dir_all(&seat).unwrap();
    fs::create_dir_all(&acct).unwrap();
    let seat = fs::canonicalize(&seat).unwrap();
    (home, seat, acct)
}

#[test]
fn home_codex_or_acp_start_refused_when_seatbelt_check_fails() {
    let (home, seat, acct) = home_daily_setup("home-seatbelt-check");
    let core = Sessions::open(&home).unwrap();
    // The whole start asks Codex its version before the Home lock's check: an approved fake answers it, so the refusal
    // below never depends on a codex installed on this host.
    fake_agents();
    let program = FAKE_AGENTS.get().unwrap().1.clone();
    let check =
        crate::approval::command_check(&home, AgentKind::Codex, program, vec![], vec![]).unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();
    for kind in [AgentKind::Codex, AgentKind::Acp] {
        // No Seatbelt on this host: refused before anything is copied or written.
        {
            let _guard = crate::sandbox::daily::override_seatbelt_available(false);
            let mut launch = home_daily_launch(&core, &seat, &acct, kind, "chk-1");
            let err = launch
                .prepare_daily_home_lock(Default::default())
                .unwrap_err();
            assert_eq!(err, HOME_REFUSAL, "{kind:?}");
            assert!(launch.daily_sandbox.is_none());
            assert!(!home.join("codex-seats/chk-1").exists());
            let whole = core
                .launch(StartSession {
                    kind,
                    args: launch.start.args.clone(),
                    ..claude_start(&seat, &[])
                })
                .owner_start()
                .prepare();
            assert_eq!(whole.err().as_deref(), Some(HOME_REFUSAL), "{kind:?}");
        }
        let _guard = crate::sandbox::daily::override_seatbelt_available(true);
        // Seatbelt is there but no profile can be made for this start (a grant that targets the Nunchiro folder).
        let mut launch = home_daily_launch(&core, &seat, &acct, kind, "chk-2");
        launch.inherited_folders = vec![home.to_path_buf()];
        let err = launch
            .prepare_daily_home_lock(Default::default())
            .unwrap_err();
        assert_eq!(err, HOME_REFUSAL, "{kind:?}");
        assert!(launch.daily_sandbox.is_none());
        // The check passes: the start carries the lock and its wrapped profile is on disk.
        let mut launch = home_daily_launch(&core, &seat, &acct, kind, "chk-3");
        launch.prepare_daily_home_lock(Default::default()).unwrap();
        assert_eq!(launch.daily_sandbox.as_ref().unwrap().agent_kind, kind);
        let profile = crate::sandbox::daily::profile_path(&home, "chk-3");
        let text = fs::read_to_string(&profile).unwrap();
        assert!(text.contains("(deny file-write*)"), "{text}");
        drop(launch); // an uncommitted launch removes its profile
        assert!(!profile.exists());
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn home_codex_and_acp_seats_clamped_to_accept_edits() {
    let (home, seat, acct) = home_daily_setup("home-clamp");
    let _guard = crate::sandbox::daily::override_seatbelt_available(true);
    let mut core = Sessions::open(&home).unwrap();
    let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let ask = words(&[
        "-a",
        "on-request",
        "-s",
        "workspace-write",
        "-c",
        r#"approvals_reviewer="user""#,
    ]);
    // A stored choice above Accept edits comes down to it (Codex's ask); a lower one stays where it is.
    for stored in ["full-access", "auto", "own", "accept-edits", "ask"] {
        core.settings.features.insert(
            crate::agent_permission::FEATURE_KEY.into(),
            serde_json::json!({ "codex": stored }),
        );
        let mut launch = home_daily_launch(&core, &seat, &acct, AgentKind::Codex, "clamp-1");
        launch.owner = true;
        launch.prepare_daily_home_lock(Default::default()).unwrap();
        assert_eq!(launch.permission, ask, "{stored}");
        assert_eq!(launch.ran_mode.as_deref(), Some("ask"), "{stored}");
    }
    // A start's own arguments that ask for more than Accept edits are taken out.
    for args in [
        words(&["--approve-for-me"]),
        words(&["-c", "approvals_reviewer=auto_review"]),
        words(&["--config=approvals_reviewer=\"auto_review\""]),
        words(&["-a", "never"]),
        words(&["--yolo"]),
    ] {
        let mut launch = home_daily_launch(&core, &seat, &acct, AgentKind::Codex, "clamp-2");
        launch.start.args = args.clone();
        launch.prepare_daily_home_lock(Default::default()).unwrap();
        assert!(
            launch.start.args.is_empty(),
            "{args:?}: {:?}",
            launch.start.args
        );
    }
    // ACP: no permission flag, no mode option above Ask, and the owner's permission answers never answer for a
    // locked seat, wherever its project is.
    let mut acp = home_daily_launch(&core, &seat, &acct, AgentKind::Acp, "clamp-3");
    acp.prepare_daily_home_lock(Default::default()).unwrap();
    assert!(acp.permission.is_empty());
    for mode in ["accept-edits", "auto", "full-access", "bypass", "yolo"] {
        assert!(
            crate::caps::check_acp_mode_option(crate::api::PermissionChoice::Ask, mode).is_err()
        );
    }
    let elsewhere = fs::canonicalize(home.parent().unwrap()).unwrap();
    core.settings
        .permission_answers
        .insert(elsewhere.clone(), true);
    let mut meta: Session = serde_json::from_value(serde_json::json!({
        "id": "acp-1", "kind": AgentKind::Acp, "project": elsewhere, "cwd": seat, "label": "Home",
        "state": SessionState::Running, "agent_session_id": null, "agent_version": null,
        "untested": false, "pid": null, "home_lock": true, "acp_agent": "opencode",
    }))
    .unwrap();
    let answers = |meta: &Session| {
        super::super::refresh::acp_answers_permissions(&core.settings, &core.home, meta, None)
    };
    assert!(!answers(&meta));
    meta.home_lock = false;
    assert!(answers(&meta), "an unmarked ACP seat outside the lock");
    // A linked worktree with no switch of its own follows its repository's, which is on: still never for a locked
    // seat.
    meta.project = elsewhere.join("linked-worktree");
    let from_repo = |meta: &Session| {
        super::super::refresh::acp_answers_permissions(
            &core.settings,
            &core.home,
            meta,
            Some(&elsewhere),
        )
    };
    assert!(from_repo(&meta));
    meta.home_lock = true;
    assert!(!from_repo(&meta));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn codex_seat_home_kept_while_its_row_exists_and_swept_once_gone() {
    let home = scratch("codex-seat-sweep");
    let seats = home.join("codex-seats");
    let outside = home.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "x").unwrap();
    {
        let mut core = Sessions::open(&home).unwrap();
        // A resumed run names its seat home by its artifacts key; an older row by its own id.
        for (id, artifacts) in [("row-1", Some("seat-a")), ("row-2", None)] {
            let meta: Session = serde_json::from_value(serde_json::json!({
                "id": id, "kind": AgentKind::Codex, "project": home, "cwd": home, "label": "Home",
                "state": SessionState::Closed, "agent_session_id": null, "agent_version": null,
                "untested": false, "pid": null, "home_lock": true, "artifacts": artifacts,
            }))
            .unwrap();
            let entry = super::super::persist::loaded_entry(&home, meta);
            core.entries.insert(id.into(), entry);
        }
        core.save().unwrap();
    }
    for key in ["seat-a", "row-2", "gone-1"] {
        fs::create_dir_all(seats.join(key).join("sessions")).unwrap();
        fs::write(seats.join(key).join("auth.json"), "{}").unwrap();
    }
    std::os::unix::fs::symlink(&outside, seats.join("gone-link")).unwrap();
    let core = Sessions::open(&home).unwrap();
    assert_eq!(
        core.entries["row-1"].meta.codex_home.as_deref(),
        Some(seats.join("seat-a").as_path())
    );
    assert!(
        seats.join("seat-a/auth.json").exists(),
        "a closed row's seat home stays for its resume"
    );
    assert!(seats.join("row-2/auth.json").exists());
    assert!(
        !seats.join("gone-1").exists(),
        "a seat home whose row is gone is removed at startup"
    );
    assert!(fs::symlink_metadata(seats.join("gone-link")).is_err());
    assert!(
        outside.join("keep.txt").exists(),
        "a link in the seats folder is removed, never followed"
    );
    drop(core);
    fs::remove_dir_all(home).unwrap();
}
