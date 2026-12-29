//! Tests for mid-turn model/effort switches, input holds, Claude/Codex steer invariants, and ACP steer races (UX-MID-01 §6.4).
use super::*;
use crate::sessions::wake::Reached;
use std::os::unix::fs::PermissionsExt;

fn approve_bin(home: &Path, kind: AgentKind, bin: &Path) {
    let check =
        crate::approval::command_check(home, kind, bin.display().to_string(), vec![], vec![])
            .unwrap();
    crate::approval::command_grant(home, kind, check.hash.as_deref().unwrap()).unwrap();
}

fn setup_fake_pty(home: &Path, kind: AgentKind, stdin_log: &Path) -> PathBuf {
    let name = if kind == AgentKind::Codex {
        "codex"
    } else {
        "claude"
    };
    let bin = home.join("bin").join(name);
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let ready_file = stdin_log.with_extension("ready");
    let script = if kind == AgentKind::Codex {
        format!(
            "#!/usr/bin/python3\nimport os, sys, select, tty\nif sys.argv[1:2] == ['--version']: print('codex-cli 0.161.0'); sys.exit(0)\nif sys.argv[1:2] == ['app-server']: os.execv('{app}', ['{app}'])\ntty.setraw(0)\nsys.stdout.write('\\x1b[2J\\x1b[H› \\r\\n\\r\\n  gpt-5 medium · ~/p\\r\\n'); sys.stdout.flush()\nopen('{ready}', 'w').close()\nwith open('{log}', 'ab', buffering=0) as f:\n    while True:\n        r, _, _ = select.select([sys.stdin], [], [], 0.2)\n        if r:\n            b = os.read(0, 4096)\n            if not b: break\n            f.write(b)\n",
            app = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/codex-app-server"
            ),
            ready = ready_file.display(),
            log = stdin_log.display(),
        )
    } else {
        format!(
            "#!/usr/bin/python3\nimport os, sys, select, tty\nif sys.argv[1:2] == ['--version']: print('claude 2.1.326'); sys.exit(0)\ntty.setraw(0)\nsys.stdout.write('\\x1b[2J\\x1b[H────────────────────────────────────────\\r\\n❯ \\r\\n────────────────────────────────────────\\r\\n'); sys.stdout.flush()\nopen('{ready}', 'w').close()\nwith open('{log}', 'ab', buffering=0) as f:\n    while True:\n        r, _, _ = select.select([sys.stdin], [], [], 0.2)\n        if r:\n            b = os.read(0, 4096)\n            if not b: break\n            f.write(b)\n",
            ready = ready_file.display(),
            log = stdin_log.display(),
        )
    };
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    approve_bin(home, kind, &bin);
    bin
}

fn start_pty(core: &mut Sessions, project: &Path, kind: AgentKind, model: Option<&str>) -> String {
    let launch = core.launch(StartSession {
        kind,
        project: project.to_path_buf(),
        worktree: false,
        label: format!("{kind:?}"),
        args: vec![],
        model: model.map(String::from),
        effort: None,
        resume: None,
        account: None,
        permission_mode: None,
    });
    let launch = launch.prepare().unwrap();
    let session = core.start_with_parent(&launch, None).unwrap();
    let id = session.id;
    let entry = core.entries.get_mut(&id).unwrap();
    entry.meta.agent_session_id = Some(format!("conv-{id}"));
    entry.args = Some(vec![]);
    let prompt = if kind == AgentKind::Codex {
        "› \r\n\r\n  gpt-5 medium · /tmp\r\n"
    } else {
        "────────────────────────────────────────\r\n❯ \r\n────────────────────────────────────────\r\n"
    };
    entry.observer.screen.feed(prompt.as_bytes());
    entry.observer.behind = false;
    entry.observer.unlisted = false;
    entry.observer.before_box = false;
    // The fake Claude draws no footer. It runs in Full access.
    if kind == AgentKind::Claude {
        entry.observer.mode = Some(crate::api::PermissionChoice::FullAccess);
    }
    // Wait briefly so the fake PTY process opens its stdin reader before writes arrive.
    let wait_start = std::time::Instant::now();
    let ready_name = if kind == AgentKind::Codex {
        "codex.ready"
    } else {
        "claude.ready"
    };
    let ready = core.home.join(ready_name);
    while !ready.exists() && wait_start.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    id
}

