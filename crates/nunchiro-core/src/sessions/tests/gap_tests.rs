//! The gap rule: another sender's message goes into an agent's box only when its turn ended, the owner pressed no key
//! for the session in the last `TYPING_QUIET`, and the box holds none of his text. His own prompt waits for the turn.
use super::*;
mod codex_enter_tests;

fn claude_box(text: &str) -> String {
    format!(
        "\x1b[?2004h\x1b[2J\x1b[H{RULE}{RULE}{RULE}\r\n\u{276f} {text}\r\n{RULE}{RULE}{RULE}\r\n  footer\r\n"
    )
}
fn codex_box(text: &str) -> String {
    format!("\x1b[?2004h\x1b[2J\x1b[H\u{203a} {text}\r\n\r\n  gpt-5 high \u{b7} ~/p\r\n")
}
/// An idle seat of `kind` whose screen shows `screen`; input lands in `got`. Labeled Ada: it sends its own lines.
fn seat(name: &str, kind: AgentKind, screen: &str) -> Flood {
    let mut f = unobserved(name, screen.as_bytes());
    let id = f.id.clone();
    let entry = f.core.entries.get_mut(&id).unwrap();
    entry.meta.kind = kind;
    entry.meta.label = "Ada".into();
    f.core.tick().unwrap();
    f
}
fn sent(reply: Response) -> crate::delivery::Send {
    match reply {
        Ok(Reply::Delivery { send }) => send,
        other => panic!("not taken: {other:?}"),
    }
}
/// Another sender's line: the seat's own (as the room's notice is).
fn agent_line(f: &mut Flood, text: &str) -> crate::delivery::Send {
    let id = f.id.clone();
    sent(f.core.send(&id, &id, text.into(), vec![], true))
}
fn owner_prompt(f: &mut Flood, text: &str) -> crate::delivery::Send {
    sent(
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentPrompt {
                id: f.id.clone(),
                text: text.into(),
            })),
    )
}
fn wait_of(f: &mut Flood, send: &str) -> Option<String> {
    let Ok(Reply::Agent { session }) =
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentGet {
                id: f.id.clone(),
            }))
    else {
        panic!("no session")
    };
    session.send_waits.get(send).cloned()
}
fn status(f: &Flood, send: &str) -> String {
    send_row(f, send).status
}
fn typing(f: &mut Flood) {
    f.core
        .handle(Request::Chat(crate::api::ChatReq::Typing {
            id: f.id.clone(),
        }))
        .unwrap();
}
/// The owner's last key was `TYPING_QUIET` ago.
fn quiet(f: &mut Flood) {
    let id = f.id.clone();
    if let Some(t) = f
        .core
        .entries
        .get_mut(&id)
        .unwrap()
        .delivery
        .typing_until
        .as_mut()
    {
        *t = std::time::Instant::now() - std::time::Duration::from_millis(1);
    }
}
fn turn_ends(f: &mut Flood) {
    hook(f, "UserPromptSubmit");
    hook(f, "Stop");
}

#[test]
fn an_agent_line_waits_while_the_owner_types() {
    let mut f = seat("gap-typing", AgentKind::Claude, &claude_box(""));
    typing(&mut f);
    let line = agent_line(&mut f, "agent line");
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"", "no byte while he types");
    assert_eq!(status(&f, &line.id), "queued");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("typing"));
    quiet(&mut f);
    f.core.flush_delivery().unwrap();
    enter_1085(&mut f);
    assert_eq!(got(&f), [paste_1085("agent line"), b"\r".to_vec()].concat());
    assert_eq!(status(&f, &line.id), "delivered");
}

/// The delivery record: a line that waited for a gap and then went is one prompt delivered, never a miss or a resend.
#[test]
fn a_line_that_waited_for_a_gap_counts_once_as_delivered() {
    let mut f = seat("gap-record", AgentKind::Claude, &claude_box(""));
    typing(&mut f);
    let line = agent_line(&mut f, "agent line");
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    assert_eq!(status(&f, &line.id), "queued");
    assert_eq!(
        recorded(&f.home),
        crate::record::Day::default(),
        "waiting is not a miss"
    );
    quiet(&mut f);
    f.core.flush_delivery().unwrap();
    enter_1085(&mut f);
    assert_eq!(status(&f, &line.id), "delivered");
    assert_eq!(
        recorded(&f.home),
        crate::record::Day {
            delivered: 1,
            resent: 0,
            person: 0
        }
    );
}

/// The delivery record keeps each delivered prompt's send id, the agent process it went to, and the time from queued
/// to delivered; the day's summary reads the latency and the Enter written unseen at its deadline.
#[test]
fn a_delivered_line_records_its_send_id_incarnation_and_latency() {
    let mut f = seat("gap-sent", AgentKind::Claude, &claude_box(""));
    let line = agent_line(&mut f, "agent line");
    f.core.flush_delivery().unwrap();
    enter_1085(&mut f);
    assert_eq!(status(&f, &line.id), "delivered");
    let record = crate::record::read(&f.home);
    let last = record.sends.last().expect("the delivery is recorded");
    assert_eq!(
        (
            last.send_id.as_str(),
            last.session.as_str(),
            last.outcome.as_str()
        ),
        (line.id.as_str(), f.id.as_str(), "delivered")
    );
    let pty = f.core.entries[&f.id].pty.as_ref().unwrap();
    let incarnation = format!("{}:{}", pty.pid(), pty.agent_started().unwrap_or(0));
    assert_eq!(last.incarnation.as_deref(), Some(incarnation.as_str()));
    assert!(last.latency_ms.is_some());
    let summary = record.delivery();
    let count: u64 = summary.days.values().map(|d| d.count).sum();
    assert_eq!(count, 1);
    // The fixture's agent draws no echo, so its Enter went at the settle deadline unseen.
    assert_eq!(
        send_row(&f, &line.id).settle.as_deref(),
        Some("settle_timeout")
    );
    let unseen: u64 = (summary.days.values())
        .filter_map(|d| d.drops.get("settle_timeout"))
        .sum();
    assert_eq!(unseen, 1);
}

/// The delivery record counts prompts only: keys, text without Enter, and a card answer are no prompt.
#[test]
fn keys_and_text_without_enter_are_no_prompt_delivered() {
    let mut f = seat("gap-record-keys", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    let keys = sent(
        f.core
            .send("user", &id, String::new(), vec!["down".into()], false),
    );
    let text = sent(
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentSend {
                id: id.clone(),
                text: "abc".into(),
            })),
    );
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    for row in [&keys, &text] {
        assert_ne!(status(&f, &row.id), "queued", "{row:?} went");
    }
    assert_eq!(recorded(&f.home), crate::record::Day::default());
}

#[test]
fn the_owners_prompt_does_not_wait_for_his_typing() {
    let mut f = seat("gap-own", AgentKind::Claude, &claude_box(""));
    typing(&mut f);
    let mine = owner_prompt(&mut f, "my prompt");
    assert_eq!(mine.status, "attempting");
    enter_1085(&mut f);
    assert_eq!(got(&f), [paste_1085("my prompt"), b"\r".to_vec()].concat());
}

