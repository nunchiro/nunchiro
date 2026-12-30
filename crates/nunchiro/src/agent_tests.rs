use super::*;

fn fixture_session(id: &str, label: &str, state: &str) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "kind": "claude",
        "project": "/p",
        "cwd": "/p",
        "label": label,
        "state": state,
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "attention": {
            "completion_seq": 0,
            "working": false,
            "waiting": false,
            "stale": false,
            "failed": false,
            "last_activity": 0,
            "background": 0
        },
        "pending": []
    }))
    .expect("session fixture")
}

/// The skills of a role stay on this Mac and go with a seat: a start on another one or without an item says so.
#[test]
fn a_worker_without_the_skills_of_its_role_is_told() {
    let started = |machine: Option<&str>| {
        let mut session = fixture_session("s1", "Builder · tax", "running");
        session.machine = machine.map(Into::into);
        Reply::Started {
            session,
            placed: None,
        }
    };
    let (here, there) = (started(None), started(Some("studio")));
    let skills = Some(("Builder".to_string(), 2));
    assert_eq!(role_skills_note(&here, &skills, true), None, "this Mac");
    assert_eq!(
        role_skills_note(&here, &skills, false).as_deref(),
        Some(
            "role Builder has 2 skills; without --item this worker has no seat in the role and none of them"
        )
    );
    assert_eq!(
        role_skills_note(&there, &skills, true).as_deref(),
        Some("role Builder has 2 skills; they do not go to studio, this worker has none of them")
    );
    assert_eq!(
        role_skills_note(&there, &Some(("Builder".into(), 0)), true),
        None
    );
    assert_eq!(role_skills_note(&there, &None, true), None);
}

#[test]
fn parse_start_m2_accepts_auto_and_needs() {
    let parsed = parse_start_m2(&[
        "--kind",
        "shell",
        "--project",
        "/tmp",
        "--machine",
        "auto",
        "--needs",
        "os:macos,label:gpu",
        "--",
        "/bin/cat",
    ])
    .unwrap();
    assert_eq!(parsed.machine.as_deref(), Some("auto"));
    assert_eq!(parsed.needs, vec!["os:macos", "label:gpu"]);
}

fn sample_session(label: &str) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": "s1",
        "kind": "claude",
        "project": "/p",
        "cwd": "/p",
        "label": label,
        "state": "running",
        "agent_session_id": null,
        "agent_version": null,
        "untested": false,
        "pid": null,
        "attention": {
            "completion_seq": 0,
            "working": false,
            "waiting": false,
            "stale": false,
            "failed": false,
            "last_activity": 0,
            "background": 0
        },
        "pending": []
    }))
    .expect("session meta")
}

#[test]
fn start_prompt_refusal_preserves_codes_and_formats_empty_label() {
    let s = sample_session("one");

    let bare = format_start_prompt_refusal(&s, "agent_blocked");
    assert_eq!(
        bare,
        "agent_blocked: started session s1 (one), but its prompt was refused: agent_blocked"
    );
    assert_eq!(
        CoreRefusalCode::parse(&bare),
        Some(CoreRefusalCode::AgentBlocked)
    );
    assert_eq!(
        WireRefusalCode::parse(&bare).map(|c| c.as_str().to_string()),
        Some("agent_blocked".into())
    );

    let prefixed = format_start_prompt_refusal(
        &s,
        "agent_blocked: a question is on the screen; answer it first",
    );
    assert_eq!(
        prefixed,
        "agent_blocked: started session s1 (one), but its prompt was refused: a question is on the screen; answer it first"
    );
    assert_eq!(
        CoreRefusalCode::parse(&prefixed),
        Some(CoreRefusalCode::AgentBlocked)
    );

    let legacy = format_start_prompt_refusal(&s, "screen not current, try again");
    assert_eq!(
        legacy,
        "screen_not_current: started session s1 (one), but its prompt was refused: screen not current, try again"
    );
    assert_eq!(
        CoreRefusalCode::parse(&legacy),
        Some(CoreRefusalCode::ScreenNotCurrent)
    );

    let remote = format_start_prompt_refusal(&s, "offline: peer unreachable");
    assert_eq!(
        remote,
        "offline: started session s1 (one), but its prompt was refused: peer unreachable"
    );
    assert_eq!(
        WireRefusalCode::parse(&remote).map(|c| c.as_str().to_string()),
        Some("offline".into())
    );

    let uncoded = format_start_prompt_refusal(&s, "invalid send text");
    assert_eq!(
        uncoded,
        "started session s1 (one), but its prompt was refused: invalid send text"
    );
    assert_eq!(WireRefusalCode::parse(&uncoded), None);

    let blank = sample_session("   ");
    assert_eq!(
        format_start_prompt_refusal(&blank, "invalid send text"),
        "started session s1, but its prompt was refused: invalid send text"
    );
    assert_eq!(
        format_start_prompt_refusal(&blank, "agent_blocked: dialog open"),
        "agent_blocked: started session s1, but its prompt was refused: dialog open"
    );
}

