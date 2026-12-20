use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
const ID: &str = "00000000-0000-4000-8000-000000000001";
/// Look 11-17 B15: a rollout the observer reads names its model (the reply's fallback for a linked folder).
#[test]
fn b15_codex_tail_names_the_model() {
    let dir = root();
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rollout.jsonl");
    let ctx = r#"{"type":"turn_context","payload":{"model":"gpt-6.1-sol","cwd":"/p"}}"#;
    fs::write(&file, format!("{{cut line\n{ctx}\n")).unwrap();
    assert_eq!(
        codex_tail(&file, false).unwrap().1.map(|s| s.0).as_deref(),
        Some("gpt-6.1-sol")
    );
    // A linked folder (the owner's ~/.codex/sessions) is followed, never in a confined seat's own Codex home; a
    // linked file or a FIFO is refused.
    let linked = dir.join("linked-dir");
    std::os::unix::fs::symlink(&dir, &linked).unwrap();
    assert!(codex_tail(&linked.join("rollout.jsonl"), false).is_some());
    let real = fs::canonicalize(&file).unwrap();
    assert!(codex_tail(&real, true).is_some());
    let through = fs::canonicalize(&dir)
        .unwrap()
        .join("linked-dir/rollout.jsonl");
    assert!(codex_tail(&through, true).is_none());
    let link = dir.join("link.jsonl");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(codex_tail(&link, false).is_none());
    let fifo = dir.join("fifo.jsonl");
    let c = CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert!(codex_tail(&fifo, false).is_none());
    fs::remove_dir_all(&dir).unwrap();
}
fn root() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!(
            "context-reader-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
    fs::create_dir_all(p.join("projects/p")).unwrap();
    p.canonicalize().unwrap()
}
fn line(input: u64) -> String {
    format!(
        "{{\"type\":\"assistant\",\"message\":{{\"model\":\"claude-sonnet-4-20250514\",\"usage\":{{\"input_tokens\":{input}}}}}}}\n"
    )
}
#[test]
fn context_cold_walk_does_not_hold_global_cache_lock() {
    use std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };
    let p = root();
    let other = "00000000-0000-4000-8000-000000000002";
    fs::write(p.join(format!("projects/p/{ID}.jsonl")), line(1)).unwrap();
    fs::write(p.join(format!("projects/p/{other}.jsonl")), line(2)).unwrap();
    let caches = Arc::new(Mutex::default());
    assert_eq!(
        read_cached(&caches, &p, ID, false, "p")
            .unwrap()
            .0
            .unwrap()
            .used,
        1
    );
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let cold_cache = caches.clone();
    let cold_root = p.clone();
    let cold = std::thread::spawn(move || {
        WALK_HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            }))
        });
        let start = Instant::now();
        let value = read_cached(&cold_cache, &cold_root, other, false, "p");
        (value, start.elapsed())
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let hit_cache = caches.clone();
    let hit_root = p.clone();
    let (hit_tx, hit_rx) = mpsc::channel();
    let hit = std::thread::spawn(move || {
        let start = Instant::now();
        let value = read_cached(&hit_cache, &hit_root, ID, false, "p");
        hit_tx.send((value, start.elapsed())).unwrap();
    });
    let result = hit_rx.recv_timeout(Duration::from_millis(250));
    release_tx.send(()).unwrap();
    let (cold_value, cold_cost) = cold.join().unwrap();
    hit.join().unwrap();
    assert_eq!(cold_value.unwrap().0.unwrap().used, 2);
    eprintln!("controlled cold scan/read cost: {cold_cost:?}; cache hit: {result:?}");
    fs::remove_dir_all(p).unwrap();
    assert_eq!(
        result
            .expect("cache hit blocked behind cold walk")
            .0
            .unwrap()
            .0
            .unwrap()
            .used,
        1
    );
}

