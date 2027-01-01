//! A hand Enter ends the retries of a dropped message: it may have sent the copy the core left in the box.
#[cfg(feature = "measure")]
use super::cases::each_case;
#[cfg(feature = "measure")]
use super::failed_send_tests::join;
use super::failed_send_tests::*;
use super::*;
#[cfg(feature = "measure")]
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const KINDS: [AgentKind; 2] = [AgentKind::Claude, AgentKind::Codex];
const HI: &str = "hi there";

fn send_text(f: &mut Flood, text: &str) -> Response {
    f.core.handle(text_request(f, text, false, &[]))
}
fn send_keys(f: &mut Flood, keys: &[&str]) -> Response {
    stop_keys(f, keys, &[])
}
/// A key of the owner in the terminal, as raw text or as a named key.
fn key(f: &mut Flood, name: &str, raw: bool) {
    let bytes = String::from_utf8(send::key_bytes(name).unwrap()).unwrap();
    let reply = if raw {
        send_text(f, &bytes)
    } else {
        send_keys(f, &[name])
    };
    reply.unwrap();
}
fn turn(f: &mut Flood) {
    hook(f, "UserPromptSubmit");
    f.core.tick().unwrap();
    hook(f, "Stop");
}
/// The box is empty and every wait of the core is over: a row that may go again goes now.
fn rest(f: &mut Flood) {
    let kind = f.core.entries[&f.id].meta.kind;
    quiet(f);
    f.core.send_meta.retry_at.clear();
    for _ in 0..3 {
        draw(f, kind, &[""]);
        f.core.tick().unwrap();
    }
}
/// The owner's last key is long ago.
fn quiet(f: &mut Flood) {
    let delivery = &mut f.core.entries.get_mut(&f.id).unwrap().delivery;
    if delivery.typing_until.is_some() {
        delivery.typing_until = Some(Instant::now());
    }
}
fn count(bytes: &[u8], part: &[u8]) -> usize {
    bytes.windows(part.len()).filter(|w| *w == part).count()
}
/// All that the agent read so far. A mark goes through the same terminal behind it: when the mark is in, every byte
/// before it is in too. A byte that the core writes after this call is not seen, as after `got` and its fixed pause.
fn agent_read(f: &mut Flood) -> Vec<u8> {
    const END: &[u8] = b"\x00read\x00";
    let (file, id) = (f.home.join("got"), f.id.clone());
    let read = || fs::read(&file).unwrap_or_default();
    let before = count(&read(), END);
    crate::pty::write_seat_text(f.core.live(&id).unwrap(), &id, END).unwrap();
    wait_for("the agent reads the mark", &mut || {
        count(&read(), END) > before
    });
    let mut bytes = read();
    while let Some(at) = bytes.windows(END.len()).position(|w| w == END) {
        bytes.drain(at..at + END.len());
    }
    bytes
}
fn pastes(f: &mut Flood, text: &str) -> usize {
    count(&agent_read(f), &paste_1085(text))
}
fn gave_up(f: &Flood) -> u64 {
    drops_named(&f.home, "gave_up")
}
/// The core will not send row `row` again, and it says so where the sender looks.
fn assert_stopped(f: &Flood, row: &str, why: &str) {
    let now = send_row(f, row);
    if now.sender == "user" {
        assert_eq!(now.status, "queued", "{why}");
        assert!(stopped(f).contains(&row.to_string()), "{why}: not stopped");
    } else {
        assert_eq!(now.status, "failed", "{why}");
    }
}
/// Row `row` still goes again by itself.
fn assert_waits(f: &Flood, row: &str, why: &str) {
    assert_eq!(send_row(f, row).status, "queued", "{why}");
    assert!(!stopped(f).contains(&row.to_string()), "{why}: stopped");
}

#[cfg(feature = "measure")]
#[test]
fn drop_left_enter_once() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for case in 0..8 {
            let (raw, turns, owner) = (case & 1 > 0, case & 2 > 0, case & 4 > 0);
            let why = format!("{kind:?} raw={raw} turns={turns} owner={owner}");
            let mut f = seat(&format!("he-once-{n}-{case}"), kind);
            let sender = match owner {
                true => "user".to_string(),
                false => peer(&mut f),
            };
            let row = dropped(&mut f, &sender, HI);
            key(&mut f, "left", raw);
            assert_waits(&f, &row, &why);
            f.core.save().unwrap();
            let before = f.core.revision();
            key(&mut f, "enter", raw);
            assert_stopped(&f, &row, &why);
            assert!(f.core.revision() > before, "{why}: published");
            let unsaved = &f.core.unsaved;
            assert!(unsaved.load(std::sync::atomic::Ordering::SeqCst), "{why}");
            if turns {
                turn(&mut f);
            }
            rest(&mut f);
            let want: [&[u8]; 3] = [&paste_1085(HI), b"\x1b[D", b"\r"];
            assert_eq!(shown(&agent_read(&mut f)), shown(&want.concat()), "{why}");
            assert_stopped(&f, &row, &why);
            assert_eq!((gave_up(&f), recorded(&f.home).person), (1, 1), "{why}");
            if !owner {
                assert_told(&mut f, &sender, &row, UNSURE, "hand");
                continue;
            }
            // What the window reads: the stopped line comes first there, and no other wait is named.
            let meta = &f.core.entries[&f.id].meta;
            let json = serde_json::to_value(f.core.snapshot_session(meta)).unwrap();
            assert_eq!(json["stopped_sends"], serde_json::json!([row]), "{why}");
            assert_eq!(json["send_queue"][0]["status"], "queued", "{why}");
            assert!(json["send_waits"].get(&row).is_none(), "{why}: {json}");
            let cancel = crate::api::ChatReq::CancelSend {
                id: f.id.clone(),
                send: row.clone(),
            };
            f.core.handle(Request::Chat(cancel)).unwrap();
            assert_eq!(send_row(&f, &row).status, "canceled", "{why}");
            assert_eq!(recorded(&f.home).person, 1, "{why}: counted once");
        }
    }
}