#[test]
fn resolve_matches_exact_id_and_exact_label() {
    let a = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "alpha", "running");
    let b = fixture_session("b2c3d4e5-2222-4000-8000-000000000002", "beta", "running");
    let got_id = resolve_in_snapshot(vec![a.clone(), b.clone()], &a.id).unwrap();
    assert_eq!(got_id.id, a.id);
    let got_label = resolve_in_snapshot(vec![a, b.clone()], "beta").unwrap();
    assert_eq!(got_label.id, b.id);
}

#[test]
fn resolve_matches_unique_hex_prefix_with_min_six_chars_and_case_folding() {
    let a = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "alpha", "running");
    let b = fixture_session("b2c3d4e5-2222-4000-8000-000000000002", "beta", "running");
    for query in ["a1b2c3", "a1b2c3d4", "a1b2c3d4-11", "A1B2C3D4"] {
        let got = resolve_in_snapshot(vec![a.clone(), b.clone()], query).unwrap();
        assert_eq!(got.id, a.id, "query={query}");
    }
}

#[test]
fn resolve_rejects_short_and_non_hex_prefixes() {
    let a = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "alpha", "running");
    for query in ["a1b2c", "a1b2", "a1b2c3g", "------", "alpha1", "zzzzzz"] {
        assert_eq!(
            resolve_in_snapshot(vec![a.clone()], query).unwrap_err(),
            ResolveMiss::NotFound,
            "query={query}"
        );
    }
    assert!(!NOT_FOUND.contains("grants"), "{NOT_FOUND}");
}

#[test]
fn resolve_refuses_ambiguous_prefix_with_candidate_short_ids_and_labels() {
    let a = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "alpha", "running");
    let b = fixture_session("a1b2c3d4-2222-4000-8000-000000000002", "beta", "closed");
    let err = resolve_in_snapshot(vec![a, b], "a1b2c3d4").unwrap_err();
    let ResolveMiss::Ambiguous(msg) = err else {
        panic!("expected Ambiguous, got {err:?}");
    };
    assert!(msg.contains("ambiguous agent id prefix"), "{msg}");
    assert!(msg.contains("a1b2c3d4-111 (alpha)"), "{msg}");
    assert!(msg.contains("a1b2c3d4-222 (beta)"), "{msg}");
}

#[test]
fn resolve_refuses_label_vs_prefix_collision_and_allows_self_match() {
    let by_prefix = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "worker", "running");
    let by_label = fixture_session(
        "deadbeef-2222-4000-8000-000000000002",
        "a1b2c3d4",
        "running",
    );
    let err =
        resolve_in_snapshot(vec![by_prefix.clone(), by_label.clone()], "a1b2c3d4").unwrap_err();
    let ResolveMiss::Ambiguous(msg) = err else {
        panic!("expected Ambiguous collision, got {err:?}");
    };
    assert!(msg.contains("both label and id prefix"), "{msg}");
    assert!(msg.contains("a1b2c3d4 (worker)"), "{msg}");
    assert!(msg.contains("deadbeef (a1b2c3d4)"), "{msg}");

    // A single session whose label equals its own id prefix resolves unambiguously to itself.
    let self_named = fixture_session(
        "a1b2c3d4-1111-4000-8000-000000000001",
        "a1b2c3d4",
        "running",
    );
    let got = resolve_in_snapshot(vec![self_named.clone()], "a1b2c3d4").unwrap();
    assert_eq!(got.id, self_named.id);
}