#[test]
fn nothing_is_pasted_into_a_box_that_holds_text() {
    for (i, (kind, screen)) in [
        (AgentKind::Claude, claude_box("my own words")),
        (AgentKind::Codex, codex_box("my own words")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut f = seat(&format!("gap-box-{i}"), kind, &screen);
        // His words stay his: he pressed a key just now, so the homecoming (#36: after SWITCH_SETTLE of a still screen it
        // clears the box with Ctrl+U) does not start. Under load the flushes below came later than that 100 ms.
        let id = f.id.clone();
        f.core.entries.get_mut(&id).unwrap().delivery.typing_until =
            Some(std::time::Instant::now() + std::time::Duration::from_secs(3600));
        let mine = owner_prompt(&mut f, "my prompt");
        let line = agent_line(&mut f, "agent line");
        for _ in 0..3 {
            f.core.flush_delivery().unwrap();
        }
        assert_eq!(got(&f), b"", "{kind:?}: nothing pasted behind his text");
        for send in [&mine.id, &line.id] {
            assert_eq!(status(&f, send), "queued", "{kind:?}");
            assert_eq!(
                wait_of(&mut f, send).as_deref(),
                Some("terminal_text"),
                "{kind:?}"
            );
        }
    }
}

#[test]
fn the_composer_send_waits_behind_text_in_the_box() {
    let mut f = seat(
        "gap-composer",
        AgentKind::Claude,
        &claude_box("my own words"),
    );
    f.core
        .handle(text_request(&f, "from the composer", true, &[]))
        .unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    assert_eq!(got(&f), b"", "neither the words nor the Enter");
    let row = rows(&f)
        .into_iter()
        .find(|s| s.content == "from the composer")
        .unwrap();
    assert_eq!(
        (row.sender.as_str(), row.status.as_str()),
        ("user", "queued")
    );
}

#[test]
fn send_now_skips_the_typing_wait() {
    let mut f = seat("gap-now", AgentKind::Claude, &claude_box(""));
    typing(&mut f);
    let line = agent_line(&mut f, "agent line");
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"");
    f.core
        .handle(Request::Chat(crate::api::ChatReq::SendNow {
            id: f.id.clone(),
            send: line.id.clone(),
        }))
        .unwrap();
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), paste_1085("agent line"), "goes while he types");
    // His own prompt never waits for him: no choice to make on it.
    typing(&mut f);
    let mine = owner_prompt(&mut f, "mine");
    let refused = f.core.handle(Request::Chat(crate::api::ChatReq::SendNow {
        id: f.id.clone(),
        send: mine.id,
    }));
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn later_waits_for_the_turn_after_the_owners_next_prompt() {
    let mut f = seat("gap-later", AgentKind::Claude, &claude_box(""));
    typing(&mut f);
    let line = agent_line(&mut f, "agent line");
    f.core
        .handle(Request::Chat(crate::api::ChatReq::SendLater {
            id: f.id.clone(),
            send: line.id.clone(),
        }))
        .unwrap();
    quiet(&mut f);
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"", "Later: not in this gap");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("later"));
    owner_prompt(&mut f, "mine");
    f.core.flush_delivery().unwrap(); // queued behind the waiting line, it goes first
    enter_1085(&mut f);
    let mine = [paste_1085("mine"), b"\r".to_vec()].concat();
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), mine, "not before his prompt's turn ended");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("later"));
    turn_ends(&mut f);
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), [mine, paste_1085("agent line")].concat());
}

#[test]
fn an_attached_message_goes_under_the_owners_next_prompt() {
    let mut f = seat("gap-attach", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    typing(&mut f);
    let line = agent_line(&mut f, "agent words");
    f.core
        .handle(Request::Chat(crate::api::ChatReq::SendAttach {
            id: id.clone(),
            send: line.id.clone(),
        }))
        .unwrap();
    quiet(&mut f);
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"", "attached: waits for his prompt");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("attached"));
    // A command takes no attachment; the message stays attached.
    owner_prompt(&mut f, "/compact");
    f.core.flush_delivery().unwrap();
    enter_1085(&mut f);
    let compact = [paste_1085("/compact"), b"\r".to_vec()].concat();
    assert_eq!(got(&f), compact);
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("attached"));
    turn_ends(&mut f);
    let mine = owner_prompt(&mut f, "my words");
    f.core.flush_delivery().unwrap();
    enter_1085(&mut f);
    let joined = "my words\n\n[Message from Ada, attached by the owner]\nagent words";
    assert_eq!(
        String::from_utf8_lossy(&got(&f)),
        String::from_utf8_lossy(&[compact, paste_1085(joined), b"\r".to_vec()].concat()),
        "one paste, his words first"
    );
    assert_eq!(status(&f, &mine.id), "delivered");
    assert_eq!(status(&f, &line.id), "delivered");
    // Detached, a message waits as Later.
    turn_ends(&mut f);
    typing(&mut f);
    let other = agent_line(&mut f, "more words");
    for request in [
        Request::Chat(crate::api::ChatReq::SendAttach {
            id: id.clone(),
            send: other.id.clone(),
        }),
        Request::Chat(crate::api::ChatReq::SendDetach {
            id: id.clone(),
            send: other.id.clone(),
        }),
    ] {
        f.core.handle(request).unwrap();
    }
    assert_eq!(wait_of(&mut f, &other.id).as_deref(), Some("later"));
}

#[test]
fn the_new_requests_are_the_owners_only() {
    let mut f = seat("gap-owner", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    typing(&mut f);
    let line = agent_line(&mut f, "agent line");
    let peer = crate::grants::Caller {
        id: "peer".into(),
        project: f.home.to_path_buf(),
    };
    let send = line.id.clone();
    for request in [
        Request::Chat(crate::api::ChatReq::Typing { id: id.clone() }),
        Request::Chat(crate::api::ChatReq::SendNow {
            id: id.clone(),
            send: send.clone(),
        }),
        Request::Chat(crate::api::ChatReq::SendLater {
            id: id.clone(),
            send: send.clone(),
        }),
        Request::Chat(crate::api::ChatReq::SendAttach {
            id: id.clone(),
            send: send.clone(),
        }),
        Request::Chat(crate::api::ChatReq::SendDetach {
            id: id.clone(),
            send: send.clone(),
        }),
    ] {
        let refused = f.core.handle_agent(&peer, request.clone());
        assert!(refused.is_err(), "{request:?}: {refused:?}");
    }
    assert!(f.core.send_meta.now_rows.is_empty() && f.core.send_meta.later_rows.is_empty());
}

#[test]
fn the_user_row_still_goes_first() {
    let mut f = seat("gap-first", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    hook(&mut f, "UserPromptSubmit");
    let wake = agent_line(&mut f, "worker done");
    f.core.wake_rows.insert(wake.id.clone());
    owner_prompt(&mut f, "mine");
    hook(&mut f, "Stop");
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), paste_1085("mine"));
    assert_eq!(status(&f, &wake.id), "queued");
    assert!(f.core.entries[&id].delivery.pending_enter.is_some());
}

#[test]
fn one_message_per_gap() {
    let mut f = seat("gap-one", AgentKind::Claude, &claude_box(""));
    hook(&mut f, "UserPromptSubmit");
    agent_line(&mut f, "first");
    let second = agent_line(&mut f, "second");
    hook(&mut f, "Stop");
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    enter_1085(&mut f);
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), [paste_1085("first"), b"\r".to_vec()].concat());
    assert_eq!(status(&f, &second.id), "queued");
    assert_eq!(wait_of(&mut f, &second.id), None, "it goes in the next gap");
}