#[test]
fn drop_joined() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for (owner, enter) in [(true, true), (false, true), (true, false), (false, false)] {
            let why = format!("{kind:?} owner={owner} enter={enter}");
            let mut f = seat(&format!("he-joined-{n}-{owner}-{enter}"), kind);
            let sender = peer(&mut f);
            let from = if owner { "user" } else { &sender };
            // The joined row was queued first: it leaves the queue from a place before its head.
            let id = f.id.clone();
            let joined = f
                .core
                .begin_send(&sender, &id, "attached".into(), vec![], true, "attempting")
                .unwrap()
                .id;
            let head = pasted(&mut f, from, HI, &[HI]);
            let rows = &mut f.core.joined_rows;
            rows.insert(head.clone(), vec![joined.clone()]);
            drop_enter(&mut f);
            let next = f
                .core
                .begin_send("user", &id, "next".into(), vec![], true, "queued")
                .unwrap()
                .id;
            let reason = if enter {
                key(&mut f, "left", true);
                assert_waits(&f, &head, &why);
                assert_eq!(send_row(&f, &joined).status, "attempting", "{why}");
                key(&mut f, "enter", true);
                "hand"
            } else {
                f.core.send_meta.drops.insert(head.clone(), REPASTES + 1);
                draw(&mut f, kind, &[""]);
                quiet(&mut f);
                f.core.save().unwrap();
                assert_eq!(f.core.deliver(), Ok(true), "{why}: a row ended");
                let unsaved = &f.core.unsaved;
                assert!(unsaved.load(std::sync::atomic::Ordering::SeqCst), "{why}");
                "stopped"
            };
            assert_stopped(&f, &head, &why);
            assert_eq!(send_row(&f, &joined).status, "failed", "{why}");
            assert_eq!(gave_up(&f), 1, "{why}");
            assert_waits(&f, &next, &why);
            turn(&mut f);
            rest(&mut f);
            let sent = agent_read(&mut f);
            assert_eq!(count(&sent, &paste_1085(HI)), 1, "{why}");
            assert_eq!(count(&sent, &paste_1085("next")), 1, "{why}: goes on");
            let mut want = vec![joined];
            want.extend((!owner).then_some(head));
            let mut heard: Vec<String> = told(&mut f, &sender)
                .iter()
                .map(|m| m.body.clone())
                .collect();
            let line = |row: &String| {
                format!("Message {row} to {id}: {UNSURE} ({reason}). It will not be sent again.")
            };
            let mut want: Vec<String> = want.iter().map(line).collect();
            heard.sort();
            want.sort();
            assert_eq!(heard, want, "{why}: each sender is told once");
        }
    }
}

#[test]
fn drop_one_line() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for raw in [true, false] {
            let why = format!("{kind:?} raw={raw}");
            let mut f = seat(&format!("he-line-{n}-{raw}"), kind);
            let (sender, id) = (peer(&mut f), f.id.clone());
            let row = dropped(&mut f, "user", HI);
            key(&mut f, "left", raw);
            send_text(&mut f, "X").unwrap();
            draw(&mut f, kind, &["hi therXe"]);
            quiet(&mut f);
            let line = f
                .core
                .begin_send(&sender, &id, "a line".into(), vec![], true, "queued")
                .unwrap()
                .id;
            for _ in 0..4 {
                f.core.tick().unwrap();
                std::thread::sleep(SWITCH_SETTLE);
            }
            let want: [&[u8]; 3] = [&paste_1085(HI), b"\x1b[D", b"X"];
            assert_eq!(
                shown(&agent_read(&mut f)),
                shown(&want.concat()),
                "{why}: no clear"
            );
            assert!(f.core.home_drafts.homing.is_empty(), "{why}");
            assert!(f.core.home_drafts.drafts_home.is_empty(), "{why}");
            assert_waits(&f, &row, &why);
            key(&mut f, "enter", raw);
            assert_stopped(&f, &row, &why);
            assert_waits(&f, &line, &why);
            turn(&mut f);
            rest(&mut f);
            let sent = agent_read(&mut f);
            assert_eq!(count(&sent, &paste_1085(HI)), 1, "{why}");
            assert_eq!(count(&sent, &paste_1085("a line")), 1, "{why}");
            assert_eq!(count(&sent, b"\x15"), 0, "{why}");
        }
    }
}