#[test]
fn resolve_prefers_running_session_for_duplicate_label_and_refuses_two_running() {
    let ended = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "twin", "closed");
    let live1 = fixture_session("b2c3d4e5-2222-4000-8000-000000000002", "twin", "running");
    let live2 = fixture_session("c3d4e5f6-3333-4000-8000-000000000003", "twin", "running");
    let got = resolve_in_snapshot(vec![ended, live1.clone()], "twin").unwrap();
    assert_eq!(got.id, live1.id);

    let err = resolve_in_snapshot(vec![live1, live2], "twin").unwrap_err();
    let ResolveMiss::Ambiguous(msg) = err else {
        panic!("expected Ambiguous label, got {err:?}");
    };
    assert!(msg.contains("ambiguous agent label"), "{msg}");
    assert!(msg.contains("b2c3d4e5 (twin)"), "{msg}");
    assert!(msg.contains("c3d4e5f6 (twin)"), "{msg}");
}

#[test]
fn sanitize_label_and_ambiguity_error_strip_controls_and_hidden_chars() {
    let dirty = "bad\x1b[31m\u{9b}2J\u{202E}name\u{200B}";
    assert_eq!(sanitize_label(dirty), "bad[31m2Jname");

    let a = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", dirty, "running");
    let b = fixture_session("b2c3d4e5-2222-4000-8000-000000000002", dirty, "running");
    let err = resolve_in_snapshot(vec![a, b], dirty).unwrap_err();
    let ResolveMiss::Ambiguous(msg) = err else {
        panic!("expected Ambiguous label, got {err:?}");
    };
    for forbidden in ['\x1b', '\u{9b}', '\u{202E}', '\u{200B}'] {
        assert!(!msg.contains(forbidden), "leaked {forbidden:?} in {msg:?}");
    }
    assert!(
        msg.contains("ambiguous agent label \"bad[31m2Jname\""),
        "{msg}"
    );
    assert!(msg.contains("a1b2c3d4 (bad[31m2Jname)"), "{msg}");
    assert!(msg.contains("b2c3d4e5 (bad[31m2Jname)"), "{msg}");
}

#[test]
fn queued_notice_and_delivery_json_state_active_turn_and_exact_cancel_command() {
    let mut s = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "worker", "running");
    s.attention.working = true;
    let send = nunchiro_core::delivery::Send {
        id: "send-42".into(),
        sender: "user".into(),
        at: 1,
        completion_seq: 0,
        last_activity: 0,
        content: "follow up".into(),
        keys: vec![],
        submit: true,
        status: "queued".into(),
        settle: None,
        remote: None,
        replaced: None,
    };

    let notice = queued_notice(&s, &send.id, None);
    assert!(notice.contains("waiting behind an active turn"), "{notice}");
    assert!(notice.contains("not yet delivered"), "{notice}");
    assert!(
        notice.contains("nunchiro agent cancel a1b2c3d4-1111-4000-8000-000000000001 send-42"),
        "{notice}"
    );

    let json = queued_delivery_value(&s, &send, None).unwrap();
    assert_eq!(json["type"], "delivery");
    assert_eq!(json["send"]["id"], "send-42");
    assert_eq!(json["send"]["status"], "queued");
    assert_eq!(json["note"], notice);
    assert_eq!(
        json["cancel_command"],
        "nunchiro agent cancel a1b2c3d4-1111-4000-8000-000000000001 send-42"
    );

    let remote_notice = queued_notice(&s, &send.id, Some("macbook"));
    assert!(
        remote_notice.contains(
            "nunchiro --machine macbook agent cancel a1b2c3d4-1111-4000-8000-000000000001 send-42"
        ),
        "{remote_notice}"
    );
}