#[test]
fn b15_model_is_the_newest_main_chain_model() {
    let claude = concat!(
        r#"{"type":"assistant","message":{"model":"claude-fable-5-2","usage":{"input_tokens":1}}}"#,
        "\n",
        r#"{"type":"assistant","isSidechain":true,"message":{"model":"claude-haiku-4-5"}}"#,
        "\n",
        r#"{"type":"assistant","message":{"model":"<synthetic>"}}"#,
        "\n"
    );
    assert_eq!(
        model(claude.as_bytes(), false).map(|s| s.0).as_deref(),
        Some("claude-fable-5-2")
    );
    let codex = concat!(
        r#"{"type":"turn_context","payload":{"model":"gpt-6.1-sol"}}"#,
        "\n",
        r#"{"type":"event_msg","payload":{"type":"token_count"}}"#
    );
    assert_eq!(
        model(codex.as_bytes(), true).map(|s| s.0).as_deref(),
        Some("gpt-6.1-sol")
    );
    assert_eq!(model(claude.as_bytes(), true), None);
}

/// Look v9 S2-6 (ticket 994): the effort is the one the newest main-chain request ran at (Claude 2.1.327 writes
/// it beside `requestedModel`; Codex in `turn_context`), none when that line names none or an odd value.
#[test]
fn t994_model_carries_the_effort_of_its_line() {
    let seen = |text: &str, codex| model(text.as_bytes(), codex);
    let claude = concat!(
        r#"{"type":"assistant","effort":"medium","message":{"model":"claude-sonnet-5-5"}}"#,
        "\n",
        r#"{"type":"assistant","effort":"high","perTurnEffort":"high","message":{"model":"claude-opus-5-5"}}"#,
        "\n",
        r#"{"type":"assistant","isSidechain":true,"effort":"low","message":{"model":"claude-haiku-4-5"}}"#,
    );
    assert_eq!(
        seen(claude, false),
        Some(("claude-opus-5-5".into(), Some("high".into())))
    );
    let none = r#"{"type":"assistant","message":{"model":"claude-haiku-4-5"}}"#;
    assert_eq!(seen(none, false), Some(("claude-haiku-4-5".into(), None)));
    let odd = r#"{"type":"assistant","effort":"High <b>","message":{"model":"claude-opus-5-5"}}"#;
    assert_eq!(seen(odd, false), Some(("claude-opus-5-5".into(), None)));
    let codex = r#"{"type":"turn_context","payload":{"model":"gpt-6.1-sol","effort":"xhigh"}}"#;
    assert_eq!(
        seen(codex, true),
        Some(("gpt-6.1-sol".into(), Some("xhigh".into())))
    );
}