const PROCEED: &str = "\x1b[2J\x1b[HDo you want to proceed?\r\n\u{276f} 1. Yes\r\n  2. No\r\n";
/// The question `text` on the screen and its card; `first`: the key of its first choice.
fn card(f: &mut Flood, text: &str, first: Option<&str>) -> String {
    let (id, now) = (f.id.clone(), queue::now_ms());
    let entry = f.core.entries.get_mut(&id).unwrap();
    let screen = &mut entry.observer.screen;
    screen.feed(text.as_bytes());
    let mut asks = screen.detect(entry.meta.kind).unwrap();
    if let Some(key) = first {
        asks.choices[0].keys = vec![key.into()];
    }
    let queue = &mut f.core.queue;
    queue
        .screen(&id, asks.kind, asks.text, asks.choices, now)
        .unwrap();
    queue.items_of(&id)[0].id.clone()
}
fn answer(f: &mut Flood, item: String) -> Response {
    f.core.answer(&item, queue::Answer::AllowOnce, true)
}

#[test]
fn drop_submit_bytes() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        // Enter anywhere in what the hand writes, a report of the terminal in front of it included.
        let texts = [
            "\n",
            "a\rb",
            "x\ny",
            "\x1b[200~x\ny\x1b[201~",
            "\x1b[?1;2c\r",
            "\x1b[<0;1;1M\rx",
        ];
        for (i, text) in texts.into_iter().enumerate() {
            let mut f = seat(&format!("he-bytes-{n}-{i}"), kind);
            let row = dropped(&mut f, "user", HI);
            send_text(&mut f, text).unwrap();
            assert_stopped(&f, &row, &format!("{kind:?} {text:?}"));
        }
        let mut f = seat(&format!("he-bytes-{n}-keys"), kind);
        let row = dropped(&mut f, "user", HI);
        send_keys(&mut f, &["enter", "left"]).unwrap();
        assert_stopped(&f, &row, "keys");
        // The card's own keys.
        let mut f = seat(&format!("he-bytes-{n}-card"), kind);
        let row = dropped(&mut f, "user", HI);
        let item = card(&mut f, PROCEED, Some("enter"));
        answer(&mut f, item).unwrap();
        assert_stopped(&f, &row, "card");
        assert_eq!(
            shown(&agent_read(&mut f)),
            shown(&[&paste_1085(HI)[..], b"\r"].concat())
        );
    }
}
/// The words of a card's answer and then its Enter, each written by a later tick.
#[test]
fn drop_submit_bytes_typed_answer() {
    for live in [true, false] {
        let mut f = seat(&format!("he-typed-{live}"), AgentKind::Claude);
        let (row, id) = (dropped(&mut f, "user", HI), f.id.clone());
        let show = |f: &mut Flood, words: &str| {
            let observer = &mut f.core.entries.get_mut(&id).unwrap().observer;
            let text = format!("\x1b[2J\x1b[HWhich?\r\n  1. Apple\r\n\u{276f} 3. {words}\r\n");
            observer.screen.feed(text.as_bytes());
        };
        let asks = format!(
            "\x1b[2J\x1b[H{RULE}\r\n \u{2610} Fruit\r\nWhich fruit do you want?\r\n\u{276f} 1. Apple\r\n  2. Pear\r\n  3. Type something.\r\n{RULE}\r\n  4. Chat about this\r\nEnter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel\r\n"
        );
        let item = card(&mut f, &asks, None);
        let (index, text) = (2, "plum".into());
        let words = queue::Answer::ChooseWith { index, text };
        f.core.answer(&item, words, false).unwrap();
        show(&mut f, "Type something.");
        f.core.advance_typed();
        assert_waits(&f, &row, "words alone");
        show(&mut f, "plum");
        std::thread::sleep(Duration::from_millis(120));
        let pty = (!live).then(|| f.core.entries.get_mut(&id).unwrap().pty.take().unwrap());
        f.core.advance_typed();
        if let Some(pty) = pty {
            f.core.entries.get_mut(&id).unwrap().pty = Some(pty);
            assert_waits(&f, &row, "no terminal, so nothing went out");
            assert_eq!(gave_up(&f), 0);
        } else {
            assert_stopped(&f, &row, "its Enter");
        }
    }
}
/// Nothing goes out, so nothing is stopped. A write that starts and breaks off may have brought the Enter.
#[test]
fn drop_submit_bytes_refused_or_partial() {
    let refused = |f: &mut Flood, text: String| {
        send::handle_send_text(&mut f.core, f.id.clone(), text, vec![], false).unwrap_err()
    };
    for case in ["long", "none", "ended", "card"] {
        let mut f = seat(&format!("he-refused-{case}"), AgentKind::Claude);
        let sender = peer(&mut f);
        let (row, id) = (dropped(&mut f, &sender, HI), f.id.clone());
        match case {
            "long" => drop(refused(&mut f, format!("{}\r", "x".repeat(65536)))),
            "none" => {
                let pty = f.core.entries.get_mut(&id).unwrap().pty.take();
                refused(&mut f, "\r".into());
                let keys = vec!["enter".into()];
                send::handle_send_keys(&mut f.core, id.clone(), keys, vec![], false).unwrap_err();
                f.core.entries.get_mut(&id).unwrap().pty = pty;
            }
            "ended" => {
                f.core.live(&id).unwrap().stop().unwrap();
                refused(&mut f, "\r".into());
            }
            _ => {
                let item = card(&mut f, PROCEED, Some("enter"));
                let pty = f.core.entries.get_mut(&id).unwrap().pty.take();
                assert_eq!(answer(&mut f, item).unwrap_err(), "session is not running");
                f.core.entries.get_mut(&id).unwrap().pty = pty;
            }
        }
        assert_waits(&f, &row, case);
        assert_eq!(gave_up(&f), 0, "{case}");
        assert!(told(&mut f, &sender).is_empty(), "{case}");
    }
    let mut f = deaf("he-partial");
    let sender = peer(&mut f);
    let rows = [
        dropped(&mut f, "user", HI),
        dropped(&mut f, &sender, "a line"),
    ];
    send_text(&mut f, &format!("{}\r", "x".repeat(8192))).unwrap_err();
    assert_stopped(&f, &rows[0], "partial");
    assert_stopped(&f, &rows[1], "partial");
    assert_eq!(gave_up(&f), 2);
    assert_told(&mut f, &sender, &rows[1], UNSURE, "hand");
}
/// An Enter of `send-keys` waits in the queue behind the dropped row: it stops nothing until it is written. The
/// queue's own prompt, with a line break in it, and that prompt's Enter stop nothing.
#[test]
fn drop_submit_bytes_of_the_queue() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for keys in [true, false] {
            let why = format!("{kind:?} keys={keys}");
            let mut f = seat(&format!("he-queue-{n}-{keys}"), kind);
            let (row, id) = (dropped(&mut f, "user", HI), f.id.clone());
            f.core.send_meta.later_rows.insert(row.clone(), None); // it lets the next one go first
            draw(&mut f, kind, &[""]);
            let text = "one\ntwo";
            let next = if keys {
                let enter = vec!["enter".into()];
                f.core.agent_keys("user", &id, enter, true).map(drop)
            } else {
                f.core.prompt_as_user(&id, text.into()).map(drop)
            };
            next.unwrap();
            assert_waits(&f, &row, &why);
            f.core.deliver().unwrap();
            if keys {
                assert_stopped(&f, &row, &why);
                assert_eq!(count(&agent_read(&mut f), b"\r"), 1, "{why}");
                continue;
            }
            draw(&mut f, kind, &text.split('\n').collect::<Vec<_>>());
            echoed_paste(&mut f);
            enter_1085(&mut f);
            assert_eq!(pastes(&mut f, text), 1, "{why}");
            assert_eq!(
                count(&agent_read(&mut f), b"\r"),
                1,
                "{why}: its Enter went"
            );
            assert_waits(&f, &row, &why);
        }
    }
}