fn fixture_send(id: &str, status: &str) -> nunchiro_core::delivery::Send {
    nunchiro_core::delivery::Send {
        id: id.into(),
        sender: "user".into(),
        at: 1,
        completion_seq: 0,
        last_activity: 0,
        content: "follow up".into(),
        keys: vec![],
        submit: true,
        status: status.into(),
        settle: None,
        remote: None,
        replaced: None,
    }
}

#[test]
fn agent_list_and_get_omit_sent_text_but_keep_the_queue() {
    let mut session = fixture_session("a1b2c3d4-1111-4000-8000-000000000001", "worker", "running");
    let mut sent = fixture_send("sent", "delivered");
    sent.replaced = Some(nunchiro_core::delivery::Replaced {
        plugin: "review".into(),
        original: "before replacement".into(),
    });
    session.send_log.push(sent);
    let mut waiting = fixture_send("next", "queued");
    waiting.content = "still waiting".into();
    session.send_log.push(waiting.clone());
    session.send_queue.push(waiting);

    let json = record(&session).unwrap();
    let log = json["send_log"].as_array().unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0]["id"], "sent");
    assert_eq!(log[0]["status"], "delivered");
    assert_eq!(log[0]["replaced"]["plugin"], "review");
    assert!(log[0]["replaced"].get("original").is_none());
    assert!(log.iter().all(|row| row.get("content").is_none()));
    assert_eq!(json["send_queue"][0]["content"], "still waiting");
    assert_eq!(session.send_log[0].content, "follow up");
}

fn fixture_pending(session_id: &str, kind: &str) -> nunchiro_core::queue::Decision {
    serde_json::from_value(serde_json::json!({
        "id": "dec-1",
        "session_id": session_id,
        "scope": "session",
        "kind": kind,
        "text": "Allow command?",
        "choices": [],
        "sources": [],
        "observed_at": 1,
        "actionable": true,
        "reconciled": false,
        "hook_event_id": null
    }))
    .expect("pending fixture")
}

#[test]
fn queued_notice_distinguishes_blocked_and_non_working_states() {
    let id = "a1b2c3d4-1111-4000-8000-000000000001";
    let expected_cancel = format!("nunchiro agent cancel {id} send-7");

    // Blocked on a pending permission or question -> blocked wording.
    for kind in ["permission", "question"] {
        let mut blocked = fixture_session(id, "worker", "running");
        blocked.pending.push(fixture_pending(id, kind));
        assert_eq!(status(&blocked), "blocked");
        let notice = queued_notice(&blocked, "send-7", None);
        assert!(
            notice.contains("queued: prompt is waiting while agent is blocked (not yet delivered)")
                && notice.contains(&expected_cancel)
                && !notice.contains("behind an active turn"),
            "kind={kind}: {notice}"
        );
        let json = queued_delivery_value(&blocked, &fixture_send("send-7", "queued"), None)
            .expect("queued json");
        assert_eq!(json["note"], notice);
        assert_eq!(json["cancel_command"], expected_cancel);
    }

    // Non-working, non-blocked states (idle startup, done, exited) -> neutral wording, never "behind an active turn".
    let idle = fixture_session(id, "worker", "running");
    assert_eq!(status(&idle), "idle");
    let mut done = fixture_session(id, "worker", "running");
    done.completion_seq = 2;
    assert_eq!(status(&done), "done");
    let exited = fixture_session(id, "worker", "closed");
    assert_eq!(status(&exited), "exited");
    for s in [&idle, &done, &exited] {
        let notice = queued_notice(s, "send-7", None);
        assert!(
            notice.contains(
                "queued: prompt is waiting until the agent is ready for input (not yet delivered)"
            ) && notice.contains(&expected_cancel)
                && !notice.contains("behind an active turn")
                && !notice.contains("while agent is blocked"),
            "status={}: {notice}",
            status(s)
        );
        let json =
            queued_delivery_value(s, &fixture_send("send-7", "queued"), None).expect("queued json");
        assert_eq!(json["note"], notice);
        assert_eq!(json["cancel_command"], expected_cancel);
    }
}