pub(super) fn start_fake_acp(
    home: &Path,
    project: &Path,
    core: &mut Sessions,
    extra_args: &[&str],
) -> (String, PathBuf) {
    let log = home.join(format!("acp-{}.log", store::new_id().unwrap()));
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py");
    let mut args = vec![fixture.display().to_string(), log.display().to_string()];
    args.extend(extra_args.iter().map(|s| s.to_string()));
    let args_toml: Vec<String> = args.iter().map(|a| format!("{a:?}")).collect();
    fs::write(
        home.join("agents.toml"),
        format!(
            "[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [{}]\nenv = []\n",
            args_toml.join(", ")
        ),
    )
    .unwrap();
    let status = crate::approval::agent_status(home, "fake").unwrap();
    crate::approval::grant_agent(home, "fake", &status.hash).unwrap();
    let launch = core
        .launch(StartSession {
            kind: AgentKind::Acp,
            project: project.to_path_buf(),
            worktree: false,
            label: "fake".into(),
            args: vec!["fake".into()],
            model: None,
            effort: None,
            resume: None,
            account: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let session = core.start_with_parent(&launch, None).unwrap();
    let id = session.id;
    // Pump until handshake completes and model list is populated.
    let start = std::time::Instant::now();
    loop {
        core.tick().unwrap();
        if core.entries[&id].meta.model.is_some()
            || extra_args.contains(&"nomodels")
                && core.entries[&id]
                    .acp
                    .as_ref()
                    .is_some_and(crate::acp::Acp::handshaken)
        {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "acp handshake timeout"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    (id, log)
}

fn switch_req(id: &str, model: Option<&str>, effort: Option<&str>) -> Request {
    Request::Session(SessionReq::SwitchModel {
        id: id.into(),
        model: model.map(String::from),
        effort: effort.map(String::from),
        fast: None,
        ultracode: None,
    })
}

fn acp_logged(log: &Path) -> Vec<serde_json::Value> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .collect()
}

fn wait_for_bytes(log: &Path, needle: &[u8]) -> Vec<u8> {
    let start = std::time::Instant::now();
    loop {
        let bytes = fs::read(log).unwrap_or_default();
        if bytes.windows(needle.len()).any(|w| w == needle) {
            return bytes;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "timed out waiting for {:?} in {:?}",
            String::from_utf8_lossy(needle),
            String::from_utf8_lossy(&bytes)
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn claude_midturn_text_needs_no_interrupt() {
    let home = scratch("claude-midturn");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&id, true).unwrap(); // mark working
        id
    };
    // Queue a pending model switch during the turn: must NOT block Claude mid-turn steer!
    let ack =
        crate::sessions::switch_model(&registry, switch_req(&id, Some("sonnet"), Some("high")))
            .unwrap();
    assert!(matches!(ack, Reply::Ack));

    {
        let mut s = registry.lock().unwrap();
        let reply = s
            .steer_now("user", &id, "midturn claude note".into(), &[])
            .unwrap();
        assert!(matches!(reply, Reply::Delivery { .. }));
        s.tick().unwrap();
    }
    let bytes = wait_for_bytes(&log, b"midturn claude note");
    assert!(
        !bytes.contains(&0x1b),
        "working Claude midturn text must write zero Esc bytes: {:?}",
        String::from_utf8_lossy(&bytes)
    );
    // Verify text appears exactly once.
    let count = bytes
        .windows(b"midturn claude note".len())
        .filter(|w| *w == b"midturn claude note")
        .count();
    assert_eq!(count, 1);

    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn codex_steer_uses_gated_pty_interrupt() {
    let home = scratch("codex-steer-gate");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("codex.stdin");
    setup_fake_pty(&home, AgentKind::Codex, &log);

    let mut s = Sessions::open(&home).unwrap();
    let id = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
    s.queue.acp_turn(&id, true).unwrap();

    // Unseen pending decision refuses BEFORE any byte is written.
    let item = s
        .queue
        .acp_ask(&id, queue::Kind::Permission, "allow edit".into())
        .unwrap();
    let err = s
        .steer_now("user", &id, "codex steer".into(), &[])
        .unwrap_err();
    assert_eq!(err, "agent_blocked");
    assert!(
        fs::read(&log).unwrap_or_default().is_empty(),
        "zero bytes on blocked"
    );
    s.queue.remove(&item).unwrap();

    // Now working with no decision: writes exactly one Esc, queues text, then delivers once after turn ends.
    let reply = s
        .steer_now("user", &id, "codex steer msg".into(), &[])
        .unwrap();
    assert!(matches!(reply, Reply::Delivery { .. }));
    let after_esc = wait_for_bytes(&log, &[0x1b]);
    assert_eq!(after_esc.iter().filter(|b| **b == 0x1b).count(), 1);
    assert!(
        !after_esc
            .windows(b"codex steer msg".len())
            .any(|w| w == b"codex steer msg"),
        "text waits until turn unwinds"
    );

    // End the turn -> text goes once!
    s.queue.acp_turn(&id, false).unwrap();
    s.tick().unwrap();
    let final_bytes = wait_for_bytes(&log, b"codex steer msg");
    assert_eq!(final_bytes.iter().filter(|b| **b == 0x1b).count(), 1);
    assert_eq!(
        final_bytes
            .windows(b"codex steer msg".len())
            .filter(|w| *w == b"codex steer msg")
            .count(),
        1
    );

    let _ = s.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_steer_cancel_write_failure_leaves_text_with_caller() {
    let home = scratch("acp-cancel-fail");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, _log) = start_fake_acp(&home, &project, &mut core, &[]);

    // Start a held turn.
    core.send("user", &id, "hold".into(), vec![], true).unwrap();
    assert!(core.entries[&id].acp.as_ref().unwrap().prompting());

    // Stop the underlying agent child, then wait until `acp.cancel` fails (writer exited on EPIPE).
    {
        let start = std::time::Instant::now();
        let entry = core.entries.get_mut(&id).unwrap();
        let acp = entry.acp.as_mut().unwrap();
        acp.stop();
        while acp.cancel(&mut core.queue).is_ok() {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(5),
                "writer never disconnected"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    let res =
        crate::sessions::acp_steer::acp_steer(&mut core, "user", &id, "say:lost-cancel".into());
    assert!(
        res.is_err(),
        "cancel write failure must return Err: {res:?}"
    );
    let entry = &core.entries[&id];
    assert!(
        entry
            .meta
            .send_queue
            .iter()
            .all(|r| r.content != "say:lost-cancel"),
        "row must not remain queued on cancel write failure"
    );
    assert!(
        entry
            .meta
            .send_log
            .iter()
            .any(|r| r.content == "say:lost-cancel" && r.status == "canceled"),
        "failed cancel must log row as canceled: {:?}",
        entry.meta.send_log
    );
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_steer_goes_before_wakes_and_keeps_wake_keys() {
    let home = scratch("acp-steer-wakes");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, _log) = start_fake_acp(&home, &project, &mut core, &[]);

    core.send("user", &id, "hold".into(), vec![], true).unwrap();
    let wake = core
        .begin_send(
            "worker-1",
            &id,
            "worker w1 done".into(),
            vec![],
            true,
            "queued",
        )
        .unwrap();
    core.wake_rows.insert(wake.id.clone());
    core.entries
        .get_mut(&id)
        .unwrap()
        .delivery
        .wake_keys
        .insert(wake.id.clone(), ("worker-1".into(), Reached::Done, 1));

    let Reply::Delivery { send: steer_row } = core
        .steer_now("user", &id, "say:owner-first".into(), &[])
        .unwrap()
    else {
        panic!("expected Delivery");
    };
    let entry = &core.entries[&id];
    assert_eq!(entry.meta.send_queue[0].id, steer_row.id);
    assert_eq!(entry.meta.send_queue[1].id, wake.id);
    assert!(!core.wake_rows.contains(&steer_row.id));
    assert!(!entry.delivery.wake_keys.contains_key(&steer_row.id));
    assert_eq!(
        entry.delivery.wake_keys.get(&wake.id),
        Some(&("worker-1".into(), Reached::Done, 1))
    );

    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn last_pick_wins_and_running_pair_cancels_and_invalid_keeps_earlier() {
    let home = scratch("pick-rules");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let (claude_id, acp_id) = {
        let mut s = registry.lock().unwrap();
        let claude_id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&claude_id, true).unwrap();
        let (acp_id, _) = start_fake_acp(&home, &project, &mut s, &["nomodels"]);
        s.send("user", &acp_id, "hold".into(), vec![], true)
            .unwrap();
        (claude_id, acp_id)
    };

    // Last pick wins on Claude.
    crate::sessions::switch_model(
        &registry,
        switch_req(&claude_id, Some("sonnet"), Some("low")),
    )
    .unwrap();
    crate::sessions::switch_model(
        &registry,
        switch_req(&claude_id, Some("haiku"), Some("high")),
    )
    .unwrap();
    {
        let s = registry.lock().unwrap();
        let snap = s.snapshot_session(&s.entries[&claude_id].meta);
        let ps = snap.pending_switch.unwrap();
        assert_eq!(ps.model.as_deref(), Some("haiku"));
        assert_eq!(ps.effort.as_deref(), Some("high"));
        assert_eq!(ps.state, "queued");
    }

    // Invalid pick returns Err and keeps the earlier valid pick.
    let err =
        crate::sessions::switch_model(&registry, switch_req(&claude_id, Some("not-a-model"), None))
            .unwrap_err();
    assert_eq!(err, "unknown model");
    {
        let s = registry.lock().unwrap();
        let ps = s
            .snapshot_session(&s.entries[&claude_id].meta)
            .pending_switch
            .unwrap();
        assert_eq!(ps.model.as_deref(), Some("haiku"));
    }

    // Picking the running pair cancels the pending switch.
    let ack = crate::sessions::switch_model(&registry, switch_req(&claude_id, Some("opus"), None))
        .unwrap();
    assert!(matches!(ack, Reply::Ack));
    {
        let s = registry.lock().unwrap();
        assert!(
            s.snapshot_session(&s.entries[&claude_id].meta)
                .pending_switch
                .is_none()
        );
    }

    // ACP running pair (None, None) with a pending switch (effort "low") cancels BEFORE "pick one of the agent's models".
    {
        let mut s = registry.lock().unwrap();
        s.entries.get_mut(&acp_id).unwrap().meta.model = None;
        s.entries.get_mut(&acp_id).unwrap().meta.effort = None;
    }
    crate::sessions::switch_model(&registry, switch_req(&acp_id, None, Some("low"))).unwrap();
    let ack = crate::sessions::switch_model(&registry, switch_req(&acp_id, None, None)).unwrap();
    assert!(matches!(ack, Reply::Ack));
    {
        let mut s = registry.lock().unwrap();
        assert!(
            s.snapshot_session(&s.entries[&acp_id].meta)
                .pending_switch
                .is_none()
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn midturn_switch_applies_before_the_next_prompt_and_steer_uses_new_model() {
    let home = scratch("switch-boundary");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let (acp_id, acp_log) = {
        let mut s = registry.lock().unwrap();
        start_fake_acp(&home, &project, &mut s, &[])
    };

    // Start held ACP turn, queue pending switch to ("smart", "low"), and verify NO RPC during turn.
    {
        let mut s = registry.lock().unwrap();
        s.send("user", &acp_id, "hold".into(), vec![], true)
            .unwrap();
    }
    crate::sessions::switch_model(&registry, switch_req(&acp_id, Some("smart"), Some("low")))
        .unwrap();
    assert!(
        acp_logged(&acp_log)
            .iter()
            .all(|m| m["method"] != "session/set_config_option"),
        "no config RPC during running turn"
    );

    // Steer with pending switch: order at boundary MUST be TurnEnd(A) -> set_config_option -> prompt(t1).
    {
        let mut s = registry.lock().unwrap();
        s.steer_now("user", &acp_id, "say:on-new-model".into(), &[])
            .unwrap();
    }
    let start = std::time::Instant::now();
    loop {
        {
            let mut s = registry.lock().unwrap();
            s.tick().unwrap();
            let entry = &s.entries[&acp_id];
            let logs = acp_logged(&acp_log);
            let sent_t1 = logs.iter().any(|m| {
                m["method"] == "session/prompt"
                    && m["params"]["prompt"][0]["text"] == "say:on-new-model"
            });
            if sent_t1
                && entry.meta.model.as_deref() == Some("smart")
                && entry.meta.effort.as_deref() == Some("low")
            {
                let first_cfg = logs
                    .iter()
                    .position(|m| m["method"] == "session/set_config_option")
                    .expect("config set logged");
                let last_cfg = logs
                    .iter()
                    .rposition(|m| m["method"] == "session/set_config_option")
                    .unwrap();
                let t1_pos = logs
                    .iter()
                    .position(|m| {
                        m["method"] == "session/prompt"
                            && m["params"]["prompt"][0]["text"] == "say:on-new-model"
                    })
                    .unwrap();
                assert!(
                    first_cfg < t1_pos && last_cfg < t1_pos,
                    "switch must finish before t1: {logs:?}"
                );
                assert!(entry.delivery.next_switch.is_none());
                break;
            }
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "acp switch+steer timeout"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn composer_text_is_held_while_a_switch_is_due() {
    let home = scratch("composer-held-switch");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    crate::sessions::switch_model(&registry, switch_req(&id, Some("sonnet"), None)).unwrap();

    // End the turn (at rest) so the pending switch is now DUE (input_held == true).
    {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        assert!(next_switch::input_held(&s, &id));

        // Composer sends text (and follow-up Enter): must NOT write raw PTY bytes; queues row + sets held_enter!
        let r1 = s
            .handle(Request::Chat(ChatReq::SendText {
                id: id.clone(),
                text: "held composer prompt".into(),
                seen: vec![],
                composer: true,
                unheard: false,
            }))
            .unwrap();
        assert!(matches!(r1, Reply::Ack));
        assert!(s.entries[&id].delivery.held_enter);
        assert_eq!(s.entries[&id].meta.send_queue.len(), 1);
        assert_eq!(
            s.entries[&id].meta.send_queue[0].content,
            "held composer prompt"
        );
        let snap = s.snapshot_session(&s.entries[&id].meta);
        assert_eq!(
            snap.send_waits
                .get(&s.entries[&id].meta.send_queue[0].id)
                .map(String::as_str),
            Some("switch")
        );

        let r2 = s
            .handle(Request::Chat(ChatReq::SendKeys {
                id: id.clone(),
                keys: vec!["enter".into()],
                seen: vec![],
                composer: true,
            }))
            .unwrap();
        assert!(matches!(r2, Reply::Ack));
        assert!(!s.entries[&id].delivery.held_enter);
        assert!(
            fs::read(&log).unwrap_or_default().is_empty(),
            "no raw paste while switch is due"
        );

        // Cancel the switch (pick running pair) -> tick delivers the held prompt once!
        drop(s);
    }
    crate::sessions::switch_model(&registry, switch_req(&id, Some("opus"), None)).unwrap();
    {
        let mut s = registry.lock().unwrap();
        s.tick().unwrap();
    }
    let bytes = wait_for_bytes(&log, b"held composer prompt");
    assert_eq!(
        bytes
            .windows(b"held composer prompt".len())
            .filter(|w| *w == b"held composer prompt")
            .count(),
        1
    );

    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn failed_or_hung_switch_keeps_the_model_and_releases_the_queue() {
    let home = scratch("switch-fail-hang");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();

    // Case 1: ACP model fails -> must NOT send effort step; keeps model; releases queued prompt!
    {
        let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
        let (id, log) = {
            let mut s = registry.lock().unwrap();
            start_fake_acp(&home, &project, &mut s, &["set-model-fails"])
        };
        {
            let mut s = registry.lock().unwrap();
            s.send("user", &id, "hold".into(), vec![], true).unwrap();
        }
        crate::sessions::switch_model(&registry, switch_req(&id, Some("smart"), Some("low")))
            .unwrap();
        {
            let mut s = registry.lock().unwrap();
            s.steer_now("user", &id, "say:after-fail".into(), &[])
                .unwrap();
        }
        let start = std::time::Instant::now();
        loop {
            let mut s = registry.lock().unwrap();
            s.tick().unwrap();
            let snap = s.snapshot_session(&s.entries[&id].meta);
            let logs = acp_logged(&log);
            let sent = logs.iter().any(|m| {
                m["method"] == "session/prompt"
                    && m["params"]["prompt"][0]["text"] == "say:after-fail"
            });
            if snap
                .pending_switch
                .as_ref()
                .is_some_and(|p| p.state == "failed")
                && sent
            {
                let cfgs: Vec<&str> = logs
                    .iter()
                    .filter(|m| m["method"] == "session/set_config_option")
                    .filter_map(|m| m["params"]["configId"].as_str())
                    .collect();
                assert_eq!(
                    cfgs,
                    vec!["model"],
                    "failed model step must not continue to effort step"
                );
                assert_eq!(snap.model.as_deref(), Some("fast"));
                break;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "model-fail timeout: {snap:?}"
            );
            drop(s);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = registry.lock().unwrap().handle(Request::Stop);
    }

    // Case 2: ACP switch hangs -> backdated 15 s timeout sets error "no answer in 15 s" and releases queue!
    {
        let home2 = scratch("switch-hang");
        let registry = std::sync::Mutex::new(Sessions::open(&home2).unwrap());
        let (id, log) = {
            let mut s = registry.lock().unwrap();
            start_fake_acp(&home2, &project, &mut s, &["set-hang"])
        };
        {
            let mut s = registry.lock().unwrap();
            s.send("user", &id, "hold".into(), vec![], true).unwrap();
        }
        crate::sessions::switch_model(&registry, switch_req(&id, Some("smart"), None)).unwrap();
        {
            let mut s = registry.lock().unwrap();
            s.steer_now("user", &id, "say:after-hang".into(), &[])
                .unwrap();
        }
        // Wait until Applying starts.
        let start = std::time::Instant::now();
        loop {
            let mut s = registry.lock().unwrap();
            s.tick().unwrap();
            let snap = s.snapshot_session(&s.entries[&id].meta);
            if snap
                .pending_switch
                .as_ref()
                .is_some_and(|p| p.state == "applying")
            {
                s.entries
                    .get_mut(&id)
                    .unwrap()
                    .acp
                    .as_mut()
                    .unwrap()
                    .backdate_setting(std::time::Duration::from_secs(20));
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            drop(s);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let start = std::time::Instant::now();
        loop {
            let mut s = registry.lock().unwrap();
            s.tick().unwrap();
            let snap = s.snapshot_session(&s.entries[&id].meta);
            let sent = acp_logged(&log).iter().any(|m| {
                m["method"] == "session/prompt"
                    && m["params"]["prompt"][0]["text"] == "say:after-hang"
            });
            if snap
                .pending_switch
                .as_ref()
                .is_some_and(|p| p.state == "failed")
                && sent
            {
                assert_eq!(
                    snap.pending_switch.as_ref().unwrap().error.as_deref(),
                    Some("no answer in 15 s")
                );
                break;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(10));
            drop(s);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = registry.lock().unwrap().handle(Request::Stop);
        let _ = fs::remove_dir_all(&home2);
    }

    // Case 3: Codex with text in the box at rest -> fails after SWITCH_HOLD and releases queue.
    {
        let home3 = scratch("switch-codex-box");
        let log3 = home3.join("codex.stdin");
        setup_fake_pty(&home3, AgentKind::Codex, &log3);
        let registry = std::sync::Mutex::new(Sessions::open(&home3).unwrap());
        let id = {
            let mut s = registry.lock().unwrap();
            let id = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
            s.queue.acp_turn(&id, true).unwrap();
            id
        };
        crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-6-luna"), None))
            .unwrap();
        {
            let mut s = registry.lock().unwrap();
            // Put user draft text in Codex's input box, then end turn.
            s.entries
                .get_mut(&id)
                .unwrap()
                .observer
                .screen
                .feed(b"\x1b[2J\x1b[H\xe2\x80\xba draft in box\n");
            s.queue.acp_turn(&id, false).unwrap();
            next_switch::advance(&mut s);
            // Still queued while under SWITCH_HOLD.
            assert_eq!(
                s.snapshot_session(&s.entries[&id].meta)
                    .pending_switch
                    .unwrap()
                    .state,
                "queued"
            );
            next_switch::backdate_rest_since(&mut s, &id, std::time::Duration::from_secs(12));
            next_switch::advance(&mut s);
            let ps = s
                .snapshot_session(&s.entries[&id].meta)
                .pending_switch
                .unwrap();
            assert_eq!(ps.state, "failed");
            assert!(
                ps.error.as_deref().unwrap_or("").contains("input box"),
                "{ps:?}"
            );
            assert!(
                !next_switch::input_held(&s, &id),
                "failed switch releases queue hold"
            );
            let _ = s.handle(Request::Stop);
        }
        let _ = fs::remove_dir_all(&home3);
    }

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn codex_job_backs_off_when_a_turn_started_and_failover_never_queues() {
    let home = scratch("codex-job-backoff");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("codex.stdin");
    setup_fake_pty(&home, AgentKind::Codex, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };

    // Failover / direct switch_model_checked while working must keep refusal and NEVER queue.
    let err = super::super::switch_hooks::switch_model_checked(
        &registry,
        switch_req(&id, Some("gpt-6-luna"), None),
        |_| Ok(()),
    )
    .unwrap_err();
    assert!(
        err.contains("working"),
        "failover must keep busy refusal: {err}"
    );
    assert!(
        registry.lock().unwrap().entries[&id]
            .delivery
            .next_switch
            .is_none(),
        "failover_model_only_never_queues"
    );

    // Owner switch queues while working, enters Applying at rest, then a turn starts before job runs -> backs off to Queued!
    crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-6-luna"), None)).unwrap();
    let nonce = {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        next_switch::advance(&mut s);
        let ns = s.entries[&id].delivery.next_switch.as_ref().unwrap();
        assert!(ns.is_applying());
        let nonce = ns.nonce;
        // Turn starts meanwhile!
        s.queue.acp_turn(&id, true).unwrap();
        nonce
    };

    next_switch::run_codex_job(&registry, &id, nonce, Some("gpt-6-luna".into()), None);
    {
        let mut s = registry.lock().unwrap();
        assert!(
            s.entries.contains_key(&id),
            "Codex must NOT have been stopped on backoff"
        );
        let ps = s
            .snapshot_session(&s.entries[&id].meta)
            .pending_switch
            .unwrap();
        assert_eq!(
            ps.state, "queued",
            "must back off to queued when turn started"
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn midturn_switch_applies_for_claude_and_codex_before_next_prompt() {
    let home = scratch("switch-claude-codex");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let claude_log = home.join("claude.stdin");
    let codex_log = home.join("codex.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &claude_log);
    setup_fake_pty(&home, AgentKind::Codex, &codex_log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let (claude_id, codex_id) = {
        let mut s = registry.lock().unwrap();
        let cl = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        let cx = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
        s.queue.acp_turn(&cl, true).unwrap();
        s.queue.acp_turn(&cx, true).unwrap();
        (cl, cx)
    };

    // Queue pending switches during turns: zero keys or restarts during the turn!
    crate::sessions::switch_model(
        &registry,
        switch_req(&claude_id, Some("sonnet"), Some("high")),
    )
    .unwrap();
    crate::sessions::switch_model(&registry, switch_req(&codex_id, Some("gpt-6-luna"), None))
        .unwrap();
    assert!(fs::read(&claude_log).unwrap_or_default().is_empty());
    assert!(registry.lock().unwrap().entries.contains_key(&codex_id));

    // Queue a follow-up prompt on each session.
    {
        let mut s = registry.lock().unwrap();
        s.begin_send(
            "user",
            &claude_id,
            "after claude switch".into(),
            vec![],
            true,
            "queued",
        )
        .unwrap();
        s.begin_send(
            "user",
            &codex_id,
            "after codex switch".into(),
            vec![],
            true,
            "queued",
        )
        .unwrap();

        // End turns -> tick starts Claude picker (0x1bp) and puts Codex into Applying WITHOUT writing prompts yet!
        s.queue.acp_turn(&claude_id, false).unwrap();
        s.queue.acp_turn(&codex_id, false).unwrap();
        s.delivery_pass().unwrap();

        assert!(
            s.entries[&claude_id].switch.is_some(),
            "Claude picker opened at turn boundary"
        );
        assert_eq!(
            s.entries[&claude_id].meta.send_queue.len(),
            2,
            "Claude prompt held behind picker"
        );
        assert!(
            s.entries[&codex_id]
                .delivery
                .next_switch
                .as_ref()
                .unwrap()
                .is_applying()
        );
        assert_eq!(
            s.entries[&codex_id].meta.send_queue.len(),
            1,
            "Codex prompt held while Applying"
        );
    }
    let claude_bytes = wait_for_bytes(&claude_log, b"\x1bp");
    assert!(
        !claude_bytes
            .windows(b"after claude switch".len())
            .any(|w| w == b"after claude switch"),
        "Claude prompt must not be sent before picker finishes"
    );

    // Run Codex off-lock job -> replaces Codex on gpt-5.4 and carries over the queued prompt!
    let nonce = registry.lock().unwrap().entries[&codex_id]
        .delivery
        .next_switch
        .as_ref()
        .unwrap()
        .nonce;
    next_switch::run_codex_job(&registry, &codex_id, nonce, Some("gpt-6-luna".into()), None);
    {
        let mut s = registry.lock().unwrap();
        assert!(!s.entries.contains_key(&codex_id));
        let new_cx = s
            .entries
            .values()
            .find(|e| e.meta.kind == AgentKind::Codex && e.meta.resumed_from.contains(&codex_id))
            .expect("restarted Codex session")
            .meta
            .clone();
        assert_eq!(new_cx.model.as_deref(), Some("gpt-6-luna"));
        assert_eq!(new_cx.send_queue.len(), 1);
        assert_eq!(new_cx.send_queue[0].content, "after codex switch");
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn home_locked_acp_steer_refuses_bang_and_slash_prefixes() {
    let home = scratch("acp-steer-homelock");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, log) = start_fake_acp(&home, &project, &mut core, &[]);
    core.entries.get_mut(&id).unwrap().meta.home_lock = true;

    core.send("user", &id, "hold".into(), vec![], true).unwrap();
    assert!(core.entries[&id].acp.as_ref().unwrap().prompting());

    for bad in ["/status", "  /status", "!ls", "#note", "&bg"] {
        let err = core
            .steer_now("lead-1", &id, bad.into(), &[])
            .expect_err(&format!("expected home_lock refusal for {bad:?}"));
        assert_eq!(
            err,
            "text for the chief of staff's seat may not start with ! / # or &"
        );
    }
    assert!(
        core.entries[&id].meta.send_queue.is_empty(),
        "refused prefixes must not queue rows"
    );
    assert!(
        acp_logged(&log)
            .iter()
            .all(|m| m["method"] != "session/cancel"),
        "refused prefixes must not send session/cancel"
    );

    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn applying_switch_refuses_raw_enter_and_blank_composer_text() {
    let home = scratch("switch-apply-guards");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    crate::sessions::switch_model(&registry, switch_req(&id, Some("sonnet"), None)).unwrap();

    {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        s.delivery_pass().unwrap();
        assert!(s.entries[&id].switch.is_some());
        assert!(next_switch::is_applying(&s, &id));

        // Composer submits real words while Applying -> queued cleanly and sets held_enter.
        let ok = s
            .handle(Request::Chat(ChatReq::SendText {
                id: id.clone(),
                text: "valid words while applying".into(),
                seen: vec![],
                composer: true,
                unheard: false,
            }))
            .unwrap();
        assert!(matches!(ok, Reply::Ack));
        assert!(s.entries[&id].delivery.held_enter);

        let before = wait_for_bytes(&log, b"\x1bp");

        // Non-composer raw SendKeys(["enter"]) must NOT consume held_enter or write to PTY.
        let err_keys = s
            .handle(Request::Chat(ChatReq::SendKeys {
                id: id.clone(),
                keys: vec!["enter".into()],
                seen: vec![],
                composer: false,
            }))
            .expect_err("raw non-composer enter must be refused while Applying");
        assert_eq!(err_keys, "model switch in progress");
        assert!(
            s.entries[&id].delivery.held_enter,
            "held_enter must stay armed for the composer's own Enter"
        );

        // Blank composer SendText ("\r" and whitespace-only) must ALSO be refused and write 0 bytes.
        for blank in ["\r", "   ", "\x1b[200~\r\x1b[201~"] {
            let err_blank = s
                .handle(Request::Chat(ChatReq::SendText {
                    id: id.clone(),
                    text: blank.into(),
                    seen: vec![],
                    composer: true,
                    unheard: false,
                }))
                .expect_err(&format!(
                    "blank composer SendText {blank:?} must be refused while Applying"
                ));
            assert_eq!(err_blank, "model switch in progress");
        }

        std::thread::sleep(std::time::Duration::from_millis(80));
        let after = fs::read(&log).unwrap_or_default();
        assert_eq!(
            after.len(),
            before.len(),
            "refused raw enter and blank composer text must write 0 PTY bytes: {:?}",
            String::from_utf8_lossy(&after[before.len()..])
        );

        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_steer_refuses_when_not_in_a_turn() {
    let home = scratch("acp-steer-idle-guard");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, _log) = start_fake_acp(&home, &project, &mut core, &[]);

    let err = {
        let queue = &mut core.queue;
        let acp = core.entries.get_mut(&id).unwrap().acp.as_mut().unwrap();
        assert!(!acp.prompting());
        acp.steer(queue, "send-idle").unwrap_err()
    };
    assert_eq!(err, "agent is not in a turn");
    let acp = core.entries[&id].acp.as_ref().unwrap();
    assert!(acp.steer_phase().is_none());
    assert!(acp.steer_stop_phase().is_none());

    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_send_text_cr_clears_stale_held_enter() {
    let home = scratch("acp-held-enter-reset");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, _log) = start_fake_acp(&home, &project, &mut core, &[]);

    // Send without trailing \r -> sets held_enter = true.
    core.handle(Request::Chat(ChatReq::SendText {
        id: id.clone(),
        text: "say:first".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    }))
    .unwrap();
    assert!(core.entries[&id].delivery.held_enter);

    // Send with trailing \r -> clears stale held_enter back to false.
    core.handle(Request::Chat(ChatReq::SendText {
        id: id.clone(),
        text: "say:second\r".into(),
        seen: vec![],
        composer: false,
        unheard: false,
    }))
    .unwrap();
    assert!(!core.entries[&id].delivery.held_enter);

    // Follow-up lone Enter must now error instead of silently acking stale held_enter.
    let err = core
        .handle(Request::Chat(ChatReq::SendKeys {
            id: id.clone(),
            keys: vec!["enter".into()],
            seen: vec![],
            composer: false,
        }))
        .unwrap_err();
    assert!(err.contains("an ACP agent has no terminal"), "{err}");

    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn failed_deferred_codex_restart_remains_visible_on_exited_session_until_dismissed() {
    let home = scratch("codex-failed-visible");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("codex.stdin");
    setup_fake_pty(&home, AgentKind::Codex, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-6-luna"), None)).unwrap();

    let nonce = {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        next_switch::advance(&mut s);
        let ns = s.entries[&id].delivery.next_switch.as_ref().unwrap();
        assert!(ns.is_applying());
        ns.nonce
    };

    // Force restart failure AFTER old Codex stops by replacing home/artifacts with a regular file.
    let artifacts = home.join("artifacts");
    let _ = fs::remove_dir_all(&artifacts);
    fs::write(&artifacts, "block-codex-restart").unwrap();

    next_switch::run_codex_job(&registry, &id, nonce, Some("gpt-6-luna".into()), None);

    {
        let mut s = registry.lock().unwrap();
        assert_eq!(s.entries[&id].meta.state, SessionState::Exited);
        // Subsequent advance() must NOT wipe Failed on the exited session!
        next_switch::advance(&mut s);
        let snap = s.snapshot_session(&s.entries[&id].meta);
        let ps = snap
            .pending_switch
            .expect("failed deferred Codex restart must remain visible on exited session");
        assert_eq!(ps.state, "failed");
        assert!(
            ps.error
                .as_deref()
                .unwrap_or("")
                .contains("stopped and did not restart"),
            "{ps:?}"
        );
    }

    // Dismissing with the running pair clears the Failed chip even on the exited session.
    let ack = crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-5"), None))
        .expect("dismissing failed switch on exited session must Ack");
    assert!(matches!(ack, Reply::Ack));
    {
        let mut s = registry.lock().unwrap();
        assert!(
            s.snapshot_session(&s.entries[&id].meta)
                .pending_switch
                .is_none()
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn immediate_switch_on_blocked_state_clears_stale_pending_switch() {
    let home = scratch("switch-clear-stale");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    // Queue a pending switch while working, then end turn and put a usage limit on screen (so blocked_state == true).
    crate::sessions::switch_model(&registry, switch_req(&id, Some("sonnet"), None)).unwrap();
    {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        let reset = claude_reset_ahead();
        let screen = format!(
            "\x1b[2J\x1b[H You've hit your 5-hour limit \u{b7} resets {reset} (Asia/Seoul)\r\n────────────────────────────────────────\r\n❯ \r\n────────────────────────────────────────\r\n"
        );
        s.entries
            .get_mut(&id)
            .unwrap()
            .observer
            .screen
            .feed(screen.as_bytes());
        crate::usage::observe_limit(
            &s.home,
            &id,
            AgentKind::Claude,
            None,
            &screen,
            queue::now_ms() as i64 / 1000,
            &crate::usage::local_offset,
        );
        let snap = s.snapshot_session(&s.entries[&id].meta);
        assert!(snap.limit.is_some(), "expected usage limit on snapshot");
        assert!(snap.pending_switch.is_some());
    }

    // Newer immediate pick runs via blocked_state -> succeeds and clears the stale pending_switch!
    let reply =
        crate::sessions::switch_model(&registry, switch_req(&id, Some("haiku"), None)).unwrap();
    assert!(matches!(reply, Reply::Delivery { .. }));
    {
        let mut s = registry.lock().unwrap();
        assert!(
            s.entries[&id].delivery.next_switch.is_none(),
            "stale pending_switch must be cleared when a newer immediate pick succeeds"
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn claude_pending_switch_failure_surfaces_concrete_picker_reason() {
    let home = scratch("claude-fail-reason");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("claude.stdin");
    setup_fake_pty(&home, AgentKind::Claude, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Claude, Some("opus"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    crate::sessions::switch_model(&registry, switch_req(&id, Some("sonnet"), None)).unwrap();

    {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        s.delivery_pass().unwrap();
        assert!(s.entries[&id].switch.is_some());
        // Backdate picker send past 4s timeout so advance_switches fails with concrete picker timeout reason.
        s.entries
            .get_mut(&id)
            .unwrap()
            .switch
            .as_mut()
            .unwrap()
            .sent = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(6))
            .unwrap();
        s.advance_switches().unwrap();
        let ps = s
            .snapshot_session(&s.entries[&id].meta)
            .pending_switch
            .expect("failed switch must remain visible");
        assert_eq!(ps.state, "failed");
        assert_eq!(
            ps.error.as_deref(),
            Some("the picker did not show what was expected in time")
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_steer_slow_bumps_revision_once() {
    let home = scratch("acp-slow-rev");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let (id, _log) = start_fake_acp(&home, &project, &mut core, &[]);
    let gate = home.join("gate-slow-rev");

    core.send(
        "user",
        &id,
        format!("hold-deaf:{}", gate.display()),
        vec![],
        true,
    )
    .unwrap();
    let Reply::Delivery { send: steer_row } = core
        .steer_now("user", &id, "say:after-rev".into(), &[])
        .unwrap()
    else {
        panic!("expected Delivery");
    };
    core.tick().unwrap();
    let snap0 = core.snapshot_session(&core.entries[&id].meta);
    assert_eq!(
        snap0.send_waits.get(&steer_row.id).map(String::as_str),
        Some("stopping")
    );
    let rev0 = core.revision();

    // Backdate steer past STEER_SLOW (10s) and tick -> slow_told flips and increments Sessions::revision once.
    core.entries
        .get_mut(&id)
        .unwrap()
        .acp
        .as_mut()
        .unwrap()
        .backdate_steer(std::time::Duration::from_secs(12));
    core.tick().unwrap();
    let rev1 = core.revision();
    assert!(
        rev1 > rev0,
        "STEER_SLOW transition must increment Sessions::revision ({rev0} -> {rev1})"
    );
    let snap1 = core.snapshot_session(&core.entries[&id].meta);
    assert_eq!(
        snap1.send_waits.get(&steer_row.id).map(String::as_str),
        Some("stop_slow")
    );

    // Subsequent tick must NOT bump revision again.
    core.tick().unwrap();
    assert_eq!(
        core.revision(),
        rev1,
        "STEER_SLOW must bump revision once, not every tick"
    );

    fs::write(&gate, "go").unwrap();
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn codex_applying_switch_preserved_on_exited_session_while_job_active() {
    let home = scratch("codex-applying-exited-job");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let log = home.join("codex.stdin");
    setup_fake_pty(&home, AgentKind::Codex, &log);

    let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let id = {
        let mut s = registry.lock().unwrap();
        let id = start_pty(&mut s, &project, AgentKind::Codex, Some("gpt-5"));
        s.queue.acp_turn(&id, true).unwrap();
        id
    };
    crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-6-luna"), None)).unwrap();

    {
        let mut s = registry.lock().unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        next_switch::advance(&mut s);
        assert!(
            s.entries[&id]
                .delivery
                .next_switch
                .as_ref()
                .is_some_and(next_switch::NextSwitch::is_applying)
        );
        // Register the nonce in CODEX_JOBS and keep the guard alive while the old session exits.
        let jobs = next_switch::take_due_codex(&s);
        assert_eq!(jobs.len(), 1);
        let nonce = jobs[0].nonce;

        s.entries.get_mut(&id).unwrap().meta.state = SessionState::Exited;
        next_switch::advance(&mut s);
        assert!(
            s.entries[&id]
                .delivery
                .next_switch
                .as_ref()
                .is_some_and(next_switch::NextSwitch::is_applying),
            "advance() must preserve Applying Codex switch while its job nonce is active in CODEX_JOBS"
        );

        next_switch::finish_codex_job_err(&mut s, &id, nonce, "restart failed: boom".into());
        drop(jobs);

        let ps = s
            .snapshot_session(&s.entries[&id].meta)
            .pending_switch
            .expect("Failed switch must be recorded after finish_codex_job_err");
        assert_eq!(ps.state, "failed");
        assert_eq!(ps.error.as_deref(), Some("restart failed: boom"));
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn failed_switch_with_rest_since_does_not_keep_in_flight_hot() {
    let delivery = EntryDelivery {
        next_switch: Some(next_switch::NextSwitch {
            model: Some("sonnet".into()),
            effort: None,
            at_ms: 1,
            nonce: 99,
            rest_since: Some(std::time::Instant::now()),
            state: next_switch::SwitchState::Failed("boom".into()),
        }),
        ..Default::default()
    };
    assert!(!delivery.in_flight());
    assert!(!delivery.has_work());
}

/// OD28-01i R3 item 4: while a Codex seat's model switch waits or is applied, a hand-off that picks a model is
/// refused, as an ACP seat refuses it: its row would move to the replacement, which runs on another model.
#[test]
fn codex_handoff_pick_is_refused_while_a_switch_is_applied() {
    let home = scratch("codex-pick-switching");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_pty(&home, AgentKind::Claude, &home.join("claude.stdin"));
    setup_fake_pty(&home, AgentKind::Codex, &home.join("codex.stdin"));
    let mut core = Sessions::open(&home).unwrap();
    let from = start_pty(&mut core, &project, AgentKind::Claude, Some("opus"));
    let id = start_pty(&mut core, &project, AgentKind::Codex, Some("gpt-6-astra"));
    let conversation = store::new_id().unwrap();
    for key in [&id, &from] {
        core.entries.get_mut(key).unwrap().meta.conversation = Some(conversation.clone());
    }
    core.queue.acp_turn(&id, true).unwrap();
    let registry = std::sync::Mutex::new(core);
    crate::sessions::switch_model(&registry, switch_req(&id, Some("gpt-6-luna"), None)).unwrap();
    let hand_off = |pick| {
        handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Codex,
            None,
            "go on",
            pick,
        )
        .map(|_| ())
    };
    let queued = || registry.lock().unwrap().entries[&id].meta.send_queue.len();
    let refused = hand_off((Some("gpt-6-astra"), None))
        .err()
        .unwrap_or_default();
    assert!(refused.contains("still switching"), "queued: {refused}");
    {
        let mut core = registry.lock().unwrap();
        core.queue.acp_turn(&id, false).unwrap();
        core.delivery_pass().unwrap();
        let switch = core.entries[&id].delivery.next_switch.as_ref().unwrap();
        assert!(switch.is_applying());
    }
    for model in ["gpt-6-astra", "gpt-6-luna"] {
        let refused = hand_off((Some(model), None)).err().unwrap_or_default();
        assert!(refused.contains("still switching"), "{model}: {refused}");
    }
    assert_eq!(queued(), 0, "no row to move to the replacement");
    // No pick: the hand-off goes to whatever the seat runs on, as before.
    assert_eq!(hand_off((None, None)), Ok(()));
    assert_eq!(queued(), 1);
    end_handoff(registry, home);
}

/// While an idle Claude seat runs an immediate `/model` picker walk (`entry.switch.is_some()`, `next_switch.is_none()`),
/// a hand-off with a model pick is refused, while a hand-off with no pick still queues cleanly.
#[test]
fn claude_handoff_pick_is_refused_while_immediate_model_switch_runs() {
    let home = scratch("claude-pick-immediate-switch");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_pty(&home, AgentKind::Claude, &home.join("claude.stdin"));
    setup_fake_pty(&home, AgentKind::Codex, &home.join("codex.stdin"));
    let mut core = Sessions::open(&home).unwrap();
    let from = start_pty(&mut core, &project, AgentKind::Codex, Some("gpt-6-astra"));
    let id = start_pty(&mut core, &project, AgentKind::Claude, Some("sonnet"));
    // Nobody named a mode for this start, and a Codex without one gives work only to a session in Manual.
    in_full_access(&mut core, &[&from]);
    let conversation = store::new_id().unwrap();
    for key in [&id, &from] {
        core.entries.get_mut(key).unwrap().meta.conversation = Some(conversation.clone());
    }
    let registry = std::sync::Mutex::new(core);
    crate::sessions::switch_model(&registry, switch_req(&id, Some("opus"), None)).unwrap();
    {
        let core = registry.lock().unwrap();
        let entry = &core.entries[&id];
        assert!(
            entry.switch.is_some(),
            "immediate picker walk must be active"
        );
        assert!(
            entry.delivery.next_switch.is_none(),
            "idle Claude uses entry.switch, not next_switch"
        );
    }
    let hand_off = |pick| {
        handoff_send(
            &registry,
            None,
            &from,
            AgentKind::Claude,
            None,
            "go on",
            pick,
        )
        .map(|_| ())
    };
    let queued = || registry.lock().unwrap().entries[&id].meta.send_queue.len();
    let before = queued();
    for model in ["sonnet", "opus"] {
        let refused = hand_off((Some(model), None)).err().unwrap_or_default();
        assert!(
            refused.contains("is still switching, try again in a moment"),
            "{model}: {refused}"
        );
    }
    assert_eq!(queued(), before, "no handoff row queued while switching");
    assert_eq!(hand_off((None, None)), Ok(()));
    assert_eq!(queued(), before + 1);
    end_handoff(registry, home);
}