/// No prompt that the agent reports after the Enter says which message it was: the row stays stopped, never delivered.
#[test]
fn drop_no_credit() {
    let prompts = [HI, "please hi there now", "hi", ""];
    for (n, kind) in KINDS.into_iter().enumerate() {
        for (i, prompt) in prompts.into_iter().enumerate() {
            let why = format!("{kind:?} {prompt:?}");
            let mut f = seat(&format!("he-credit-{n}-{i}"), kind);
            let row = dropped(&mut f, "user", HI);
            key(&mut f, "enter", true);
            // Reported, then replayed, then late.
            for _ in 0..3 {
                let submit = SessionReq::Hook {
                    id: f.id.clone(),
                    event: "UserPromptSubmit".into(),
                    payload: serde_json::json!({ "prompt": prompt }),
                };
                f.core.handle(Request::Session(submit)).unwrap();
                f.core.tick().unwrap();
                assert_stopped(&f, &row, &why);
                hook(&mut f, "Stop");
                rest(&mut f);
            }
            assert_stopped(&f, &row, &why);
            let day = recorded(&f.home);
            assert_eq!((day.delivered, day.resent, day.person), (0, 0, 1), "{why}");
            assert_eq!(pastes(&mut f, HI), 1, "{why}");
        }
    }
}

/// What holds no Enter stops nothing: the row goes again as before. The same input and then Enter stops it.
#[cfg(feature = "measure")]
#[test]
fn drop_controls() {
    let controls = [
        "\x1b[D",
        "\x1b[A",
        "\t",
        "\x7f",
        "\x1b",
        "\x03",
        "\x1b[I",
        "\x1b[<0;1;1M",
        "1",
        "x",
    ];
    for (n, kind) in KINDS.into_iter().enumerate() {
        for (i, text) in controls.into_iter().enumerate() {
            for enter in [false, true] {
                let why = format!("{kind:?} {text:?} enter={enter}");
                let mut f = seat(&format!("he-control-{n}-{i}-{enter}"), kind);
                let row = dropped(&mut f, "user", HI);
                send_text(&mut f, text).unwrap();
                assert_waits(&f, &row, &why);
                if enter {
                    key(&mut f, "enter", true);
                }
                turn(&mut f);
                rest(&mut f);
                assert_eq!(pastes(&mut f, HI), if enter { 1 } else { 2 }, "{why}");
                assert_eq!(stopped(&f).len(), usize::from(enter), "{why}");
            }
        }
        // With nothing dropped, a hand Enter holds no message up: it is written in the same request.
        let mut f = seat(&format!("he-control-{n}-plain"), kind);
        key(&mut f, "enter", true);
        let id = f.id.clone();
        f.core.prompt_as_user(&id, HI.into()).unwrap();
        assert_eq!(pastes(&mut f, HI), 1, "{kind:?}");
        assert!(stopped(&f).is_empty());
    }
}