#[test]
fn context_miss_cache_invalidates() {
    use std::time::{Duration, Instant};
    let p = root();
    fs::create_dir_all(p.join("sessions/2026/10")).unwrap();
    WALKS.with(|n| n.set(0));
    let mut cache = Cache::default();
    let start = Instant::now();
    for _ in 0..10 {
        assert_eq!(cache.read(&p, ID, true, "p"), None);
    }
    let walks = WALKS.with(|n| n.get());
    eprintln!("10 repeated misses: {walks} walks, {:?}", start.elapsed());
    assert_eq!(walks, 1, "repeated miss repeated the directory walk");
    let path = p.join(format!("sessions/2026/10/rollout-test-{ID}.jsonl"));
    fs::write(&path, r#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":12},"model_context_window":200000}}}"#).unwrap();
    assert_eq!(
        cache.read(&p, ID, true, "p"),
        None,
        "nested creation remains Unknown until expiry"
    );
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(cache.read(&p, ID, true, "p").unwrap().used, 12);
    assert_eq!(WALKS.with(|n| n.get()), 2);
    fs::remove_dir_all(p).unwrap();
}

#[test]
fn context_reader_security_regressions() {
    usage_op_reads_transcript_only_read_budget();
    usage_op_off_frame_loop_unchanged_file_one_stat_no_read();
    usage_unknown_tail_is_cached();
    usage_path_confined_opener_never_reads_outside_or_decoys();
    usage_counts_input_and_cache_partial_line_and_bad_store();
    let p = root();
    fs::create_dir_all(p.join("sessions/a")).unwrap();
    fs::create_dir_all(p.join("sessions/b")).unwrap();
    for dir in ["a", "b"] {
        fs::write(
            p.join(format!("sessions/{dir}/rollout-test-{ID}.jsonl")),
            line(1),
        )
        .unwrap();
    }
    let mut cache = Cache::default();
    assert_eq!(
        cache.read(&p, ID, true, "p"),
        None,
        "ambiguous transcript refused"
    );
    assert!(cache.opens.is_empty());
    assert!(cache.reads.is_empty());
    fs::write(p.join(format!("projects/p/{ID}.jsonl")), line(7)).unwrap();
    assert_eq!(
        cache.read(&p, ID, false, "p").unwrap().used,
        7,
        "Codex miss cannot hide Claude hit"
    );
    fs::remove_dir_all(p).unwrap();
}

#[test]
fn usage_op_reads_transcript_only_read_budget() {
    let p = root();
    let path = p.join(format!("projects/p/{ID}.jsonl"));
    let mut bytes = vec![b'x'; 5 << 20];
    bytes.push(b'\n');
    bytes.extend(line(124000).bytes());
    fs::write(&path, bytes).unwrap();
    fs::write(p.join("projects/p/decoy.jsonl"), line(1)).unwrap();
    fs::create_dir_all(p.join("projects/p/archive")).unwrap();
    fs::write(p.join(format!("projects/p/archive/{ID}.jsonl")), line(1)).unwrap();
    let mut cache = Cache::default();
    assert_eq!(
        cache.read(&p, ID, false, "p"),
        Some(Context {
            used: 124000,
            window: Some(200000)
        })
    );
    assert_eq!(cache.reads, vec![(path.clone(), 262_144)]);
    assert_eq!(cache.opens, vec![path]);
    fs::remove_dir_all(p).unwrap();
}
#[test]
fn usage_op_off_frame_loop_unchanged_file_one_stat_no_read() {
    let p = root();
    let path = p.join(format!("projects/p/{ID}.jsonl"));
    fs::write(&path, line(1)).unwrap();
    let mut cache = Cache::default();
    assert_eq!(
        cache.read(&p, ID, false, "p"),
        Some(Context {
            used: 1,
            window: Some(200000)
        })
    );
    cache.reads.clear();
    cache.opens.clear();
    cache.stats = 0;
    assert_eq!(
        cache.read(&p, ID, false, "p"),
        Some(Context {
            used: 1,
            window: Some(200000)
        })
    );
    assert_eq!(cache.stats, 1);
    assert!(cache.reads.is_empty());
    assert!(cache.opens.is_empty());
    fs::write(&path, line(12000)).unwrap();
    assert_eq!(
        cache.read(&p, ID, false, "p"),
        Some(Context {
            used: 12000,
            window: Some(200000)
        })
    );
    assert_eq!(cache.reads.len(), 1);
    fs::remove_dir_all(p).unwrap();
}
#[test]
fn usage_unknown_tail_is_cached() {
    let p = root();
    fs::write(
        p.join(format!("projects/p/{ID}.jsonl")),
        vec![b'x'; 300 << 10],
    )
    .unwrap();
    let mut cache = Cache::default();
    assert_eq!(cache.read(&p, ID, false, "p"), None);
    assert_eq!(cache.read(&p, ID, false, "p"), None);
    assert_eq!(
        cache.reads.len(),
        1,
        "an unchanged unknown tail is read only once"
    );
    fs::remove_dir_all(p).unwrap();
}

#[test]
fn usage_path_confined_opener_never_reads_outside_or_decoys() {
    let p = root();
    let outside = p.join("outside.jsonl");
    fs::write(&outside, line(124000)).unwrap();
    let path = p.join(format!("projects/p/{ID}.jsonl"));
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    let mut cache = Cache::default();
    for id in [
        "../outside",
        "p/session",
        "..",
        "00000000-0000-4000-8000-000000000001/extra",
    ] {
        assert_eq!(cache.read(&p, id, false, "p"), None);
    }
    fs::write(p.join("projects/p/not-a-uuid.jsonl"), line(123)).unwrap();
    assert_eq!(cache.read(&p, "not-a-uuid", false, "p"), None);
    assert_eq!(cache.read(&p, ID, false, "p"), None);
    assert!(cache.reads.is_empty());
    assert!(cache.opens.is_empty());
    fs::remove_file(&path).unwrap();
    fs::write(&path, line(1)).unwrap();
    assert!(cache.read(&p, ID, false, "p").is_some());
    cache.reads.clear();
    cache.opens.clear();
    fs::rename(p.join("projects"), p.join("moved")).unwrap();
    std::os::unix::fs::symlink(p.join("moved"), p.join("projects")).unwrap();
    assert_eq!(cache.read(&p, ID, false, "p"), None);
    assert!(cache.reads.is_empty());
    assert!(cache.opens.is_empty());
    fs::remove_dir_all(p).unwrap();
}
/// Ticket 1048: a 1M session (a model outside the table) answers with the window its status line reported; with no
/// status line it still answers no number, never a guessed window.
#[test]
fn t1048_status_line_window_wins_and_no_guess() {
    let fill = Some(Context {
        used: 359_900,
        window: None,
    });
    let seen = || Some(("claude-fable-5-2".to_string(), None));
    let id = "t1048-session";
    assert_eq!(told(id), None);
    observe(
        id,
        &serde_json::json!({"context_window_size": 1_000_000, "used_percentage": 36}),
    );
    assert_eq!(
        told(id),
        Some(Told {
            window: 1_000_000,
            used_percentage: Some(36.0),
        })
    );
    // A status line without a size (before the first response) keeps what was told.
    observe(id, &Value::Null);
    observe(id, &serde_json::json!({"context_window_size": null}));
    assert_eq!(
        told(id),
        Some(Told {
            window: 1_000_000,
            used_percentage: Some(36.0),
        })
    );
    assert!(matches!(
        reply_of(fill, seen(), told(id)),
        Reply::SessionContext {
            used: 359_900,
            window: 1_000_000,
            ..
        }
    ));
    // The status line wins over the table, too.
    let table = Some(Context {
        used: 250_000,
        window: Some(200_000),
    });
    assert!(matches!(
        reply_of(table, None, told(id)),
        Reply::SessionContext {
            window: 1_000_000,
            ..
        }
    ));
    assert!(matches!(
        reply_of(fill, seen(), None),
        Reply::SessionModel { .. }
    ));
    assert!(matches!(reply_of(fill, None, None), Reply::Unknown));
    assert_eq!(told("t1048-other"), None);
}
/// The coordinator's context handover acts only on a window the agent reported: a Claude session with no status-line
/// window yet (after a core restart, a 1M session would read ~85% of the 200k table) gives no reading; Codex's
/// rollout names its own window.
#[test]
fn the_context_handover_reads_only_a_reported_window() {
    let at = |window, used_percentage| Reply::SessionContext {
        used: 170_000,
        window,
        used_percentage,
        model: None,
        effort: None,
        breakdown: None,
    };
    assert_eq!(sure(AgentKind::Claude, None, at(200_000, None)), None);
    assert_eq!(
        sure(
            AgentKind::Claude,
            Some(Told {
                window: 1_000_000,
                used_percentage: Some(42.0),
            }),
            at(1_000_000, Some(42.0)),
        ),
        Some(Fill {
            used: 170_000,
            window: 1_000_000,
            used_percentage: Some(42.0),
        })
    );
    assert_eq!(
        sure(AgentKind::Codex, None, at(200_000, None)),
        Some(Fill {
            used: 170_000,
            window: 200_000,
            used_percentage: None,
        })
    );
    assert_eq!(sure(AgentKind::Codex, None, Reply::Unknown), None);
}
#[test]
fn usage_counts_input_and_cache_partial_line_and_bad_store() {
    let p = root();
    let path = p.join(format!("projects/p/{ID}.jsonl"));
    let mut bytes = vec![b'x'; 300 << 10];
    bytes.extend(b"\n");
    bytes.extend(line(124000).bytes());
    fs::write(&path, bytes).unwrap();
    assert_eq!(
        Cache::default().read(&p, ID, false, "p"),
        Some(Context {
            used: 124000,
            window: Some(200000)
        })
    );
    // Ticket 1048: a fill above its window is read, then refused where the status line's window can replace it.
    let excessive = line(250000);
    for over in [
        excessive.as_bytes(),
        br#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"total_tokens":20},"model_context_window":10}}}"#,
    ] {
        fs::write(&path, over).unwrap();
        let read = Cache::default().read(&p, ID, false, "p");
        assert!(matches!(reply_of(read, None, None), Reply::Unknown));
    }
    for bad in [
        b"{broken".as_slice(),
        b"[]",
        br#"{"type":"assistant","message":{"model":"claude-sonnet-4-20250514","usage":{"input_tokens":"12"}}}"#,
    ] {
        fs::write(&path, bad).unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(Cache::default().read(&p, ID, false, "p"), None);
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    fs::remove_dir_all(p).unwrap();
}
/// Ticket 1059: the fixture's table reads to its 8 rows; the MCP section after it is not read.
#[test]
fn t1059_context_table_reads_eight_rows() {
    let record = context_record();
    let got = breakdown(format!("{record}\n").as_bytes()).unwrap();
    assert_eq!(got.at, 1795400559000);
    let rows: Vec<(&str, u64, f64)> = got
        .rows
        .iter()
        .map(|r| (r.label.as_str(), r.tokens, r.pct))
        .collect();
    assert_eq!(
        rows,
        [
            ("System prompt", 4_500, 0.4),
            ("System tools", 3_400, 0.3),
            ("MCP server instructions", 1_100, 0.1),
            ("Memory files", 4_300, 0.4),
            ("Skills", 10_000, 1.0),
            ("Messages", 232_500, 23.2),
            ("Free space", 711_300, 71.1),
            ("Autocompact buffer", 33_000, 3.3),
        ]
    );
    assert_eq!(tokens_of("1m"), Some(1_000_000));
    assert_eq!(tokens_of("711.3k"), Some(711_300));
    assert_eq!(tokens_of("812"), Some(812));
    assert_eq!(tokens_of("k"), None);
}
/// Ticket 1059: a /context record without its table is the could-not-read state (no rows), not an error.
#[test]
fn t1059_record_without_table_reads_no_rows() {
    let mut record = context_record();
    record["message"]["content"] = "## Context Usage\n\n**Tokens:** 1k / 1m (0%)\n".into();
    let got = breakdown(format!("{record}\n").as_bytes()).unwrap();
    assert!(got.rows.is_empty());
    // Without any /context record there is no breakdown at all.
    assert_eq!(breakdown(line(1).as_bytes()), None);
}
/// Ticket 1059: after /clear, /new, /compact (either record form) or a compaction the cached table is dropped.
#[test]
fn t1059_breakdown_dropped_after_clear() {
    let record = context_record();
    let later = [
        json!({"type":"system","subtype":"local_command","content":"<command-name>/clear</command-name>\n<command-message>clear</command-message>"}),
        json!({"type":"user","message":{"role":"user","content":"<command-name>/new</command-name>"}}),
        json!({"type":"system","subtype":"local_command","content":"<command-name>/compact</command-name>"}),
        json!({"type":"system","subtype":"compact_boundary"}),
    ];
    for after in later {
        assert_eq!(
            breakdown(format!("{record}\n{after}\n").as_bytes()),
            None,
            "{after}"
        );
    }
    // Another command (or a turn) after it keeps it.
    let other = json!({"type":"system","subtype":"local_command","content":"<command-name>/context</command-name>"});
    assert!(breakdown(format!("{record}\n{other}\n{}", line(5)).as_bytes()).is_some());
    // Through the reader's cache: the same file read again after /clear answers no breakdown.
    let p = root();
    let path = p.join(format!("projects/p/{ID}.jsonl"));
    fs::write(&path, format!("{}{record}\n", line(1))).unwrap();
    let caches = Mutex::default();
    assert!(
        read_cached(&caches, &p, ID, false, "p")
            .unwrap()
            .2
            .is_some()
    );
    fs::write(&path, format!("{}{record}\n{}\n", line(1), later_clear())).unwrap();
    assert!(
        read_cached(&caches, &p, ID, false, "p")
            .unwrap()
            .2
            .is_none()
    );
    fs::remove_dir_all(p).unwrap();
}
fn later_clear() -> Value {
    json!({"type":"system","subtype":"local_command","content":"<command-name>/clear</command-name>"})
}
/// Ticket 1059: /context goes in only for a local Claude at rest.
#[test]
fn t1059_refresh_refused_unless_idle_claude() {
    assert_eq!(may_refresh(true, false, false, false), Ok(()));
    let why = |r: Result<(), String>| r.unwrap_err();
    assert_eq!(
        why(may_refresh(false, false, false, false)),
        "context breakdown not sent: the breakdown is read from a local Claude session only"
    );
    assert_eq!(
        why(may_refresh(true, true, false, false)),
        "context breakdown not sent: the agent is working"
    );
    assert_eq!(
        why(may_refresh(true, true, true, false)),
        "context breakdown not sent: a question is waiting for an answer"
    );
    assert_eq!(
        why(may_refresh(true, false, false, true)),
        "context breakdown not sent: words are typed in the terminal input"
    );
}
/// A confined Codex Home seat's context is read from its own Codex home, where its transcript is.
#[test]
fn confined_codex_seat_context_reads_its_own_codex_home() {
    let home = root();
    let seat = home.join("codex-seats/seat-1");
    let target = Target {
        kind: AgentKind::Codex,
        agent_session_id: "0123456789abcdef0123456789abcdef".into(),
        config_dir: Some(home.join("accounts/codex/a1")),
        codex_home: Some(seat.clone()),
        cwd: home.join("proj"),
        transcript: None,
        model: None,
        effort: None,
    };
    assert_eq!(context_folder(&home, &target), Some(seat));
}

#[test]
fn used_percentage_preserved_through_observe_and_reply() {
    let fill = Some(Context {
        used: 280_000,
        window: None,
    });
    let seen = || Some(("claude-fable-5-2".to_string(), None));
    let id = "used-pct-session";
    observe(
        id,
        &json!({"context_window_size": 1_000_000, "used_percentage": 70}),
    );
    let wire = serde_json::to_value(reply_of(fill, seen(), told(id))).unwrap();
    assert_eq!(wire["type"], "session_context");
    assert_eq!(wire["used"], 280_000);
    assert_eq!(wire["window"], 1_000_000);
    assert_eq!(wire["used_percentage"].as_f64(), Some(70.0));

    // Out-of-range percentages clamp to [0, 100]; null clears used_percentage while keeping window.
    observe(
        id,
        &json!({"context_window_size": 1_000_000, "used_percentage": 125.5}),
    );
    let wire = serde_json::to_value(reply_of(fill, seen(), told(id))).unwrap();
    assert_eq!(wire["used_percentage"].as_f64(), Some(100.0));

    observe(
        id,
        &json!({"context_window_size": 1_000_000, "used_percentage": -5}),
    );
    let wire = serde_json::to_value(reply_of(fill, seen(), told(id))).unwrap();
    assert_eq!(wire["used_percentage"].as_f64(), Some(0.0));

    observe(
        id,
        &json!({"context_window_size": 1_000_000, "used_percentage": null}),
    );
    let wire = serde_json::to_value(reply_of(fill, seen(), told(id))).unwrap();
    assert!(wire.get("used_percentage").is_none());
}

#[test]
fn handover_triggers_on_used_percentage_below_token_ratio() {
    let id = "used-pct-handover";
    observe(
        id,
        &json!({"context_window_size": 1_000_000, "used_percentage": 82}),
    );
    let reply = reply_of(
        Some(Context {
            used: 328_000,
            window: None,
        }),
        None,
        told(id),
    );
    let fill = sure(AgentKind::Claude, told(id), reply).unwrap();
    let now = 100 * 60 * 60 * 1000;
    let ready = crate::team::turnover::context_ready(fill, 80, None, now);
    assert_eq!(ready, Some(82));
}

#[test]
fn synthetic_zero_usage_record_is_skipped_in_parse() {
    let with_zero = concat!(
        r#"{"type":"assistant","message":{"model":"claude-sonnet-4-20250514","usage":{"input_tokens":280000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#,
        "\n",
        r#"{"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#,
        "\n",
    );
    assert_eq!(
        parse(with_zero.as_bytes(), false),
        Some(Context {
            used: 280_000,
            window: Some(200_000),
        })
    );
    let with_virtual = concat!(
        r#"{"type":"assistant","message":{"model":"claude-sonnet-4-20250514","usage":{"input_tokens":150000}}}"#,
        "\n",
        r#"{"type":"assistant","isVirtual":true,"message":{"role":"assistant","model":"<synthetic>","content":[]}}"#,
        "\n",
    );
    assert_eq!(
        parse(with_virtual.as_bytes(), false),
        Some(Context {
            used: 150_000,
            window: Some(200_000),
        })
    );
}

#[test]
fn acp_usage_update_updates_live_context_but_sure_fill_stays_none() {
    let home = root();
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let start = crate::api::StartSession {
        account: None,
        kind: AgentKind::Acp,
        project: home.clone(),
        worktree: false,
        label: String::new(),
        args: vec!["fake".into()],
        model: Some("gemini-pro".into()),
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let Ok(Reply::Started { session, .. }) = core.start_failed(&start, "acp agent gone".into())
    else {
        panic!("expected started failed row");
    };
    let id = session.id;
    let registry = Mutex::new(core);

    observe_acp_usage(&id, &json!({"used": 190_000, "size": 200_000}));
    let live = reply(&home, &registry, &id, false).unwrap();
    assert!(
        matches!(
            live,
            Reply::SessionContext {
                used: 190_000,
                window: 200_000,
                ..
            }
        ),
        "live session_context should reflect ACP usage_update: {live:?}"
    );
    assert_eq!(
        sure_fill(&home, &registry, &id),
        None,
        "ACP usage_update must never feed sure_fill / automatic coordinator handover"
    );
    assert_eq!(
        sure(
            AgentKind::Acp,
            None,
            Reply::SessionContext {
                used: 190_000,
                window: 200_000,
                used_percentage: None,
                model: None,
                effort: None,
                breakdown: None,
            }
        ),
        None,
        "sure() must reject AgentKind::Acp"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn acp_usage_update_edge_cases() {
    let id = "acp-edge-cases-session";
    assert_eq!(acp_context_use(id), None);

    // Invalid payloads before any valid reading must leave context use unset.
    for bad in [
        json!({"used": 0, "size": 0}),
        json!({"used": 100, "size": 0}),
        json!({"used": 250_000, "size": 200_000}),
        json!({"used": -1, "size": 200_000}),
        json!({"used": 100, "size": -200_000}),
        json!({"used": -0.5, "size": 200_000}),
        json!({"used": 1e20, "size": 1e21}),
        json!({"used": 18_446_744_073_709_551_616.0_f64, "size": 200_000}),
        json!({"used": 100, "size": 18_446_744_073_709_551_616.0_f64}),
        json!({"used": "NaN", "size": 200_000}),
        json!({"used": "Infinity", "size": 200_000}),
        json!({"used": null, "size": 200_000}),
    ] {
        observe_acp_usage(id, &bad);
        assert_eq!(acp_context_use(id), None, "expected rejection for {bad}");
    }
    // Directly verify parse_u64 rejects NaN / Infinity / -Infinity (which JSON cannot serialize) and > u64::MAX.
    assert_eq!(parse_u64(&json!(f64::NAN)), None);
    assert_eq!(parse_u64(&json!(f64::INFINITY)), None);
    assert_eq!(parse_u64(&json!(f64::NEG_INFINITY)), None);
    assert_eq!(parse_u64(&json!(1e20_f64)), None);
    assert_eq!(parse_u64(&json!(u64::MAX as f64)), None);
    assert_eq!(parse_u64(&json!(u64::MAX)), Some(u64::MAX));

    // Valid reading is stored; subsequent invalid readings (size == 0, used > size, negative, > u64::MAX)
    // are cleanly rejected without clobbering the prior valid reading.
    observe_acp_usage(id, &json!({"used": 50_000, "size": 200_000}));
    assert_eq!(
        acp_context_use(id),
        Some(ContextUse {
            used: 50_000,
            window: 200_000
        })
    );
    for bad in [
        json!({"used": 0, "size": 0}),
        json!({"used": 200_001, "size": 200_000}),
        json!({"used": -5, "size": 200_000}),
        json!({"used": 1e25, "size": 1e26}),
    ] {
        observe_acp_usage(id, &bad);
        assert_eq!(
            acp_context_use(id),
            Some(ContextUse {
                used: 50_000,
                window: 200_000
            }),
            "invalid {bad} must not overwrite prior valid ContextUse"
        );
    }

    // Valid boundary values: 0 / size and size / size.
    observe_acp_usage(id, &json!({"used": 0, "size": 200_000}));
    assert_eq!(
        acp_context_use(id),
        Some(ContextUse {
            used: 0,
            window: 200_000
        })
    );
    observe_acp_usage(id, &json!({"used": 200_000, "size": 200_000}));
    assert_eq!(
        acp_context_use(id),
        Some(ContextUse {
            used: 200_000,
            window: 200_000
        })
    );
}
