//! Red-first and regression tests for `carry_over` on Codex and Claude-`fast` restarts (UX-MID-01 §5.4).
use super::*;
use crate::sessions::wake::Reached;
use std::os::unix::fs::PermissionsExt;

pub(super) fn approve_bin(home: &Path, kind: AgentKind, bin: &Path) {
    let check =
        crate::approval::command_check(home, kind, bin.display().to_string(), vec![], vec![])
            .unwrap();
    crate::approval::command_grant(home, kind, check.hash.as_deref().unwrap()).unwrap();
}

pub(super) fn setup_fake_agent(home: &Path, kind: AgentKind) -> PathBuf {
    let name = if kind == AgentKind::Codex {
        "codex"
    } else {
        "claude"
    };
    let bin = home.join("bin").join(name);
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let script = if kind == AgentKind::Codex {
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli 0.161.0'; exit 0; fi\nif [ \"$1\" = app-server ]; then exec '{}'; fi\nprintf '\\033[2J\\033[H\\342\\200\\272 \\r\\n\\r\\n  gpt-5 medium \\302\\267 ~/p\\r\\n'\nexec /bin/cat > /dev/null\n",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/codex-app-server"
            )
        )
    } else {
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'claude 2.1.326'; exit 0; fi\nprintf '\\033[2J\\033[H\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\r\\n\\342\\235\\257 \\r\\n\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\342\\224\\200\\r\\n  \\342\\226\\270\\342\\226\\270 accept edits on (shift+tab to cycle)\\r\\n'\nexec /bin/cat > /dev/null\n".into()
    };
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    approve_bin(home, kind, &bin);
    bin
}