/// The owner recalls a prompt into the box after the turn: the next message waits, and his words are not cleared.
#[test]
fn drop_recall_is_not_cleared() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        let mut f = seat(&format!("he-recall-{n}"), kind);
        let (row, id) = (dropped(&mut f, "user", HI), f.id.clone());
        key(&mut f, "enter", false);
        assert!(!f.core.entries[&id].delivery.has_dropped_copy());
        turn(&mut f);
        draw(&mut f, kind, &[""]);
        f.core.tick().unwrap();
        key(&mut f, "up", false);
        draw(&mut f, kind, &["recalled words"]);
        f.core.prompt_as_user(&id, "next".into()).unwrap();
        for _ in 0..6 {
            f.core.tick().unwrap();
            std::thread::sleep(SWITCH_SETTLE);
        }
        let want: [&[u8]; 3] = [&paste_1085(HI), b"\r", b"\x1b[A"];
        assert_eq!(
            shown(&agent_read(&mut f)),
            shown(&want.concat()),
            "{kind:?}"
        );
        assert_stopped(&f, &row, "recall");
    }
}

/// An open task with auto-advance that the seat is on, so that the core may type its own lines there.
#[cfg(feature = "measure")]
fn on_task(f: &Flood) {
    let ledger = crate::ledger::Ledger::open(&f.home);
    let (task, _) = ledger.make(&f.home, None, "t", &[], false, 1).unwrap();
    ledger
        .seat_on(&task.id, &f.id, "coord", None, 1, &|_| true)
        .unwrap();
    ledger.set_place(&f.home, None, None, Some(true)).unwrap();
}
/// Worker `child` of the seat ends a turn: the core tells the seat, its lead.
fn finish_turn(f: &mut Flood, child: &str) {
    let lead = f.id.clone();
    f.core.grants.parents.insert(child.into(), lead);
    for event in ["UserPromptSubmit", "Stop"] {
        let hook = SessionReq::Hook {
            id: child.into(),
            event: event.into(),
            payload: serde_json::json!({}),
        };
        f.core.handle(Request::Session(hook)).unwrap();
    }
    f.core.wake_parents();
}
/// The seat's task waits for a review by the seat; the core's brief for it is row `send`.
#[cfg(feature = "measure")]
fn review_of(f: &Flood, send: &crate::delivery::Send) -> crate::ledger::Task {
    let ledger = crate::ledger::Ledger::open(&f.home);
    let task = ledger.of_seat(&f.id).unwrap();
    let brief = serde_json::json!({"revision": "pin", "acked": false});
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats[0].writes = false;
            t.seats[0].brief_delivery = Some(serde_json::from_value(brief.clone()).unwrap());
            Ok(true)
        })
        .unwrap();
    crate::ledger::round::record(&ledger, &task.id, &f.id, send).unwrap();
    ledger.of_seat(&f.id).unwrap()
}
/// A line that the core wrote itself has no sender to tell: a hand Enter leaves it its retry.
#[cfg(feature = "measure")]
#[test]
fn drop_wake_line_kept() {
    let mut cases = vec![];
    for kind in KINDS {
        for line in ["wake", "wakes", "core", "memory", "brief", "notice"] {
            for case in 0..6 {
                let (way, busy) = (case % 3, case < 3);
                if line == "wakes" && !busy {
                    continue; // lines are joined in the queue only
                }
                cases.push((kind, line, way, busy));
            }
        }
    }
    assert_eq!(cases.len(), 66);
    each_case(&cases, |&(kind, line, way, busy)| {
        wake_line_kept(kind, line, way, busy)
    });
}
#[cfg(feature = "measure")]
fn wake_line_kept(kind: AgentKind, line: &str, way: usize, busy: bool) {
    let why = format!("{kind:?} {line} way={way} busy={busy}");
    let mut f = seat(&format!("he-kept-{kind:?}-{line}-{way}-{busy}"), kind);
    let id = f.id.clone();
    let workers = [peer(&mut f), peer(&mut f)];
    on_task(&f);
    if busy {
        hook(&mut f, "UserPromptSubmit");
        f.core.tick().unwrap();
    }
    let mut brief = None;
    match line {
        "wake" => finish_turn(&mut f, &workers[0]),
        "wakes" => workers.iter().for_each(|w| finish_turn(&mut f, w)),
        "core" => drop(f.core.core_line(&id, "a nudge".into()).unwrap()),
        "memory" => f.core.memory_line(&id, "a start".into()).unwrap(),
        "brief" => brief = f.core.core_line(&id, "review it".into()).unwrap(),
        _ => drop(f.core.send_line(&id, &id, crate::room::notice(3)).unwrap()),
    }
    if let Some(send) = &brief {
        review_of(&f, send);
    }
    if busy {
        assert!(f.core.entries[&id].delivery.pending_enter.is_none());
        hook(&mut f, "Stop");
        f.core.deliver().unwrap();
    }
    let enter = f.core.entries[&id].delivery.pending_enter.as_ref();
    let row = enter.expect(&why).send.clone();
    let text = send_row(&f, &row).content;
    assert_eq!(text.lines().count(), 1 + usize::from(line == "wakes"));
    draw(&mut f, kind, &text.lines().collect::<Vec<_>>());
    drop_enter(&mut f);
    let ids: Vec<String> = rows(&f).into_iter().map(|r| r.id).collect();
    match way {
        0 => key(&mut f, "enter", true),
        1 => key(&mut f, "enter", false),
        _ => {
            let item = card(&mut f, PROCEED, Some("enter"));
            answer(&mut f, item).unwrap();
        }
    }
    assert_waits(&f, &row, &why);
    turn(&mut f);
    rest(&mut f);
    assert_eq!(pastes(&mut f, &text), 2, "{why}: goes once more");
    draw(&mut f, kind, &text.lines().collect::<Vec<_>>());
    echoed_paste(&mut f);
    enter_1085(&mut f);
    for row in &ids {
        assert_eq!(send_row(&f, row).status, "delivered", "{why}");
    }
    assert_eq!(gave_up(&f), 0, "{why}");
    for worker in &workers {
        let heard = told(&mut f, worker);
        let false_notice = heard.iter().any(|m| m.body.starts_with("Message "));
        assert!(!false_notice, "{why}: {heard:?}");
    }
    if brief.is_some() {
        let task = crate::ledger::Ledger::open(&f.home).of_seat(&id).unwrap();
        assert_eq!(task.seats[0].verdict, None, "{why}");
        assert!(task.seats[0].briefed, "{why}");
    }
}
/// The paste whose Enter is due: its row, and its words.
fn due(f: &Flood) -> (String, String) {
    let enter = f.core.entries[&f.id].delivery.pending_enter.as_ref();
    let row = enter.expect("a paste").send.clone();
    let text = send_row(f, &row).content;
    (row, text)
}
/// The due paste shows in the box and loses its Enter.
fn drop_due(f: &mut Flood) -> (String, String) {
    let (row, text) = due(f);
    let kind = f.core.entries[&f.id].meta.kind;
    draw(f, kind, &text.lines().collect::<Vec<_>>());
    drop_enter(f);
    (row, text)
}
/// The due paste shows in the box and its Enter goes.
fn enter_due(f: &mut Flood) -> String {
    let (row, text) = due(f);
    let kind = f.core.entries[&f.id].meta.kind;
    draw(f, kind, &text.lines().collect::<Vec<_>>());
    echoed_paste(f);
    enter_1085(f);
    assert_eq!(send_row(f, &row).status, "delivered");
    row
}
/// A worker of the seat that ended a turn under the name `label`: the row of its finish line.
fn finished(f: &mut Flood, label: &str) -> String {
    let worker = peer(f);
    f.core.entries.get_mut(&worker).unwrap().meta.label = label.into();
    finish_turn(f, &worker);
    let line = rows(f).into_iter().find(|r| r.sender == worker);
    line.unwrap().id
}
/// The owner attaches the queued line `line` to his prompt, and the paste of both loses its Enter: the prompt's row
/// and the words of the paste.
fn drop_attached(f: &mut Flood, line: &str) -> (String, String) {
    let id = f.id.clone();
    assert_eq!(send_row(f, line).status, "queued");
    f.core.knock_choice(&id, line, Knock::Attach).unwrap();
    hook(f, "Stop");
    f.core.prompt_as_user(&id, HI.into()).unwrap();
    f.core.deliver().unwrap();
    assert_eq!(send_row(f, line).status, "attempting");
    drop_due(f)
}
/// A line of the core that the owner attached to his prompt: his row stops in sight, the line goes again on its own.
/// That is its second try, so it is the last one.
#[test]
fn drop_attached_core_line_kept() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for enter in [true, false] {
            let why = format!("{kind:?} enter={enter}");
            let mut f = seat(&format!("he-attached-{n}-{enter}"), kind);
            hook(&mut f, "UserPromptSubmit");
            f.core.tick().unwrap();
            let line = finished(&mut f, "one");
            let words = send_row(&f, &line).content;
            let (head, text) = drop_attached(&mut f, &line);
            if enter {
                key(&mut f, "enter", true);
            } else {
                f.core.send_meta.drops.insert(head.clone(), REPASTES + 1);
                draw(&mut f, kind, &[""]);
                f.core.deliver().unwrap();
            }
            assert_stopped(&f, &head, &why);
            assert_waits(&f, &line, &why);
            turn(&mut f);
            rest(&mut f);
            assert_eq!(pastes(&mut f, &text), 1, "{why}");
            assert_eq!(pastes(&mut f, &words), 1, "{why}: on its own");
            assert_eq!(drop_due(&mut f).0, line, "{why}");
            assert_eq!(send_row(&f, &line).status, "failed", "{why}: tried twice");
            turn(&mut f);
            rest(&mut f);
            assert_eq!(pastes(&mut f, &words), 1, "{why}: no third try");
        }
    }
}
/// A finish line that was dropped before carries no other line with it: its next drop would end both.
#[test]
fn drop_wake_line_carries_no_other() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        let mut f = seat(&format!("he-alone-{n}"), kind);
        let first = finished(&mut f, "one"); // written at once
        assert_eq!(drop_due(&mut f).0, first, "{kind:?}");
        let second = finished(&mut f, "two");
        assert_waits(&f, &second, "behind it");
        turn(&mut f);
        rest(&mut f);
        let (row, text) = drop_due(&mut f);
        assert_eq!(row, first, "{kind:?}");
        assert_eq!(text.lines().count(), 1, "{kind:?}: {text}");
        assert_eq!(send_row(&f, &first).status, "failed", "{kind:?}");
        assert_waits(&f, &second, "a row of its own");
        // Its own first try and its own retry.
        for _ in 0..2 {
            turn(&mut f);
            rest(&mut f);
            assert_eq!(due(&f).0, second, "{kind:?}");
            let words = send_row(&f, &second).content;
            if pastes(&mut f, &words) == 1 {
                drop_due(&mut f);
                assert_waits(&f, &second, "its own retry");
            }
        }
        assert_eq!(enter_due(&mut f), second, "{kind:?}");
    }
}
/// Nor does a new finish line carry one that was dropped before.
#[test]
fn drop_wake_line_is_not_carried() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        let mut f = seat(&format!("he-carried-{n}"), kind);
        hook(&mut f, "UserPromptSubmit");
        f.core.tick().unwrap();
        let new = finished(&mut f, "new");
        let line = finished(&mut f, "one");
        drop_attached(&mut f, &line);
        key(&mut f, "enter", true);
        for row in [&new, &line] {
            turn(&mut f);
            rest(&mut f);
            let (_, text) = due(&f);
            assert_eq!(text.lines().count(), 1, "{kind:?}: {text}");
            assert_eq!(&enter_due(&mut f), row, "{kind:?}");
        }
    }
}