#[test]
fn an_attached_senders_name_carries_no_control_character() {
    let mut f = seat("gap-name", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    f.core.entries.get_mut(&id).unwrap().meta.label = "Ada\x1b[201~\r".into();
    assert_eq!(f.core.sender_name(&id), "Ada[201~");
}

fn direct(f: &mut Flood, on: bool) {
    f.core
        .handle(Request::Chat(crate::api::ChatReq::Direct {
            id: f.id.clone(),
            on,
        }))
        .unwrap();
}

#[test]
fn direct_holds_other_senders_and_expires() {
    let mut f = seat("gap-direct", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    direct(&mut f, true);
    let line = agent_line(&mut f, "agent line");
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    assert_eq!(got(&f), b"", "nothing while he types in the terminal");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("direct"));
    // A key in that terminal keeps it on; a window that died stops renewing it, and it ends 60 s after.
    f.core
        .handle(text_request(&f, "\x1b[A", false, &[]))
        .unwrap();
    assert!(
        f.core.entries[&id].delivery.direct_until.unwrap()
            > std::time::Instant::now() + DIRECT_QUIET / 2
    );
    // (The key marked the box edited by hand; the agent drew it empty again.)
    f.core.entries.get_mut(&id).unwrap().delivery.input = Default::default();
    f.core.entries.get_mut(&id).unwrap().delivery.direct_until = Some(std::time::Instant::now());
    quiet(&mut f);
    f.core.flush_delivery().unwrap();
    assert!(String::from_utf8_lossy(&got(&f)).ends_with("\x1b[200~agent line\x1b[201~"));
}

#[test]
fn the_owners_prompt_goes_while_direct_is_on_and_the_box_is_empty() {
    let mut f = seat("gap-direct-own", AgentKind::Codex, &codex_box(""));
    direct(&mut f, true);
    let mine = owner_prompt(&mut f, "my prompt");
    assert_eq!(mine.status, "attempting");
    assert_eq!(got(&f), paste_1085("my prompt"));
    direct(&mut f, false);
    assert!(f.core.entries[&f.id].delivery.direct_until.is_none());
}

#[test]
fn at_box_reads_the_input_box_and_no_question() {
    let mut f = seat("gap-at-box", AgentKind::Claude, &claude_box(""));
    let Ok(Reply::Agent { session }) =
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentGet {
                id: f.id.clone(),
            }))
    else {
        panic!("no session")
    };
    assert!(session.at_box);
    let mut g = seat(
        "gap-at-dialog",
        AgentKind::Claude,
        &String::from_utf8(dialog_after(0)).unwrap(),
    );
    let Ok(Reply::Agent { session }) =
        g.core
            .handle(Request::Session(crate::api::SessionReq::AgentGet {
                id: g.id.clone(),
            }))
    else {
        panic!("no session")
    };
    assert!(!session.at_box);
}

