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