/// Ctrl+U bytes that the core wrote in each run of `drop_orders` before a hand Enter stopped anything.
#[cfg(feature = "measure")]
const CLEARS: [[usize; 8]; 2] = [[33, 27, 3, 3, 3, 3, 3, 210], [0, 6, 3, 3, 3, 3, 3, 3]];

/// A small fixed generator: a seed names its whole run.
#[cfg(feature = "measure")]
struct Rng(u64);
#[cfg(feature = "measure")]
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}
/// Whether `row` of `drop_orders` is a line that the core wrote itself: a hand Enter never ends it.
#[cfg(feature = "measure")]
fn own_line(row: &crate::delivery::Send) -> bool {
    !row.content.starts_with("row ") && row.content != "attached"
}
#[cfg(feature = "measure")]
#[derive(Default)]
struct Seen {
    /// Rows that a hand Enter stopped.
    stopped: BTreeSet<String>,
    joined: BTreeMap<String, String>,
    /// How often each text was pasted.
    pasted: BTreeMap<String, usize>,
}
#[cfg(feature = "measure")]
impl Seen {
    /// A paste whose Enter is due ends in the same step: dropped, or written.
    fn settle(&mut self, f: &mut Flood, lose: bool, why: &str) {
        let Some(enter) = &f.core.entries[&f.id].delivery.pending_enter else {
            return;
        };
        let row = enter.send.clone();
        assert!(!self.stopped.contains(&row), "{why}: pasted again");
        let text = send_row(f, &row).content;
        *self.pasted.entry(text.clone()).or_default() += 1;
        let kind = f.core.entries[&f.id].meta.kind;
        draw(f, kind, &text.lines().collect::<Vec<_>>());
        if lose {
            drop_enter(f);
        } else {
            echoed_paste(f);
            enter_1085(f);
            draw(f, kind, &[""]);
        }
    }
    fn check(&self, f: &Flood, why: &str) {
        for row in &self.stopped {
            assert_stopped(f, row, why);
        }
        for (joined, head) in &self.joined {
            if self.stopped.contains(head) {
                assert_eq!(send_row(f, joined).status, "failed", "{why}: joined");
            }
        }
    }
}
#[cfg(feature = "measure")]
#[test]
fn drop_orders() {
    let mut cases = vec![];
    for (n, kind) in KINDS.into_iter().enumerate() {
        for (seed, most) in CLEARS[n].into_iter().enumerate() {
            cases.push((kind, seed, most));
        }
    }
    each_case(&cases, |&(kind, seed, most)| {
        let clears = drop_order(kind, seed);
        assert!(clears <= most, "{kind:?} seed={seed}: {clears}");
    });
}
#[cfg(feature = "measure")]
fn drop_order(kind: AgentKind, seed: usize) -> usize {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed as u64 + 1));
    let mut f = seat(&format!("he-orders-{kind:?}-{seed}"), kind);
    let (sender, id) = (peer(&mut f), f.id.clone());
    on_task(&f);
    let mut seen = Seen::default();
    for step in 0..36 {
        // Drawn first, so that a run takes the same steps whatever the core does.
        let (act, a, lose) = (rng.below(15), rng.below(8), rng.below(4) > 0);
        let why = format!("{kind:?} seed={seed} step={step} act={act} a={a}");
        match act {
            0..=2 => {
                let from = if a < 4 { "user" } else { &sender };
                let _ = f.core.send(from, &id, format!("row {step}"), vec![], true);
            }
            3 => {
                let meta = &f.core.send_meta;
                let head = rows(&f).into_iter().find(|r| {
                    let gone = meta.drops.contains_key(&r.id) || meta.retried.contains(&r.id);
                    r.status == "queued" && gone && !meta.spent.contains(&r.id) && !own_line(r)
                });
                if let Some(head) = head.filter(|h| !f.core.joined_rows.contains_key(&h.id)) {
                    if a < 4 {
                        let joined = join(&mut f, &sender, &head.id);
                        seen.joined.insert(joined, head.id);
                    } else {
                        // A line of the core that the owner attached.
                        let line = format!("memory {step}");
                        let core = &mut f.core;
                        let row = core
                            .begin_send(CORE, &id, line, vec![], true, "attempting")
                            .unwrap();
                        core.memory_rows.insert(row.id.clone());
                        core.wake_rows.insert(row.id.clone());
                        core.joined_rows.insert(head.id, vec![row.id]);
                    }
                }
            }
            4 => {
                let keys = ["left", "up", "backspace", "esc"];
                let _ = send_keys(&mut f, &[keys[a as usize % 4]]);
            }
            5 => drop(send_text(
                &mut f,
                ["x", "\x1b[D", "\x1b[I", "1"][a as usize % 4],
            )),
            6 | 7 => {
                let meta = &f.core.send_meta;
                let own: Vec<String> = (rows(&f).into_iter())
                    .filter(|r| own_line(r) && ["queued", "attempting"].contains(&&*r.status))
                    .map(|r| r.id)
                    .collect();
                let due: Vec<String> = (rows(&f).into_iter())
                    .filter(|r| r.status == "queued" && !meta.spent.contains(&r.id))
                    .filter(|r| !own_line(r))
                    .map(|r| r.id)
                    .filter(|r| meta.drops.contains_key(r) || meta.retried.contains(r))
                    .collect();
                let wrote = match a {
                    0 | 1 => send_keys(&mut f, &["enter"]),
                    2 | 3 => send_text(&mut f, "\r"),
                    4 => send_text(&mut f, "a\rb"),
                    5 => send_text(&mut f, "\x1b[200~x\ny\x1b[201~"),
                    6 => send_text(&mut f, &format!("{}\r", "x".repeat(65536))),
                    _ => send_text(&mut f, "x\r"),
                };
                if wrote.is_ok() {
                    seen.stopped.extend(due);
                }
                for row in own {
                    let now = send_row(&f, &row);
                    let waits = ["queued", "attempting"].contains(&&*now.status);
                    assert!(waits, "{why}: ended with nobody told: {now:?}");
                    assert!(!stopped(&f).contains(&row), "{why}");
                }
                if lose {
                    draw(&mut f, kind, &[""]);
                }
            }
            8 => draw(
                &mut f,
                kind,
                &[["", "hi x", "row 1", "his words"][a as usize % 4]],
            ),
            9 => turn(&mut f),
            12..=14 => match a % 4 {
                0 => finish_turn(&mut f, &sender),
                1 => drop(f.core.core_line(&id, format!("core {step}"))),
                2 => drop(f.core.memory_line(&id, format!("memory {step}"))),
                _ => {
                    let notice = crate::room::notice(step + 2);
                    let _ = f.core.send_line(&id, &id, notice);
                }
            },
            _ => {
                quiet(&mut f);
                f.core.send_meta.retry_at.clear();
                f.core.tick().unwrap();
                seen.settle(&mut f, lose, &why);
                std::thread::sleep(SWITCH_SETTLE + Duration::from_millis(20));
                f.core.tick().unwrap();
            }
        }
        seen.settle(&mut f, lose, &why);
        seen.check(&f, &why);
    }
    let why = format!("{kind:?} seed={seed} end");
    let heard = told(&mut f, &sender);
    seen.settle(&mut f, true, &why);
    seen.check(&f, &why);
    let bodies = |row: &String| {
        heard
            .iter()
            .filter(|m| m.body.contains(row.as_str()))
            .count()
    };
    for row in rows(&f).iter().filter(|r| r.sender == sender) {
        if own_line(row) {
            assert_eq!(bodies(&row.id), 0, "{why}: told of a line it did not write");
            continue;
        }
        let head = seen.joined.get(&row.id).unwrap_or(&row.id);
        let due = seen.stopped.contains(head);
        assert!(bodies(&row.id) <= 1, "{why}: told twice");
        assert!(!due || bodies(&row.id) == 1, "{why}: {} not told", row.id);
    }
    let sent = agent_read(&mut f);
    for (text, times) in &seen.pasted {
        assert_eq!(count(&sent, &paste_1085(text)), *times, "{why}: {text}");
    }
    // A restart ends every row that waits: none comes back.
    f.core.save().unwrap();
    let again = Sessions::open(&f.home).unwrap();
    let queue = &again.entries[&id].meta.send_queue;
    assert!(
        queue.iter().all(|r| r.status != "queued"),
        "{why}: {queue:?}"
    );
    count(&sent, b"\x15")
}