#[test]
fn fresh_queued_delivery_skips_stale_notice_when_already_delivered() {
    let id = "a1b2c3d4-1111-4000-8000-000000000001";
    let queued = fixture_send("send-9", "queued");

    let mut delivered_session = fixture_session(id, "worker", "running");
    delivered_session.attention.working = true;
    delivered_session
        .send_log
        .push(fixture_send("send-9", "delivered"));

    let (notice, value) = fresh_queued_delivery(&delivered_session, &queued, None).unwrap();
    assert!(notice.is_none(), "stale notice emitted: {notice:?}");
    assert_eq!(value["type"], "delivery");
    assert_eq!(value["send"]["id"], "send-9");
    assert_eq!(value["send"]["status"], "delivered");
    assert!(value.get("note").is_none(), "{value}");
    assert!(value.get("cancel_command").is_none(), "{value}");

    let mut still_queued = fixture_session(id, "worker", "running");
    still_queued.attention.working = true;
    still_queued.send_queue.push(queued.clone());
    let (notice, value) = fresh_queued_delivery(&still_queued, &queued, None).unwrap();
    assert!(
        notice
            .as_deref()
            .is_some_and(|n| n.contains("waiting behind an active turn")),
        "{notice:?}"
    );
    assert_eq!(value["send"]["status"], "queued");
    assert_eq!(
        value["cancel_command"],
        format!("nunchiro agent cancel {id} send-9")
    );
}

#[test]
fn wait_own_local_child_excludes_shell_parent_teammate_other_parent_and_remote() {
    let done = vec!["done".to_string()];
    let working = vec!["working".to_string()];
    let mut child = fixture_session("s1", "one", "running");
    child.parent = Some("lead-1".into());

    // Own local child of an agent parent -> true.
    assert!(wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Claude),
        &child,
        &done
    ));

    // Shell parent -> false (wake.rs never wakes a Shell parent).
    assert!(!wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Shell),
        &child,
        &done
    ));

    // Bot/teammate seat -> false (wake.rs suppresses first-turn wakes for teammates).
    let mut mate = child.clone();
    mate.teammate = Some("bot-1".into());
    assert!(!wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Claude),
        &mate,
        &done
    ));

    // Another session's child -> false.
    assert!(!wait_own_local_child(
        true,
        Some("other-lead"),
        Some(AgentKind::Claude),
        &child,
        &done
    ));

    // Remote child -> false.
    let mut remote = child.clone();
    remote.machine = Some("studio".into());
    assert!(!wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Claude),
        &remote,
        &done
    ));
    let mut remote_flag = child.clone();
    remote_flag.remote_worker = true;
    assert!(!wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Claude),
        &remote_flag,
        &done
    ));

    // --until working -> false.
    assert!(!wait_own_local_child(
        true,
        Some("lead-1"),
        Some(AgentKind::Claude),
        &child,
        &working
    ));
}