pub(super) fn start_fake_session(
    core: &mut Sessions,
    project: &Path,
    kind: AgentKind,
    label: &str,
    model: Option<&str>,
    parent: Option<&str>,
) -> String {
    let launch = core.launch(StartSession {
        kind,
        project: project.to_path_buf(),
        worktree: false,
        label: label.into(),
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
    if kind == AgentKind::Claude {
        entry.launch = Some(vec![]);
        entry.meta.ran_mode = Some("accept edits".into());
    }
    if let Some(p) = parent {
        core.set_core_parent(&id, p);
    }
    let entry = core.entries.get_mut(&id).unwrap();
    // Draw an idle composer on the screen so switch_checks sees an empty input box.
    let prompt = if kind == AgentKind::Codex {
        "› \r\n\r\n  gpt-5 medium · /tmp\r\n"
    } else {
        "────────────────────────────────────────\r\n❯ \r\n────────────────────────────────────────\r\n  ▸▸ accept edits on (shift+tab to cycle)\r\n"
    };
    entry.observer.screen.feed(prompt.as_bytes());
    entry.observer.behind = false;
    entry.observer.unlisted = false;
    entry.observer.before_box = false;
    id
}

pub(super) fn switch_codex(
    registry: &std::sync::Mutex<Sessions>,
    id: &str,
    model: &str,
) -> Response {
    crate::sessions::switch_model(
        registry,
        Request::Session(SessionReq::SwitchModel {
            id: id.into(),
            model: Some(model.into()),
            effort: None,
            fast: None,
            ultracode: None,
        }),
    )
}

/// Codex 0.180.0 refuses to resume with `--add-dir`, so a switch that would pass one on is refused while the agent runs.
#[test]
fn codex_switch_with_an_own_add_dir_leaves_the_agent_running() {
    let own = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    for (n, typed, approved) in [
        (0, own(&["--add-dir", "/tmp/extra"]), vec![]),
        (1, own(&["--add-dir=/tmp/extra"]), vec![]),
        (2, vec![], own(&["--add-dir", "/tmp/extra"])),
    ] {
        let home = scratch(&format!("switch-add-dir-{n}"));
        let project = home.join("proj");
        fs::create_dir_all(&project).unwrap();
        let project = fs::canonicalize(&project).unwrap();
        let bin = setup_fake_agent(&home, AgentKind::Codex);
        let command = bin.display().to_string();
        let check =
            crate::approval::command_check(&home, AgentKind::Codex, command, approved, vec![])
                .unwrap();
        let hash = check.hash.as_deref().unwrap();
        crate::approval::command_grant(&home, AgentKind::Codex, hash).unwrap();
        let registry = std::sync::Mutex::new(Sessions::open(&home).unwrap());
        let id = {
            let mut core = registry.lock().unwrap();
            let model = Some("gpt-5");
            let id = start_fake_session(&mut core, &project, AgentKind::Codex, "cx", model, None);
            core.entries.get_mut(&id).unwrap().args = Some(typed);
            id
        };
        let refused = switch_codex(&registry, &id, "gpt-6-luna").unwrap_err();
        assert!(refused.contains("--add-dir"), "case {n}: {refused}");
        let mut core = registry.lock().unwrap();
        assert!(core.entries[&id].agent_live(), "case {n}");
        assert_eq!(core.entries.len(), 1, "case {n}");
        let pty = core.entries.get_mut(&id).unwrap().pty.as_mut().unwrap();
        assert!(pty.agent_running(), "case {n}");
        pty.stop().unwrap();
    }
}

#[test]
fn restart_carries_queue_in_order_with_same_ids() {
    let home = scratch("carry-queue");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);
    setup_fake_agent(&home, AgentKind::Claude);

    // Part 1: Codex model switch restart carries queued rows, order, ids, senders, and wake_keys.
    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (codex_id, row1, row2, child_id) = {
        let mut s = registry.lock().unwrap();
        let codex_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "cx",
            Some("gpt-5"),
            None,
        );
        let child_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "w1",
            Some("gpt-5"),
            Some(&codex_id),
        );
        let r1 = s
            .begin_send(
                "user",
                &codex_id,
                "first user prompt".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        let r2 = s
            .begin_send(
                &child_id,
                &codex_id,
                "worker w1 done".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        s.wake_rows.insert(r2.id.clone());
        s.entries
            .get_mut(&codex_id)
            .unwrap()
            .delivery
            .wake_keys
            .insert(r2.id.clone(), (child_id.clone(), Reached::Done, 1));
        (codex_id, r1, r2, child_id)
    };
    let reply = switch_codex(&registry, &codex_id, "gpt-6-luna").unwrap();
    let Reply::Started {
        session: new_codex, ..
    } = reply
    else {
        panic!("expected Started reply");
    };
    {
        let mut s = registry.lock().unwrap();
        let entry = &s.entries[&new_codex.id];
        let ids: Vec<(&str, &str, &str)> = entry
            .meta
            .send_queue
            .iter()
            .map(|r| (r.id.as_str(), r.sender.as_str(), r.content.as_str()))
            .collect();
        assert_eq!(
            ids,
            vec![
                (row1.id.as_str(), "user", "first user prompt"),
                (row2.id.as_str(), child_id.as_str(), "worker w1 done"),
            ]
        );
        assert_eq!(
            entry.delivery.wake_keys.get(&row2.id),
            Some(&(child_id.clone(), Reached::Done, 1))
        );

        // Part 2: Claude `fast` restart carries queued rows too, and refuses when a row is `attempting`.
        let claude_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Claude,
            "cl",
            Some("opus"),
            None,
        );
        s.queue.acp_turn(&claude_id, true).unwrap();
        s.queue.acp_turn(&claude_id, false).unwrap(); // completion_seq == 1
        let c1 = s
            .begin_send(
                "user",
                &claude_id,
                "claude q1".into(),
                vec![],
                true,
                "attempting",
            )
            .unwrap();
        let err = s
            .handle(Request::Session(SessionReq::SwitchModel {
                id: claude_id.clone(),
                model: None,
                effort: None,
                fast: Some(true),
                ultracode: None,
            }))
            .unwrap_err();
        assert!(
            err.contains("submitting") || err.contains("submitted") || err.contains("in flight"),
            "{err}"
        );
        // Retire attempting row, add two queued rows, then fast restart succeeds and carries them.
        s.finish_send(&claude_id, &c1.id, "delivered").unwrap();
        let hands = crate::hands::lease::for_home(&home);
        let hold = {
            let (app, now) = ("com.apple.TextEdit", crate::queue::now_ms());
            crate::hands::allowlist::AllowlistStore::with_lock(&home, |l| {
                l.allow(app, "APPLE", false, false, 1_000)
            })
            .unwrap();
            hands.set_kill_switch_ready(true);
            hands.grant(&claude_id, app, "APPLE", now).unwrap();
            hands.reserve_op(&claude_id, app, "APPLE", now).unwrap()
        };
        let cq1 = s
            .begin_send(
                "user",
                &claude_id,
                "claude row 1".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        let cq2 = s
            .begin_send(
                "user",
                &claude_id,
                "claude row 2".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        let fast_reply = s
            .handle(Request::Session(SessionReq::SwitchModel {
                id: claude_id.clone(),
                model: None,
                effort: None,
                fast: Some(true),
                ultracode: None,
            }))
            .unwrap();
        let Reply::Started {
            session: new_claude,
            ..
        } = fast_reply
        else {
            panic!("expected Started reply for Claude fast");
        };
        // The new agent is another session: nothing of the old one stands in its way in a Mac app.
        let now = crate::queue::now_ms();
        assert!(hands.list(Some(&claude_id), now).is_empty());
        assert_eq!(
            hands.held_by_other(&new_claude.id, "com.apple.TextEdit", now),
            None
        );
        hands.set_kill_switch_ready(true);
        assert!(hands.start_op(&hold, now).is_err(), "its held op is over");
        let c_ids: Vec<&str> = s.entries[&new_claude.id]
            .meta
            .send_queue
            .iter()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(c_ids, vec![cq1.id.as_str(), cq2.id.as_str()]);

        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn restarted_worker_still_wakes_its_lead_once() {
    let home = scratch("carry-worker-wakes");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (lead_id, worker_id) = {
        let mut s = registry.lock().unwrap();
        let lead_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "lead",
            Some("gpt-5"),
            None,
        );
        let worker_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "w1",
            Some("gpt-5"),
            Some(&lead_id),
        );
        // Keep lead busy so wakes sit visibly in its send_queue.
        s.queue.acp_turn(&lead_id, true).unwrap();
        // Worker finishes turn 1 and wakes lead once.
        s.queue.acp_turn(&worker_id, true).unwrap();
        s.queue.acp_turn(&worker_id, false).unwrap();
        s.wake_parents();
        assert_eq!(s.entries[&lead_id].meta.send_queue.len(), 1);
        // Simulate lead delivering turn 1's wake.
        let wake_id = s.entries[&lead_id].meta.send_queue[0].id.clone();
        s.finish_send(&lead_id, &wake_id, "delivered").unwrap();
        (lead_id, worker_id)
    };

    // Restart worker on a new model.
    let Reply::Started {
        session: new_worker,
        ..
    } = switch_codex(&registry, &worker_id, "gpt-6-luna").unwrap()
    else {
        panic!("expected Started");
    };
    {
        let mut s = registry.lock().unwrap();
        // Defect 2: grants.parents[new] == lead, old removed.
        assert_eq!(s.grants.parents.get(&new_worker.id), Some(&lead_id));
        assert!(!s.grants.parents.contains_key(&worker_id));
        // Defect 4: already-told turn 1 (carried completion_seq) must NOT wake lead a second time.
        s.wake_parents();
        assert!(
            s.entries[&lead_id].meta.send_queue.is_empty(),
            "turn 1 was told twice after worker restart"
        );
        // Next turn (turn 2) DOES wake lead once.
        s.queue.acp_turn(&new_worker.id, true).unwrap();
        s.queue.acp_turn(&new_worker.id, false).unwrap();
        s.wake_parents();
        assert_eq!(s.entries[&lead_id].meta.send_queue.len(), 1);
        assert_eq!(s.entries[&lead_id].meta.send_queue[0].sender, new_worker.id);
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn restarted_lead_is_woken_by_old_children_and_may_prompt_them() {
    let home = scratch("carry-lead-children");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (lead_id, live_child, ended_child) = {
        let mut s = registry.lock().unwrap();
        let lead_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "lead",
            Some("gpt-5"),
            None,
        );
        let live_child = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "live",
            Some("gpt-5"),
            Some(&lead_id),
        );
        let ended_child = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "ended",
            Some("gpt-5"),
            Some(&lead_id),
        );
        // Mark ended_child as Exited BEFORE wake_parents tells it.
        if let Some(pty) = s.entries.get_mut(&ended_child).unwrap().pty.as_mut() {
            let _ = pty.stop();
        }
        s.entries.get_mut(&ended_child).unwrap().pty = None;
        s.entries.get_mut(&ended_child).unwrap().meta.state = SessionState::Exited;
        (lead_id, live_child, ended_child)
    };

    let Reply::Started {
        session: new_lead, ..
    } = switch_codex(&registry, &lead_id, "gpt-6-luna").unwrap()
    else {
        panic!("expected Started");
    };
    {
        let mut s = registry.lock().unwrap();
        assert_eq!(s.grants.parents.get(&live_child), Some(&new_lead.id));
        assert_eq!(
            s.entries[&live_child].meta.parent.as_deref(),
            Some(new_lead.id.as_str())
        );
        assert_eq!(s.grants.parents.get(&ended_child), Some(&new_lead.id));
        assert_eq!(
            s.entries[&ended_child].meta.parent.as_deref(),
            Some(new_lead.id.as_str())
        );
        // Parent right (even under remote ownership rule) holds for the restarted lead.
        let caller = crate::grants::Caller {
            id: new_lead.id.clone(),
            project: project.clone(),
        };
        assert!(
            s.grants
                .owns_as(true, &caller, &s.entries[&live_child].meta)
        );
        // Make new_lead busy so wakes queue visibly, then finish live_child and wake_parents.
        s.queue.acp_turn(&new_lead.id, true).unwrap();
        s.queue.acp_turn(&live_child, true).unwrap();
        s.queue.acp_turn(&live_child, false).unwrap();
        s.wake_parents();
        let senders: std::collections::BTreeSet<String> = s.entries[&new_lead.id]
            .meta
            .send_queue
            .iter()
            .map(|r| r.sender.clone())
            .collect();
        assert!(
            senders.contains(&live_child),
            "live child did not wake restarted lead: {senders:?}"
        );
        assert!(
            senders.contains(&ended_child),
            "ended child did not wake restarted lead: {senders:?}"
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn worker_restart_keeps_its_queued_wake_on_the_lead() {
    let home = scratch("carry-queued-wake");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (lead_id, worker_id, wake_send_id) = {
        let mut s = registry.lock().unwrap();
        let lead_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "lead",
            Some("gpt-5"),
            None,
        );
        let worker_id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Codex,
            "w1",
            Some("gpt-5"),
            Some(&lead_id),
        );
        s.queue.acp_turn(&lead_id, true).unwrap();
        s.queue.acp_turn(&worker_id, true).unwrap();
        s.queue.acp_turn(&worker_id, false).unwrap();
        s.wake_parents();
        assert_eq!(s.entries[&lead_id].meta.send_queue.len(), 1);
        let wake_send_id = s.entries[&lead_id].meta.send_queue[0].id.clone();
        (lead_id, worker_id, wake_send_id)
    };

    let Reply::Started {
        session: new_worker,
        ..
    } = switch_codex(&registry, &worker_id, "gpt-6-luna").unwrap()
    else {
        panic!("expected Started");
    };
    {
        let mut s = registry.lock().unwrap();
        // Defect 5: wake_parents() must NOT cancel the queued wake row on lead via wake_gone.
        s.wake_parents();
        assert_eq!(
            s.entries[&lead_id].meta.send_queue.len(),
            1,
            "queued wake on lead was wrongly canceled after worker restart"
        );
        let row = &s.entries[&lead_id].meta.send_queue[0];
        assert_eq!(row.id, wake_send_id);
        assert_eq!(row.sender, new_worker.id);
        assert_eq!(
            s.entries[&lead_id]
                .delivery
                .wake_keys
                .get(&wake_send_id)
                .map(|(c, _, _)| c.as_str()),
            Some(new_worker.id.as_str())
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn failed_restart_returns_queued_words() {
    let home = scratch("carry-failed-restart");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let _bin = setup_fake_agent(&home, AgentKind::Claude);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (claude_id, row_id) = {
        let mut s = registry.lock().unwrap();
        let id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Claude,
            "cl",
            Some("opus"),
            None,
        );
        s.queue.acp_turn(&id, true).unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        let row = s
            .begin_send(
                "user",
                &id,
                "keep these words".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        (id, row.id)
    };
    // Replace `home/artifacts` with a regular file before `switch_model`: `start_checks` passes, `pty.stop()`
    // and `save()` succeed, and `start_with_parent` deterministically fails in `store::private_dir(&artifacts)`.
    let artifacts = home.join("artifacts");
    let _ = fs::remove_dir_all(&artifacts);
    fs::write(&artifacts, "block-restart").unwrap();
    let err = crate::sessions::switch_model(
        &registry,
        Request::Session(SessionReq::SwitchModel {
            id: claude_id.clone(),
            model: Some("opus".into()),
            effort: None,
            fast: Some(true),
            ultracode: None,
        }),
    )
    .unwrap_err();
    assert!(err.contains("stopped and did not restart"), "{err}");
    {
        let mut s = registry.lock().unwrap();
        let entry = &s.entries[&claude_id];
        assert_eq!(entry.meta.state, SessionState::Exited);
        assert!(
            entry.meta.send_queue.is_empty(),
            "queued rows should be canceled"
        );
        assert!(
            entry
                .meta
                .send_log
                .iter()
                .any(|r| r.id == row_id && r.status == "canceled"),
            "expected row {row_id} canceled in send_log: {:?}",
            entry.meta.send_log
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn failed_restart_caps_send_log_and_prunes_widget_hashes() {
    let home = scratch("carry-failed-caplog");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    let _bin = setup_fake_agent(&home, AgentKind::Claude);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (claude_id, row_id) = {
        let mut s = registry.lock().unwrap();
        let id = start_fake_session(
            &mut s,
            &project,
            AgentKind::Claude,
            "cl",
            Some("opus"),
            None,
        );
        s.queue.acp_turn(&id, true).unwrap();
        s.queue.acp_turn(&id, false).unwrap();
        // Pre-fill send_log to SEND_LOG_LIMIT (256).
        let log = &mut s.entries.get_mut(&id).unwrap().meta.send_log;
        for i in 0..crate::delivery::SEND_LOG_LIMIT {
            log.push(crate::delivery::Send {
                id: format!("hist-{i}"),
                sender: "user".into(),
                at: i as u64,
                content: format!("msg {i}"),
                keys: vec![],
                submit: true,
                status: "delivered".into(),
                completion_seq: 0,
                last_activity: 0,
                settle: None,
                remote: None,
                replaced: None,
            });
        }
        assert_eq!(
            s.entries[&id].meta.send_log.len(),
            crate::delivery::SEND_LOG_LIMIT
        );
        let row = s
            .begin_send("user", &id, "overflow row".into(), vec![], true, "queued")
            .unwrap();
        s.send_meta
            .widget_hashes
            .insert(row.id.clone(), "hash-123".into());
        (id, row.id)
    };
    let artifacts = home.join("artifacts");
    let _ = fs::remove_dir_all(&artifacts);
    fs::write(&artifacts, "block-restart").unwrap();
    let err = crate::sessions::switch_model(
        &registry,
        Request::Session(SessionReq::SwitchModel {
            id: claude_id.clone(),
            model: Some("opus".into()),
            effort: None,
            fast: Some(true),
            ultracode: None,
        }),
    )
    .unwrap_err();
    assert!(err.contains("stopped and did not restart"), "{err}");
    {
        let mut s = registry.lock().unwrap();
        let entry = &s.entries[&claude_id];
        assert!(
            entry.meta.send_log.len() <= crate::delivery::SEND_LOG_LIMIT,
            "send_log exceeded SEND_LOG_LIMIT: {}",
            entry.meta.send_log.len()
        );
        assert!(
            entry
                .meta
                .send_log
                .iter()
                .any(|r| r.id == row_id && r.status == "canceled"),
            "canceled row missing from capped send_log"
        );
        assert!(
            !s.send_meta.widget_hashes.contains_key(&row_id),
            "widget_hashes still holds retired send_id {row_id}"
        );
        let _ = s.handle(Request::Stop);
    }
    // Remove blocking artifacts file and prove Sessions::open reloads sessions.json cleanly without "send log limit exceeded".
    let _ = fs::remove_file(&artifacts);
    let reopened =
        Sessions::open(&home).expect("Sessions::open must reload cleanly after restore_canceled");
    assert!(reopened.entries.contains_key(&claude_id));
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn remote_lead_retains_worktree_grant_and_delivers_carried_send_after_codex_restart() {
    let home = scratch("carry-remote-worktree");
    let lead_project = home.join("lead-proj");
    let worktree_dir = home.join("worker-wt");
    fs::create_dir_all(&lead_project).unwrap();
    fs::create_dir_all(&worktree_dir).unwrap();
    let lead_project = fs::canonicalize(&lead_project).unwrap();
    let worktree_dir = fs::canonicalize(&worktree_dir).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);

    let core = Sessions::open(&home).unwrap();
    let registry = std::sync::Mutex::new(core);
    let (lead_id, worker_id, send_id) = {
        let mut s = registry.lock().unwrap();
        let lead_id = start_fake_session(
            &mut s,
            &lead_project,
            AgentKind::Codex,
            "remote-lead",
            Some("gpt-5"),
            None,
        );
        let worker_id = start_fake_session(
            &mut s,
            &worktree_dir,
            AgentKind::Codex,
            "wt-worker",
            Some("gpt-5"),
            Some(&lead_id),
        );
        s.grants.remote.insert(lead_id.clone());
        s.grants
            .worktrees
            .insert(worker_id.clone(), worktree_dir.clone());
        let row = s
            .begin_send(
                &lead_id,
                &worker_id,
                "from remote lead".into(),
                vec![],
                true,
                "queued",
            )
            .unwrap();
        assert_eq!(row.remote, Some(true));
        (lead_id, worker_id, row.id)
    };

    let Reply::Started {
        session: new_worker,
        ..
    } = switch_codex(&registry, &worker_id, "gpt-6-luna").unwrap()
    else {
        panic!("expected Started");
    };
    {
        let mut s = registry.lock().unwrap();
        assert_eq!(
            s.grants.worktrees.get(&new_worker.id),
            Some(&worktree_dir),
            "grants.worktrees[new] must carry over from old worker"
        );
        assert!(
            !s.grants.worktrees.contains_key(&worker_id),
            "grants.worktrees[old] must be removed"
        );
        let caller = crate::grants::Caller {
            id: lead_id.clone(),
            project: lead_project.clone(),
        };
        assert!(
            s.grants
                .owns_as(true, &caller, &s.entries[&new_worker.id].meta),
            "remote lead must still own restarted worktree worker"
        );
        // Feed an idle composer screen on new_worker and run delivery_pass: carried row must NOT be canceled by send_refused.
        let entry = s.entries.get_mut(&new_worker.id).unwrap();
        entry
            .observer
            .screen
            .feed(b"\x1b[2J\x1b[H\xe2\x80\xba \r\n\r\n  gpt-6-luna medium \xc2\xb7 /tmp\r\n");
        entry.observer.behind = false;
        entry.observer.unlisted = false;
        entry.observer.before_box = false;
        s.delivery_pass().unwrap();
        let entry = &s.entries[&new_worker.id];
        assert!(
            !entry
                .meta
                .send_log
                .iter()
                .any(|r| r.id == send_id && r.status == "canceled"),
            "carried remote-lead send must NOT be canceled by send_refused: log={:?}",
            entry.meta.send_log
        );
        assert!(
            entry
                .meta
                .send_queue
                .iter()
                .any(|r| r.id == send_id && r.status == "attempting")
                || entry
                    .meta
                    .send_log
                    .iter()
                    .any(|r| r.id == send_id && r.status == "delivered"),
            "carried remote-lead send should be attempting or delivered: queue={:?} log={:?}",
            entry.meta.send_queue,
            entry.meta.send_log
        );
        let _ = s.handle(Request::Stop);
    }
    let _ = fs::remove_dir_all(&home);
}

/// A model switch replaces the run of a worker that a Lead on another Mac started: the old run's row goes with it, so
/// a restart of this core has nothing to give the Lead back.
#[test]
fn a_switched_worker_s_old_run_does_not_come_back_to_its_forwarded_lead() {
    let home = scratch("carry-forwarded");
    let project = home.join("proj");
    fs::create_dir_all(&project).unwrap();
    let project = fs::canonicalize(&project).unwrap();
    setup_fake_agent(&home, AgentKind::Codex);
    let lead = crate::grants::Caller {
        id: crate::machines::forwarded_caller_id("12345678-1234-1234-1234-1234567890ab", "lead"),
        project: project.clone(),
    };
    let reaches = |s: &mut Sessions, id: &str| {
        let get = SessionReq::AgentGet { id: id.into() };
        s.check_remote_agent(&lead, &get.into()).is_ok()
    };
    let mut core = Sessions::open(&home).unwrap();
    let [kept, switched] = ["kept", "switched"].map(|label| {
        let model = Some("gpt-5");
        let kind = AgentKind::Codex;
        let id = start_fake_session(&mut core, &project, kind, label, model, Some(&lead.id));
        core.entries.get_mut(&id).unwrap().meta.remote_worker = true;
        assert!(reaches(&mut core, &id));
        id
    });
    let registry = std::sync::Mutex::new(core);
    let reply = switch_codex(&registry, &switched, "gpt-6-luna");
    let mut core = registry.into_inner().unwrap();
    core.handle(Request::Stop).unwrap();
    drop(core);
    assert!(matches!(reply, Ok(Reply::Started { .. })), "{reply:?}");
    let mut core = Sessions::open(&home).unwrap();
    assert!(!core.entries.contains_key(&switched), "the old row is gone");
    assert!(!core.grants.parents.contains_key(&switched));
    assert!(!reaches(&mut core, &switched));
    assert!(reaches(&mut core, &kept), "the other worker comes back");
    drop(core);
    let _ = fs::remove_dir_all(&home);
}