/// The window's snapshot rows of `id`, read off its socket until `want` holds or `bound` passes; the wait it took.
fn window_sees(
    ws: &mut tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
    id: &str,
    bound: std::time::Duration,
    want: impl Fn(&serde_json::Value) -> bool,
) -> Option<std::time::Duration> {
    let at = std::time::Instant::now();
    while at.elapsed() < bound {
        let Ok(tungstenite::Message::Text(text)) = ws.read() else {
            continue;
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let rows = v["sessions"].as_array().cloned().unwrap_or_default();
        if v["event"] == "snapshot" && rows.iter().any(|s| s["id"] == id && want(s)) {
            return Some(at.elapsed());
        }
    }
    None
}

// Type in terminal: an agent that draws its box in its last write shows `at_box` in the window soon after the tick
// reads that screen, not a snapshot bound later (the output count moved before the tick read the screen).
#[test]
fn the_window_sees_the_box_the_tick_read_from_the_last_output() {
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    use std::time::Duration;
    // A started agent (its first box seen and saved), then a turn: streamed lines, the box again in one last write.
    // The box's tick saves nothing: only the screen read marks what changed.
    let body = "cat burst; : > boxed; while [ ! -f turn ]; do sleep 0.01; done\n\
                printf '\\033[2J\\033[H'; j=0; while [ $j -lt 60 ]; do printf 'working %s\\r\\n' $j; sleep 0.02; j=$((j+1)); done\n\
                : > streamed; while [ ! -f go ]; do sleep 0.01; done; cat burst\n";
    let burst = claude_box("");
    let (mut core, id, home) = super::launch_script("gap-box-window", burst.as_bytes(), body);
    core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    let until = std::time::Instant::now() + Duration::from_secs(60);
    let wait = |file: &str| {
        while !home.join(file).exists() {
            assert!(
                std::time::Instant::now() < until,
                "the agent never wrote {file}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    wait("boxed");
    core.tick().unwrap();
    assert!(
        core.entries[&id].observer.screen.started(),
        "the first box was not seen"
    );
    fs::write(home.join("turn"), "").unwrap();
    wait("streamed");
    core.tick().unwrap();
    let registry = Arc::new(Mutex::new(core));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = crate::http::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let mut ws = crate::http::tests::connect(port, &token);
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    }
    let streaming = window_sees(&mut ws, &id, Duration::from_secs(10), |s| {
        s["at_box"] != true
    });
    // The box arrives; the window's pass on that output builds from the screen the tick has not read yet.
    let end = registry.lock().unwrap().entries[&id]
        .pty
        .as_ref()
        .unwrap()
        .end();
    fs::write(home.join("go"), "").unwrap();
    while registry.lock().unwrap().entries[&id]
        .pty
        .as_ref()
        .unwrap()
        .end()
        < end + burst.len() as u64
    {
        assert!(
            std::time::Instant::now() < until,
            "the box never reached the replay"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let settle = std::time::Instant::now() + Duration::from_millis(250);
    while std::time::Instant::now() < settle {
        let _ = ws.read();
    }
    let saved = |r: &Sessions| {
        let saves = r.saves.load(std::sync::atomic::Ordering::SeqCst);
        (saves, r.queue.revision())
    };
    // The box's output is activity, and activity is written down at most every 10 s (`ACTIVITY_CHECKPOINT_MS`): marked
    // here, its checkpoint is never the box's tick's own save. Under load the tick came over 10 s after the last
    // checkpoint and saved it (the queue's revision 1 -> 2), which no screen read caused.
    {
        let mut r = registry.lock().unwrap();
        r.queue.activity(&id, crate::queue::now_ms()).unwrap();
    }
    let before = saved(&registry.lock().unwrap());
    registry.lock().unwrap().tick().unwrap();
    let after = saved(&registry.lock().unwrap());
    let boxed = window_sees(&mut ws, &id, Duration::from_secs(3), |s| {
        s["at_box"] == true
    });
    // The bound for what no count marks: a label set behind the registry's back still reaches the window.
    registry
        .lock()
        .unwrap()
        .entries
        .get_mut(&id)
        .unwrap()
        .meta
        .label = "Unmarked".into();
    let unmarked = window_sees(&mut ws, &id, Duration::from_secs(6), |s| {
        s["label"] == "Unmarked"
    });
    stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = fs::write(home.join("stop"), "");
    let _ = registry.lock().unwrap().handle(Request::Stop);
    let _ = fs::remove_dir_all(&home);
    assert!(streaming.is_some(), "no snapshot of the streaming agent");
    assert_eq!(
        before, after,
        "the box's tick saved: the test no longer shows the screen read alone"
    );
    eprintln!("at_box after the tick: {boxed:?}; unmarked change: {unmarked:?}");
    let boxed = boxed.expect("the window never showed at_box");
    assert!(
        boxed <= Duration::from_millis(300),
        "the window showed at_box {boxed:?} after the tick read the box"
    );
    // `SNAPSHOT_FORCE` (2 s) from the last build, plus `IDLE_EVERY` (2 s) cadence that lands on it.
    let unmarked = unmarked.expect("an unmarked change never reached the window");
    assert!(
        unmarked <= Duration::from_millis(4500),
        "an unmarked change took {unmarked:?}"
    );
}

/// A seat at rest has nothing in flight, so its redraws hold the fast tick only briefly; a queued send or a turn do.
#[test]
fn only_work_in_flight_keeps_the_long_output_hold() {
    let mut f = seat("gap-in-flight", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    assert!(!f.core.in_flight(), "a seat at rest");
    typing(&mut f);
    agent_line(&mut f, "agent line");
    assert!(f.core.in_flight(), "a queued send");
    let mut f = seat("gap-in-turn", AgentKind::Claude, &claude_box(""));
    hook(&mut f, "UserPromptSubmit");
    assert!(f.core.in_flight(), "a turn");
}

/// L6-3: a session sitting on a settled permission or question card (`blocked == true`, `!working`) has nothing
/// in flight, so footer redraws do not hold `FastWindow` at `ACTIVE`.
#[test]
fn settled_waiting_card_is_not_in_flight() {
    let mut f = seat("gap-settled-card", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let now = queue::now_ms();
    f.core
        .queue
        .screen(
            &f.id,
            queue::Kind::Permission,
            "Allow Bash?".into(),
            vec![queue::Choice {
                label: "Yes".into(),
                keys: vec!["1".into()],
                changes_settings: false,
            }],
            now,
        )
        .unwrap();
    assert!(
        crate::delivery::blocked(&f.core.queue.items_of(&f.id)),
        "session must have a settled blocking card"
    );
    assert!(!f.core.queue.attention(&f.id).working);
    assert!(
        !f.core.in_flight(),
        "settled waiting card must not pin in_flight() true"
    );
}

/// L6-3: empty-queue `deliver()` returns `Ok(false)` on the idle fast-path and prunes leftover send-keyed maps.
#[test]
fn deliver_idle_fast_path_returns_false_cleanly() {
    let mut f = seat("gap-idle-deliver", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    f.core.send_meta.deny_notes.insert("stale-send".into());
    assert!(
        !f.core.has_delivery_work(),
        "idle seat should have no delivery work"
    );
    assert_eq!(f.core.deliver(), Ok(false));
    assert!(
        f.core.send_meta.deny_notes.is_empty(),
        "stale send set pruned"
    );
    assert!(f.core.next_deadline().is_none(), "no timers on idle seat");
}

/// L6-3: every internal timer (`unredrawn`, `question_held`, `queue.hide_over`, `closing`,
/// `typing_until`, `direct_until`, `retry_at`, `card_due`, `homing`, `at_box`, `own_folder_since`,
/// `pending_enter`, `submitted`, and open L6-2 `CONTRACTS`) surfaces a tight `next_deadline()` and fires on time.
#[test]
fn next_deadline_surfaces_all_internal_timers_and_fires_on_time() {
    use std::time::{Duration, Instant};
    let in_band = |name: &str, d: Duration, target: Duration| {
        let lo = target.saturating_sub(Duration::from_millis(500));
        assert!(
            d >= lo && d <= target,
            "{name} deadline {d:?} outside [{lo:?}, {target:?}]"
        );
    };

    // 1. `unredrawn` (RESIZE_GRACE_MS = 1500ms)
    let mut f = seat("dl-unredrawn", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let screen = crate::waiting::screen::Screen::new(80, 24);
    let now = Instant::now();
    f.core.entries.get_mut(&f.id).unwrap().observer.unredrawn = Some((screen, now));
    assert!(f.core.in_flight(), "unredrawn keeps in_flight true");
    in_band(
        "unredrawn",
        f.core.next_deadline().expect("unredrawn deadline"),
        Duration::from_millis(crate::queue::RESIZE_GRACE_MS),
    );
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .unredrawn
        .as_mut()
        .unwrap()
        .1 = now - Duration::from_millis(crate::queue::RESIZE_GRACE_MS + 10);
    f.core.tick().unwrap();
    assert!(f.core.entries[&f.id].observer.unredrawn.is_none());

    // 2. `question_held` (QUESTION_HOLD_MS = 1000ms)
    let mut f = seat("dl-question", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let now_ms = queue::now_ms();
    f.core
        .queue
        .observe(
            &f.id,
            "Question",
            &serde_json::json!({ "input": "Which option?" }),
            "hook",
            now_ms,
        )
        .unwrap();
    in_band(
        "question_held",
        f.core.next_deadline().expect("question_held deadline"),
        Duration::from_millis(1000),
    );

    // 3. `queue.hide_over` (HOOK_EXPECTED_MS = 4000ms) + S2 past-due does not return 0
    let mut f = seat("dl-hide", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let now_ms = queue::now_ms();
    let cid = "claude-hide-1";
    f.core
        .queue
        .register(cid, AgentKind::Claude, now_ms)
        .unwrap();
    f.core
        .queue
        .observe(
            cid,
            "PreToolUse",
            &serde_json::json!({ "tool_name": "Bash", "tool_input": {"command": "ls"} }),
            "hook",
            now_ms,
        )
        .unwrap();
    f.core
        .queue
        .screen(
            cid,
            queue::Kind::Permission,
            "Allow Bash?".into(),
            vec![queue::Choice {
                label: "Yes".into(),
                keys: vec!["1".into()],
                changes_settings: false,
            }],
            now_ms,
        )
        .unwrap();
    in_band(
        "hide_over",
        f.core.next_deadline().expect("hide_over deadline"),
        Duration::from_millis(4000),
    );
    assert!(
        f.core.queue.next_hide_deadline(now_ms + 4000).is_none(),
        "S2: past-due hook_hidden must not return Duration::ZERO and pin TICK"
    );

    // 4. `closing` (CLOSE_UNDO_MS = 10s)
    let mut f = seat("dl-closing", AgentKind::Claude, &claude_box(""));
    f.core.entries.get_mut(&f.id).unwrap().meta.state = SessionState::Exited;
    f.core.entries.get_mut(&f.id).unwrap().pty = None;
    f.core
        .handle(Request::Session(crate::api::SessionReq::Close {
            id: f.id.clone(),
        }))
        .unwrap();
    in_band(
        "closing",
        f.core.next_deadline().expect("closing deadline"),
        Duration::from_millis(CLOSE_UNDO_MS),
    );

    // 6. `typing_until` (5s), `direct_until` (60s), and `retry_at` (12s) with queued send
    let mut f = seat("dl-typing", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    typing(&mut f);
    assert!(
        f.core.next_deadline().is_none(),
        "typing_until without queued send adds no deadline"
    );
    let queued = agent_line(&mut f, "queued line");
    in_band(
        "typing_until",
        f.core.next_deadline().expect("typing_until deadline"),
        TYPING_QUIET,
    );
    f.core.entries.get_mut(&f.id).unwrap().delivery.typing_until = None;
    let base = Instant::now();
    f.core.entries.get_mut(&f.id).unwrap().delivery.direct_until = Some(base + DIRECT_QUIET);
    in_band(
        "direct_until",
        f.core.next_deadline().expect("direct_until deadline"),
        DIRECT_QUIET,
    );
    let retry_wait = Duration::from_secs(12);
    f.core
        .send_meta
        .retry_at
        .insert(queued.id.clone(), base + retry_wait);
    in_band(
        "retry_at",
        f.core.next_deadline().expect("retry_at deadline"),
        retry_wait,
    );

    // 7. `card_due`, `at_box` (S1), `own_folder_since` (S1)
    let mut f = seat("dl-entry-timers", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let card_wait = Duration::from_millis(800);
    let base = Instant::now();
    f.core.entries.get_mut(&f.id).unwrap().card_due = Some((base + card_wait, Some(1)));
    in_band(
        "card_due",
        f.core.next_deadline().expect("card_due deadline"),
        card_wait,
    );
    f.core.entries.get_mut(&f.id).unwrap().card_due = None;
    f.core.entries.get_mut(&f.id).unwrap().observer.at_box = Some(Instant::now());
    in_band(
        "at_box",
        f.core.next_deadline().expect("at_box deadline"),
        Duration::from_millis(REREAD_STILL_MS),
    );
    f.core.entries.get_mut(&f.id).unwrap().observer.at_box = None;
    let obs = &mut f.core.entries.get_mut(&f.id).unwrap().observer;
    obs.own_folder = Some(Instant::now());
    obs.own_folder_since = Some(Instant::now());
    in_band(
        "own_folder_since",
        f.core.next_deadline().expect("own_folder_since deadline"),
        Duration::from_secs(1),
    );

    // 8. `homing` (CLEAR_SHOWS = 1500ms)
    let mut f = seat("dl-homing", AgentKind::Claude, &claude_box("my draft"));
    f.core.tick().unwrap();
    let off = f.core.entries[&f.id].observer.output_offset;
    f.core.home_drafts.home_ask.insert(f.id.clone());
    f.core.home_drafts.home_quiet.insert(
        f.id.clone(),
        (
            off,
            Instant::now() - SWITCH_SETTLE - Duration::from_millis(20),
        ),
    );
    f.core.deliver().unwrap();
    assert!(
        f.core.home_drafts.homing.contains_key(&f.id),
        "homing started"
    );
    in_band(
        "homing",
        f.core.next_deadline().expect("homing deadline"),
        home::CLEAR_SHOWS,
    );

    // 9. `pending_enter` (M1: SETTLE = 3s un-echoed, SWITCH_SETTLE = 100ms once echoed)
    let mut f = seat("dl-pending-enter", AgentKind::Claude, &claude_box(""));
    f.core.tick().unwrap();
    let off = f.core.entries[&f.id].observer.output_offset;
    let now = Instant::now();
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .delivery
        .pending_enter = Some(PendingEnter {
        send: "s-pe".into(),
        input: Default::default(),
        offset: off,
        written: now,
        last: off,
        quiet: now,
        held: false,
        over_suggestion: false,
    });
    in_band(
        "pending_enter (no echo)",
        f.core.next_deadline().expect("pending_enter deadline"),
        SETTLE,
    );
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .output_offset = off + 5;
    let d_echo = f
        .core
        .next_deadline()
        .expect("pending_enter echoed deadline");
    assert!(
        d_echo <= SWITCH_SETTLE,
        "pending_enter echoed quiet deadline {d_echo:?} > {SWITCH_SETTLE:?}"
    );

    // 10. `submitted` (M1: SUBMIT_CHECK = 2s) and open L6-2 `CONTRACTS` (INFLIGHT_IDLE = 15s)
    let mut f = seat("dl-contract", AgentKind::Claude, &claude_box("hello world"));
    f.core.tick().unwrap();
    f.core.entered(&f.id, "send-dl-1", "hello world", true);
    in_band(
        "submitted",
        f.core.next_deadline().expect("submitted deadline"),
        SUBMIT_CHECK,
    );
    // Drop `submitted` so the underlying L6-2 contract deadline (`INFLIGHT_IDLE = 15s`) is observed directly.
    f.core.entries.get_mut(&f.id).unwrap().delivery.submitted = None;
    in_band(
        "contract",
        f.core.next_deadline().expect("contract deadline"),
        INFLIGHT_IDLE,
    );
    f.core
        .age_contract("send-dl-1", INFLIGHT_IDLE + Duration::from_millis(50));
    f.core.deliver().unwrap();
    assert!(
        !deliver::has_contracts(&f.core.home),
        "expired contract resolved on deliver()"
    );
}

/// L6-3 (M1): no-echo Enter with zero output after paste. `FastWindow` expires at T+2s while `submitted`'s
/// Enter-again check is due at T+2.1s. Without `submitted` in `next_deadline()`, the core would sleep the full
/// `IDLE_TICK` (2s) and retry ~2s late (~4s). With `next_deadline()`, the retry Enter lands within `SUBMIT_CHECK + TICK`.
#[test]
fn no_echo_submitted_retry_fires_on_time_without_output() {
    use std::time::{Duration, Instant};
    let mut f = seat(
        "m1-no-echo-enter",
        AgentKind::Claude,
        &claude_box("hello world"),
    );
    f.core.tick().unwrap();
    // Simulate paste echo at T = now - 150ms, Enter written at T + 150ms = now (no further output, no wake ring).
    let paste_at = Instant::now() - Duration::from_millis(150);
    let fast = crate::server::FastWindow::new(paste_at, crate::pty::output_seq());
    let enter_at = Instant::now();
    f.core
        .entered(&f.id, "send-m1-no-echo", "hello world", true);
    let mut next_dl = f.core.next_deadline();
    let deadline = enter_at + SUBMIT_CHECK + Duration::from_secs(3);
    let mut retried_at = None;
    let got_path = f.home.join("got");
    while Instant::now() < deadline {
        let now = Instant::now();
        let period = if now < fast.until() {
            crate::server::TICK
        } else {
            next_dl
                .unwrap_or(crate::server::IDLE_TICK)
                .clamp(crate::server::TICK, crate::server::IDLE_TICK)
        };
        std::thread::sleep(period);
        f.core.tick().unwrap();
        next_dl = f.core.next_deadline();
        if fs::read(&got_path).unwrap_or_default().contains(&b'\r') {
            retried_at = Some(enter_at.elapsed());
            break;
        }
    }
    let elapsed = retried_at.expect("verify_submits never wrote retry Enter");
    let limit = SUBMIT_CHECK + Duration::from_millis(250);
    assert!(
        elapsed >= SUBMIT_CHECK && elapsed <= limit,
        "no-echo Enter-again fired after {elapsed:?}, expected within [{SUBMIT_CHECK:?}, {limit:?}]"
    );
}

// Claude draws a suggested next prompt faint in its empty box (`/compact` after a turn); a key replaces it. The gap rule
// reads that box as empty, so the line goes in; read as typed words, the suggestion and the line were refused together
// as a slash command, and the line failed unseen.
fn faint(text: &str) -> String {
    format!("\x1b[2m{text}\x1b[22m")
}
/// A row of session `f` with `content`, `keys` and `submit` from the seat itself, written now.
fn write_row(f: &mut Flood, content: &str, keys: &[&str], submit: bool) -> Result<bool, String> {
    let id = f.id.clone();
    let keys = keys.iter().map(|k| k.to_string()).collect();
    let row = f
        .core
        .begin_send(&id, &id, content.into(), keys, submit, "attempting")
        .unwrap();
    let row = role_skills::headed(&mut f.core, &id, row).unwrap();
    f.core.write_send(&id, &row)
}
fn slash_refused(result: Result<bool, String>) {
    let refused = result.unwrap_err();
    assert!(refused.contains("slash command refused"), "{refused}");
}
/// A Claude seat whose screen shows `before`; once input reaches it, it draws `after` (its redraw).
fn redrawing_seat(name: &str, before: &str, after: &str) -> Flood {
    let body = "cat > got <&0 &\ncat burst\nwhile [ ! -s got ]; do sleep 0.02; done\nsleep 0.1\ncat after\n";
    let mut f = flood_script(name, before.as_bytes(), body);
    fs::write(f.home.join("after"), after).unwrap();
    wait_end(&f, before.len());
    f.core.tick().unwrap();
    f
}
/// Ticks until the pending Enter is gone, at most 2 s: inside the settle time, so never the deadline's Enter.
fn tick_until_entered(f: &mut Flood) {
    let start = std::time::Instant::now();
    while f.core.entries[&f.id].delivery.pending_enter.is_some() && start.elapsed().as_secs() < 2 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        f.core.tick().unwrap();
    }
}
/// The pending Enter's settle time has passed; one pass decides it.
fn past_deadline(f: &mut Flood) {
    let id = f.id.clone();
    f.core
        .entries
        .get_mut(&id)
        .unwrap()
        .delivery
        .pending_enter
        .as_mut()
        .unwrap()
        .written -= SETTLE * (PASTE_WAIT + 1);
    f.core.flush_enters().unwrap();
    assert!(
        f.core.entries[&id].delivery.pending_enter.is_none(),
        "decided"
    );
}

#[test]
fn faint_compact_suggestion_does_not_block_a_worker_wake() {
    // The agent draws the paste in its box once it reads it, as Claude does.
    let mut f = redrawing_seat(
        "faint-wake",
        &claude_box(&faint("/compact")),
        &claude_box("worker w1 done"),
    );
    assert!(f.core.entries[&f.id].observer.screen.composer_faint());
    let line = agent_line(&mut f, "worker w1 done");
    assert_eq!(
        status(&f, &line.id),
        "attempting",
        "pasted, its Enter waits"
    );
    tick_until_entered(&mut f);
    assert_eq!(
        got(&f),
        [paste_1085("worker w1 done"), b"\r".to_vec()].concat()
    );
    assert_eq!(status(&f, &line.id), "delivered");
    assert_eq!(send_row(&f, &line.id).settle, None, "sent on the redraw");
}

#[test]
fn faint_model_suggestion_with_bare_enter_is_still_refused() {
    let mut f = seat(
        "faint-enter",
        AgentKind::Claude,
        &claude_box(&faint("/model")),
    );
    // Enter alone on a suggestion may take it: the row reads as typed.
    slash_refused(write_row(&mut f, "", &["enter"], false));
    slash_refused(write_row(&mut f, "", &[], true));
    slash_refused(write_row(&mut f, " \u{200b}", &[], true));
    // Combining marks alone draw nothing of their own.
    slash_refused(write_row(&mut f, "\u{301}", &[], true));
    slash_refused(write_row(&mut f, " \u{301}", &[], true));
    // A line that is itself a command stays refused over a suggestion.
    slash_refused(write_row(&mut f, "/model opus", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn typed_model_text_with_agent_message_is_still_held_or_refused() {
    let mut f = seat("typed-model", AgentKind::Claude, &claude_box("/model"));
    assert!(!f.core.entries[&f.id].observer.screen.composer_faint());
    let line = agent_line(&mut f, "worker w1 done");
    f.core.flush_delivery().unwrap();
    assert_eq!(
        status(&f, &line.id),
        "queued",
        "typed words in the box hold it"
    );
    // Written past the hold, the typed command still refuses it.
    slash_refused(write_row(&mut f, "worker w1 done", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn partly_faint_row_keeps_the_slash_guard() {
    // Typed `/mo`, the rest of the command drawn faint as a completion.
    let box_row = format!("/mo{}", faint("del"));
    let mut f = seat("part-faint", AgentKind::Claude, &claude_box(&box_row));
    assert!(!f.core.entries[&f.id].observer.screen.composer_faint());
    slash_refused(write_row(&mut f, "worker w1 done", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn faint_suggestion_with_nothing_drawn_drops_the_enter() {
    let mut f = seat(
        "faint-no-echo",
        AgentKind::Claude,
        &claude_box(&faint("/model")),
    );
    assert_eq!(write_row(&mut f, "worker w1 done", &[], true), Ok(true));
    let send = f.core.entries[&f.id]
        .delivery
        .pending_enter
        .as_ref()
        .unwrap()
        .send
        .clone();
    past_deadline(&mut f);
    assert_eq!(
        got(&f),
        paste_1085("worker w1 done"),
        "no Enter on the suggestion"
    );
    assert_eq!(
        send_row(&f, &send).settle.as_deref(),
        Some("enter_dropped_composer")
    );
}

#[test]
fn faint_suggestion_redrawn_with_the_paste_lets_the_enter_go() {
    let mut f = redrawing_seat(
        "faint-redrawn",
        &claude_box(&faint("/model")),
        &claude_box("worker w1 done"),
    );
    assert_eq!(write_row(&mut f, "worker w1 done", &[], true), Ok(true));
    let send = f.core.entries[&f.id]
        .delivery
        .pending_enter
        .as_ref()
        .unwrap()
        .send
        .clone();
    tick_until_entered(&mut f);
    assert_eq!(
        got(&f),
        [paste_1085("worker w1 done"), b"\r".to_vec()].concat()
    );
    assert_eq!(send_row(&f, &send).settle, None, "sent on the redraw");
}

#[test]
fn faint_suggestion_that_starts_the_message_never_releases_the_enter() {
    // Other output arrives (a footer redraw); the box still shows only the suggestion, whose words start the message.
    let mut f = redrawing_seat(
        "faint-prefix",
        &claude_box(&faint("commit this")),
        "\x1b[4;3Hfooter redrawn",
    );
    assert_eq!(
        write_row(&mut f, "commit this and push", &[], true),
        Ok(true)
    );
    tick_until_entered(&mut f);
    assert!(
        !got(&f).contains(&b'\r'),
        "the suggestion is no echo of the paste"
    );
    // A loaded machine may pass the settle time inside the ticks above; the Enter is then dropped already.
    if f.core.entries[&f.id].delivery.pending_enter.is_some() {
        past_deadline(&mut f);
    }
    assert_eq!(got(&f), paste_1085("commit this and push"), "no Enter");
}

#[test]
fn faint_suggestion_without_bracketed_paste_keeps_the_slash_guard() {
    let screen = claude_box(&faint("/model")).replacen("\x1b[?2004h", "", 1);
    let mut f = seat("faint-no-paste", AgentKind::Claude, &screen);
    slash_refused(write_row(&mut f, "worker w1 done", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn faint_suggestion_never_hides_a_command_in_the_message() {
    let mut f = seat(
        "faint-command",
        AgentKind::Claude,
        &claude_box(&faint("/model")),
    );
    slash_refused(write_row(&mut f, " /model opus", &[], true));
    slash_refused(write_row(&mut f, "done\n/model opus", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn an_indented_mark_row_under_the_faint_box_row_is_never_cleared() {
    let screen = format!(
        "\x1b[?2004h\x1b[2J\x1b[H{RULE}{RULE}{RULE}\r\n\u{276f} {}\r\n{RULE}{RULE}{RULE}\r\n  \u{276f} /model\r\n",
        faint("/compact")
    );
    let mut f = seat("faint-indented", AgentKind::Claude, &screen);
    let shown = &f.core.entries[&f.id].observer.screen;
    let (text, at) = (shown.text(), shown.composer_row().unwrap());
    assert_eq!(crate::sessions::send::suggestion_cleared(&text, at), text);
    slash_refused(write_row(&mut f, "worker w1 done", &[], true));
    assert_eq!(got(&f), b"", "nothing written");
}

#[test]
fn a_mark_row_above_the_faint_box_row_is_not_read() {
    let screen = format!(
        "\x1b[?2004h\x1b[2J\x1b[H\u{276f} /model\r\nold output\r\n{RULE}{RULE}{RULE}\r\n\u{276f} {}\r\n{RULE}{RULE}{RULE}\r\n  footer\r\n",
        faint("/compact")
    );
    let mut f = seat("faint-transcript", AgentKind::Claude, &screen);
    let shown = &f.core.entries[&f.id].observer.screen;
    let (text, at) = (shown.text(), shown.composer_row().unwrap());
    assert_eq!(at, 3, "the bottom mark row");
    let cleared = crate::sessions::send::suggestion_cleared(&text, at);
    assert_eq!(
        cleared.lines().nth(at),
        Some("\u{276f}"),
        "the mark is kept"
    );
    assert_eq!(cleared.lines().next(), Some("\u{276f} /model"));
    assert_eq!(write_row(&mut f, "worker w1 done", &[], true), Ok(true));
}

#[test]
fn faint_suggestion_drawn_after_the_settle_time_still_gets_its_enter() {
    // A loaded machine: the agent draws the paste only after the settle time.
    let mut f = redrawing_seat(
        "faint-slow",
        &claude_box(&faint("/model")),
        &claude_box("worker w1 done"),
    );
    assert_eq!(write_row(&mut f, "worker w1 done", &[], true), Ok(true));
    let id = f.id.clone();
    f.core
        .entries
        .get_mut(&id)
        .unwrap()
        .delivery
        .pending_enter
        .as_mut()
        .unwrap()
        .written -= SETTLE + SETTLE / 6;
    // The draw is not read yet: this pass sees no echo past the settle time.
    f.core.flush_enters().unwrap();
    assert!(
        f.core.entries[&id].delivery.pending_enter.is_some(),
        "waits for a slow draw"
    );
    tick_until_entered(&mut f);
    assert_eq!(
        got(&f),
        [paste_1085("worker w1 done"), b"\r".to_vec()].concat()
    );
}

#[test]
fn an_owner_prompt_over_a_faint_suggestion_keeps_the_deadline_enter() {
    let mut f = seat(
        "faint-owner",
        AgentKind::Claude,
        &claude_box(&faint("/compact")),
    );
    let mine = owner_prompt(&mut f, "my words");
    f.core.flush_delivery().unwrap();
    assert!(
        !f.core.entries[&f.id]
            .delivery
            .pending_enter
            .as_ref()
            .unwrap()
            .over_suggestion,
        "the owner's send reads the row as before"
    );
    past_deadline(&mut f);
    assert_eq!(got(&f), [paste_1085("my words"), b"\r".to_vec()].concat());
    assert_eq!(status(&f, &mine.id), "delivered");
}

#[test]
fn faint_vim_suggestion_accepts_paste_but_refuses_bare_enter() {
    let screen = claude_box(&faint("/model"))
        .replace('❯', ">")
        .replace("footer", "-- INSERT --");
    let mut f = seat("faint-vim", AgentKind::Claude, &screen);
    slash_refused(write_row(&mut f, "", &["enter"], false));
    assert_eq!(got(&f), b"");
    assert_eq!(write_row(&mut f, "worker done", &[], true), Ok(true));
}

/// The Enter of a message was dropped, the core cleared its copy, and Claude draws `suggestion` in the empty box: the
/// message goes again once, and the next one after it. Read as words, the suggestion got Ctrl+U on every pass and held
/// both.
fn suggestion_after_a_dropped_enter(name: &str, owner: bool, suggestion: &str) {
    let mut f = seat(name, AgentKind::Claude, &claude_box(""));
    let sender = if owner { "user".into() } else { f.id.clone() };
    let first = failed_send_tests::dropped(&mut f, &sender, "first line");
    f.core.flush_delivery().unwrap();
    let cleared = [paste_1085("first line"), b"\x15\x15\x15".to_vec()].concat();
    assert_eq!(got(&f), cleared, "the copy is cleared first");
    failed_send_tests::draw(&mut f, AgentKind::Claude, &[suggestion]);
    assert!(f.core.entries[&f.id].observer.screen.composer_faint());
    let next = match owner {
        true => owner_prompt(&mut f, "next line"),
        false => agent_line(&mut f, "next line"),
    };
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    let again = [cleared, paste_1085("first line")].concat();
    assert_eq!(
        String::from_utf8_lossy(&got(&f)),
        String::from_utf8_lossy(&again),
        "one more paste, no more Ctrl+U"
    );
    failed_send_tests::draw(&mut f, AgentKind::Claude, &["first line"]);
    echoed_paste(&mut f);
    enter_1085(&mut f);
    assert_eq!(status(&f, &first), "delivered");
    turn_ends(&mut f);
    failed_send_tests::draw(&mut f, AgentKind::Claude, &[suggestion]);
    for _ in 0..3 {
        f.core.flush_delivery().unwrap();
    }
    assert_eq!(
        String::from_utf8_lossy(&got(&f)),
        String::from_utf8_lossy(&[again, b"\r".to_vec(), paste_1085("next line")].concat())
    );
    assert_eq!(status(&f, &next.id), "attempting");
}
#[test]
fn a_faint_suggestion_after_a_dropped_enter_holds_no_agent_line() {
    suggestion_after_a_dropped_enter("drop-faint", false, &faint("/compact"));
}
#[test]
fn a_grey_suggestion_after_a_dropped_enter_holds_no_owner_prompt() {
    let grey = "\x1b[38;2;95;95;95mcommit this\x1b[39m";
    suggestion_after_a_dropped_enter("drop-grey", true, grey);
}
/// Drops the Enter of `text`, lets the core clear its copy and draws `suggestion`; what the agent got so far.
fn cleared_under(f: &mut Flood, owner: bool, text: &str, suggestion: &str) -> Vec<u8> {
    let sender = if owner { "user".into() } else { f.id.clone() };
    failed_send_tests::dropped(f, &sender, text);
    f.core.flush_delivery().unwrap();
    failed_send_tests::draw(f, AgentKind::Claude, &[suggestion]);
    let cleared = [paste_1085(text), b"\x15\x15\x15".to_vec()].concat();
    assert_eq!(got(f), cleared, "the copy is cleared first");
    cleared
}
#[track_caller]
fn passes_give(f: &mut Flood, want: &[&[u8]], why: &str) {
    for _ in 0..4 {
        f.core.flush_delivery().unwrap();
    }
    assert_eq!(
        String::from_utf8_lossy(&got(f)),
        String::from_utf8_lossy(&want.concat()),
        "{why}"
    );
}
/// The suggestion's words start the dropped message, or are all of it: no copy of the core's.
#[test]
fn a_suggestion_with_the_words_of_the_dropped_message_is_not_its_copy() {
    for (n, text) in ["commit this", "commit this and push"]
        .into_iter()
        .enumerate()
    {
        for owner in [false, true] {
            let mut f = seat(
                &format!("same-{n}-{owner}"),
                AgentKind::Claude,
                &claude_box(""),
            );
            let cleared = cleared_under(&mut f, owner, text, &faint("commit this"));
            passes_give(&mut f, &[&cleared, &paste_1085(text)], text);
        }
    }
}
#[test]
fn a_later_message_never_overtakes_a_dropped_one_with_the_suggestions_words() {
    for owner in [false, true] {
        let mut f = seat(
            &format!("overtake-{owner}"),
            AgentKind::Claude,
            &claude_box(""),
        );
        let text = "commit this and push";
        let cleared = cleared_under(&mut f, owner, text, &faint("commit this"));
        let next = match owner {
            true => owner_prompt(&mut f, "next line"),
            false => agent_line(&mut f, "next line"),
        };
        let again = [cleared, paste_1085(text)].concat();
        passes_give(&mut f, &[&again], "the dropped message first");
        assert_eq!(status(&f, &next.id), "queued");
        failed_send_tests::draw(&mut f, AgentKind::Claude, &[text]);
        echoed_paste(&mut f);
        enter_1085(&mut f);
        turn_ends(&mut f);
        failed_send_tests::draw(&mut f, AgentKind::Claude, &[&faint("commit this")]);
        let want: [&[u8]; 3] = [&again, b"\r", &paste_1085("next line")];
        passes_give(&mut f, &want, "then the next one");
    }
}
/// The owner typed a key that Claude has not drawn yet: the grey row is old, and nothing goes behind or over the key.
#[test]
fn a_key_not_drawn_yet_holds_the_dropped_message_under_a_suggestion() {
    for (n, text) in ["first line", "commit this and push"]
        .into_iter()
        .enumerate()
    {
        for owner in [false, true] {
            let mut f = seat(
                &format!("key-{n}-{owner}"),
                AgentKind::Claude,
                &claude_box(""),
            );
            let cleared = cleared_under(&mut f, owner, text, &faint("commit this"));
            f.core.handle(text_request(&f, "x", false, &[])).unwrap();
            passes_give(&mut f, &[&cleared, b"x"], text);
        }
    }
}
/// The Enter of `text` is dropped while Claude still shows an old suggestion: the core never saw its paste in the box.
fn dropped_undrawn(f: &mut Flood, owner: bool, text: &str) -> String {
    let sender = if owner { "user".into() } else { f.id.clone() };
    let row = failed_send_tests::pasted(f, &sender, text, &[&faint("commit this")]);
    failed_send_tests::drop_enter(f);
    assert_eq!(got(f), paste_1085(text));
    row
}
/// A copy that Claude never drew: how many Ctrl+U would clear it is a guess. Nothing is cleared, nothing is pasted
/// again or behind it, and the message is stopped after its wait.
fn never_drawn(name: &str, text: &str) {
    for owner in [false, true] {
        let mut f = seat(
            &format!("{name}-{owner}"),
            AgentKind::Claude,
            &claude_box(""),
        );
        let row = dropped_undrawn(&mut f, owner, text);
        let next = match owner {
            true => owner_prompt(&mut f, "next line"),
            false => agent_line(&mut f, "next line"),
        };
        passes_give(&mut f, &[&paste_1085(text)], name);
        assert_eq!(status(&f, &row), "queued");
        let now = std::time::Instant::now();
        let long_ago = now - CLEAN_WAIT - std::time::Duration::from_secs(1);
        let waits = &mut f.core.send_meta.clean_wait;
        waits.insert(row.clone(), (long_ago, now));
        passes_give(&mut f, &[&paste_1085(text)], name);
        match owner {
            true => assert_eq!(failed_send_tests::stopped(&f), [row]),
            false => assert_eq!(status(&f, &row), "failed"),
        }
        assert_eq!(status(&f, &next.id), "queued");
    }
}
#[test]
fn a_paste_never_drawn_is_not_cleared_and_not_sent_again() {
    never_drawn("undrawn-line", "first line");
    never_drawn("undrawn-long", "a long line ".repeat(20).trim_end());
}
#[test]
fn a_paste_with_a_line_break_at_its_end_never_drawn_is_not_sent_again() {
    never_drawn("undrawn-break", "first line\n");
}
#[test]
fn a_paste_of_three_lines_never_drawn_is_not_cleared_and_not_sent_again() {
    never_drawn("undrawn-three", "a\nb\nc");
}
/// A Backspace before the retry changes the words that the core counts, not the fact that a copy may be in the box.
#[test]
fn a_backspace_does_not_free_a_paste_that_was_never_drawn() {
    for owner in [false, true] {
        let name = format!("undrawn-backspace-{owner}");
        let mut f = seat(&name, AgentKind::Claude, &claude_box(""));
        let text = "first line\n";
        let row = dropped_undrawn(&mut f, owner, text);
        let keys = Request::Session(crate::api::SessionReq::AgentKeys {
            id: f.id.clone(),
            keys: vec!["backspace".into()],
        });
        f.core.handle(keys).unwrap();
        passes_give(&mut f, &[&paste_1085(text), b"\x7f"], &name);
        assert_eq!(status(&f, &row), "queued");
    }
}
/// The dropped copy and its retry count together to the 64 KiB of composed input: exactly two times 32 KiB fit.
#[test]
fn a_message_of_32_kib_goes_again_into_a_blank_box() {
    for owner in [false, true] {
        let name = format!("retry-32k-{owner}");
        let mut f = seat(&name, AgentKind::Claude, &claude_box(""));
        let sender = if owner { "user".into() } else { f.id.clone() };
        let text = "a".repeat(32768);
        let row = failed_send_tests::pasted(&mut f, &sender, &text, &[""]);
        failed_send_tests::drop_enter(&mut f);
        f.core.flush_delivery().unwrap();
        assert_eq!(status(&f, &row), "attempting", "{name}");
        assert!(got(&f) == paste_1085(&text).repeat(2), "{name}: two pastes");
    }
}
/// Another sender's words without Enter, not drawn yet either: they are never cleared, and nothing goes in behind them.
#[test]
fn words_without_enter_under_a_suggestion_are_neither_cleared_nor_pasted_over() {
    for owner in [false, true] {
        for drawn in [false, true] {
            let name = format!("draft-{owner}-{drawn}");
            let mut f = seat(&name, AgentKind::Claude, &claude_box(""));
            let before = if drawn {
                cleared_under(&mut f, owner, "first line", &faint("commit this"))
            } else {
                dropped_undrawn(&mut f, owner, "first line");
                paste_1085("first line")
            };
            assert_eq!(write_row(&mut f, "draft", &[], false), Ok(false));
            passes_give(&mut f, &[&before, b"draft"], &name);
        }
    }
}
#[test]
fn only_a_wholly_grey_claude_row_is_an_empty_box() {
    let mut f = seat("grey-rows", AgentKind::Claude, &claude_box(""));
    let id = f.id.clone();
    let grey = |text: &str| format!("\x1b[38;5;240m{text}\x1b[39m");
    let cases: [(&[String], bool); 11] = [
        (&[faint("/compact")], true),
        (&[grey("commit this")], true),
        (&[faint("commit this"), String::new()], true),
        (&["/compact".into()], false),
        (&[format!("/mo{}", faint("del"))], false),
        (&[faint("commit this"), "typed below".into()], false),
        // The limit: a suggestion on two rows reads as text.
        (&[faint("commit this"), faint("and push")], false),
        // Marks of the owner's own paste or picture, whatever their colour.
        (&[faint("[Pasted text #1 +20 lines]")], false),
        (&[grey("[Pasted text #1]")], false),
        (&[faint("[Image #1]")], false),
        (&[grey("[Image #1] look at this")], false),
    ];
    for (rows, empty) in cases {
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        failed_send_tests::draw(&mut f, AgentKind::Claude, &rows);
        assert_eq!(f.core.box_empty(&id), empty, "{rows:?}");
    }
    // Codex keeps its own rule.
    f.core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Codex;
    failed_send_tests::draw(&mut f, AgentKind::Codex, &[&faint("commit this")]);
    assert!(!f.core.box_empty(&id));
}

fn reviewer_fixture(auto: bool) -> Flood {
    let f = seat(
        &crate::store::new_id().unwrap(),
        AgentKind::Claude,
        &claude_box(""),
    );
    let home = &f.home;
    let id = f.id.clone();
    let ledger = crate::ledger::Ledger::open(home);
    let (t, _) = ledger.make(home, None, "review", &[], false, 1).unwrap();
    ledger
        .seat_on(&t.id, &id, "reader", None, 1, &|_| true)
        .unwrap();
    ledger.set_place(home, None, None, Some(auto)).unwrap();
    let task = ledger.of_seat(&id).unwrap();
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            let s = &mut t.seats[0];
            s.writes = false;
            s.verdict = Some(true);
            s.brief_delivery = Some(
                serde_json::from_value(serde_json::json!({"revision":"pin","acked":false}))
                    .unwrap(),
            );
            Ok(true)
        })
        .unwrap();
    f
}

#[test]
fn board_review_failover_delivers_with_auto_off() {
    let mut f = reviewer_fixture(false);
    let ledger = crate::ledger::Ledger::open(&f.home);
    let task = ledger.of_seat(&f.id).unwrap();
    let Ok(Reply::Agent { session }) =
        f.core
            .handle(Request::Session(crate::api::SessionReq::AgentGet {
                id: f.id.clone(),
            }))
    else {
        panic!("missing reviewer")
    };
    crate::sessions::failover::send_continuation_line(&mut f.core, &session, &task, "", None);
    let moved = ledger.of_seat(&f.id).unwrap();
    let delivery = moved.seats[0].brief_delivery.as_ref().unwrap();
    let send = delivery.send.as_deref().expect("review brief queued");
    f.core.finish_send(&f.id, send, "delivered").unwrap();
    assert!(ledger.of_seat(&f.id).unwrap().seats[0].briefed);
}

fn check_review_delivery(auto: bool, restart: bool) {
    let mut f = reviewer_fixture(auto);
    let id = f.id.clone();
    let core = &mut f.core;
    let ledger = crate::ledger::Ledger::open(&f.home);
    let task = ledger.of_seat(&id).unwrap();
    let send = if auto {
        core.core_line(&id, CORE_LINE.into())
    } else {
        crate::sessions::review_line(core, &id, CORE_LINE.into())
    }
    .unwrap()
    .unwrap();
    assert_eq!(send.status, "attempting");
    crate::ledger::round::record(&ledger, &task.id, &id, &send).unwrap();
    if restart {
        core.core_rows.clear();
    } else {
        assert!(core.core_rows.contains(&send.id));
    }
    core.finish_send(&id, &send.id, "delivered").unwrap();
    let t = ledger.of_seat(&id).unwrap();
    let verdict = crate::ledger::Review {
        by: id,
        name: "Reader".into(),
        pass: true,
        lead: false,
        at: 3,
        note: String::new(),
        revision: "pin".into(),
    };
    let credited = crate::ledger::round::valid(&t, &verdict);

    assert!(credited);
}
#[test]
fn regression_attempting_brief() {
    check_review_delivery(true, false)
}
#[test]
fn regression_restart_brief() {
    check_review_delivery(true, true)
}
#[test]
fn regression_explicit_brief() {
    check_review_delivery(false, false)
}

#[test]
fn grey_hint_releases_the_line_only_after_typed_text_is_gone() {
    let mut f = redrawing_seat(
        "grey-hint",
        &claude_box("c\x1b[38;5;240mommit\x1b[m"),
        &claude_box("worker done"),
    );
    let line = agent_line(&mut f, "worker done");
    f.core.flush_delivery().unwrap();
    assert_eq!(status(&f, &line.id), "queued");
    assert_eq!(wait_of(&mut f, &line.id).as_deref(), Some("terminal_text"));
    assert_eq!(got(&f), b"");

    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .screen
        .feed(claude_box("\x1b[38;5;240mcommit\x1b[m").as_bytes());
    f.core.flush_delivery().unwrap();
    assert_eq!(status(&f, &line.id), "attempting");
    tick_until_entered(&mut f);
    assert_eq!(status(&f, &line.id), "delivered");
    assert_eq!(
        got(&f),
        [paste_1085("worker done"), b"\r".to_vec()].concat()
    );
}