#[test]
fn orchestration_guide_start_commands_parse_cleanly() {
    let parse_agent_start_tail = |tail: &[&str]| -> Result<AgentKind, String> {
        let m2 = parse_start_m2(tail)?;
        let mut session_args = vec![
            "session".to_string(),
            "start".to_string(),
            "--label".to_string(),
            "worker-1".to_string(),
        ];
        session_args.extend(m2.tail.iter().cloned());
        match super::super::parse(&session_args)? {
            Request::Session(SessionReq::Start { session, .. }) => Ok(session.kind),
            _ => Err("no start".into()),
        }
    };

    for flag in ["--parent", "--after"] {
        parse_agent_start_tail(&[flag, "item-1"]).unwrap();
        assert_eq!(
            parse_agent_start_tail(&[flag]).unwrap_err(),
            format!("missing value for {flag}")
        );
    }
    assert!(
        parse_agent_start_tail(&["--unknown", "item-1"])
            .unwrap_err()
            .contains("unknown option")
    );

    let guide = include_str!("../guides/orchestration/guide.md");
    let section = guide
        .split("## Start and track work")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("guide has '## Start and track work'");
    let step2 = section
        .split("\n2. ")
        .nth(1)
        .and_then(|s| s.split("\n3. ").next())
        .expect("section has step 2");

    let spans: Vec<&str> = step2.split('`').skip(1).step_by(2).collect();

    // 1) Every `nunchiro agent start ...` command shown in step 2 must parse cleanly.
    let agent_start_cmds: Vec<&str> = spans
        .iter()
        .copied()
        .filter(|s| s.starts_with("nunchiro agent start "))
        .collect();
    assert!(
        !agent_start_cmds.is_empty(),
        "step 2 must show at least one `nunchiro agent start` command"
    );
    for cmd in agent_start_cmds {
        let tokens: Vec<&str> = cmd.split_whitespace().collect();
        assert!(tokens.len() >= 4, "short agent start command: {cmd}");
        let tail = &tokens[4..];
        let kind = parse_agent_start_tail(tail)
            .unwrap_or_else(|e| panic!("guide command `{cmd}` failed to parse: {e}"));
        assert_ne!(kind, AgentKind::Shell, "the worker is an agent: {cmd}");
    }
    // The kind of the command wins over the one of a preset.
    assert!(step2.contains("With `--preset <name>`, leave out `--kind claude`."));

    // 2) Every `--flag` recommended on the `Add ...` line for `agent start` must parse cleanly.
    let add_line = step2
        .lines()
        .find(|l| l.trim_start().starts_with("Add "))
        .expect("step 2 has an `Add ...` line for agent start options");
    let add_flags: Vec<&str> = add_line
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|s| s.starts_with("--"))
        .collect();
    assert!(
        !add_flags.is_empty(),
        "Add line should list agent start flags"
    );
    for spec in add_flags {
        let tokens: Vec<&str> = spec.split_whitespace().collect();
        parse_agent_start_tail(&tokens)
            .unwrap_or_else(|e| panic!("guide `agent start` option `{spec}` failed to parse: {e}"));
    }

    // 3) `--parent` and `--after` must be documented on `nunchiro task new`, matching task::USAGE.
    let task_new_cmd = spans
        .iter()
        .copied()
        .find(|s| s.starts_with("nunchiro task new "))
        .expect("step 2 must show `nunchiro task new` for --parent / --after");
    assert!(
        task_new_cmd.contains("--parent") && task_new_cmd.contains("--after"),
        "guide `task new` command must show --parent and --after: {task_new_cmd}"
    );
    let task_new_usage = super::super::task::USAGE
        .lines()
        .next()
        .expect("task::USAGE has task new line");
    for token in task_new_cmd.split_whitespace() {
        if token.starts_with("--") {
            assert!(
                task_new_usage.contains(token),
                "guide `task new` flag {token} missing from task::USAGE: {task_new_usage}"
            );
        }
    }
}

/// The part of the guide about several read-only workers.
fn readers_section() -> &'static str {
    include_str!("../guides/orchestration/guide.md")
        .split("\n## Several read-only workers")
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .expect("the guide has a section about several read-only workers")
}

/// A Lead copies these commands. Each whole line is in a form that the program takes today, and the start gives a reader:
/// an agent on this Mac, without edit tools, on the task and with its brief.
#[test]
fn the_recipe_for_read_only_workers_parses() {
    let commands = readers_section().split('`').skip(1).step_by(2);
    let commands = commands.filter(|s| s.starts_with("nunchiro "));
    let start = "nunchiro agent start <name> ";
    let (starts, others): (Vec<&str>, Vec<&str>) = commands.partition(|s| s.starts_with(start));
    assert!(!starts.is_empty());
    for command in starts {
        // The shell gives the text of the file as one word.
        let tail = command[start.len()..].replace("\"$(cat <file>)\"", "<brief>");
        // The section names this option beside the command, for a second round.
        for tail in [tail.clone(), format!("{tail} --keep-open")] {
            let words: Vec<&str> = tail.split_whitespace().collect();
            let m2 = parse_start_m2(&words).unwrap();
            let mut session = ["session", "start", "--label", "worker-1"]
                .map(String::from)
                .to_vec();
            session.extend(m2.tail.iter().cloned());
            let request = super::super::parse(&session).unwrap();
            let Request::Session(SessionReq::Start { session, .. }) = request else {
                panic!("{tail}: no start");
            };
            assert_ne!(session.kind, AgentKind::Shell, "{tail}");
            assert!(session.args.is_empty(), "{tail}: {:?}", session.args);
            assert_eq!(m2.machine.as_deref(), Some("local"), "{tail}");
            assert!(m2.read_only, "{tail}");
            assert_eq!(m2.item.as_deref(), Some("<id>"), "{tail}");
            assert_eq!(m2.prompt.as_deref(), Some("<brief>"), "{tail}");
        }
    }
    // Every other whole command of the section, and its form in the usage texts.
    let forms = [
        (
            "nunchiro task new \"<question>\" --work <kind>",
            "nunchiro task new \"<outcome>\" ",
        ),
        (
            "nunchiro task assign <id> <session>",
            "| assign <id> <session>\n",
        ),
        (
            "nunchiro agent prompt <session> \"$(cat <file>)\"",
            "nunchiro agent prompt <agent> <text> ",
        ),
        (
            "nunchiro agent get <session> --json",
            "nunchiro agent get <agent> --json\n",
        ),
        (
            "nunchiro agent close <name>",
            "nunchiro agent close <agent>\n",
        ),
    ];
    assert_eq!(others, forms.map(|(command, _)| command));
    let usage = [super::super::task::USAGE, USAGE].concat();
    for (command, form) in forms {
        assert!(usage.contains(form), "{command}");
    }
    assert!(usage.contains(" [--work <kind>] "));
}

/// What `--read-only` blocks is different for each agent, so the brief says it too. A start that waited is not on the task,
/// and a worker that rests can be closed before the second round.
#[test]
fn the_recipe_names_what_read_only_does_not_stop() {
    let claude = nunchiro_core::caps::read_only_args(AgentKind::Claude).join(" ");
    assert!(
        claude.contains("Edit") && !claude.contains("Bash"),
        "{claude}"
    );
    assert!(nunchiro_core::caps::read_only_args(AgentKind::Codex).is_empty());
    for says in [
        "`--read-only` is no full lock: what it blocks depends on the agent, so each brief must say \"change nothing\".",
        "also not through the shell",
        "is not on the task and has no brief",
        "Add `--keep-open` when you plan a second round",
        "wait for every answer of this round",
        "When a worker does not wake you, check it with `nunchiro agent get <session> --json`.",
    ] {
        assert!(readers_section().contains(says), "{says}");
    }
}

#[test]
fn fanout_bounds_parallelism_and_plan_input() {
    let path = std::env::temp_dir().join(format!("fanout-{}.toml", new_receipt().unwrap()));
    let preview = |n: &str, file: &Path| {
        fanout(
            Path::new("."),
            &[
                "--preview".into(),
                "--max-parallel".into(),
                n.into(),
                "--plan".into(),
                file.display().to_string(),
            ],
        )
    };
    std::fs::write(&path, "[[agent]]\nid='a'\nprompt='Build'").unwrap();
    let valid = preview("32", &path);
    let invalid = preview("33", &path);
    std::fs::write(
        &path,
        format!(
            "[[agent]]\nid='a'\nprompt='Build'\n#{}",
            "x".repeat(256 * 1024)
        ),
    )
    .unwrap();
    let large = preview("1", &path);
    std::fs::remove_file(&path).unwrap();
    valid.unwrap();
    assert!(invalid.is_err());
    assert!(large.is_err());
    assert!(
        preview("1", Path::new("/dev/null"))
            .unwrap_err()
            .contains("regular file")
    );
}
