//! A hand Enter ends the retries of a dropped message: it may have sent the copy the core left in the box.
use super::failed_send_tests::*;
use super::*;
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
fn pastes(f: &Flood, text: &str) -> usize {
    count(&got(f), &paste_1085(text))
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
            assert_eq!(shown(&got(&f)), shown(&want.concat()), "{why}");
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
            let sent = got(&f);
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
            assert_eq!(shown(&got(&f)), shown(&want.concat()), "{why}: no clear");
            assert!(f.core.home_drafts.homing.is_empty(), "{why}");
            assert!(f.core.home_drafts.drafts_home.is_empty(), "{why}");
            assert_waits(&f, &row, &why);
            key(&mut f, "enter", raw);
            assert_stopped(&f, &row, &why);
            assert_waits(&f, &line, &why);
            turn(&mut f);
            rest(&mut f);
            let sent = got(&f);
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
            shown(&got(&f)),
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
            let later = Instant::now() + Duration::from_secs(600);
            f.core.send_meta.retry_at.insert(row.clone(), later);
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
                assert_eq!(count(&got(&f), b"\r"), 1, "{why}");
                continue;
            }
            draw(&mut f, kind, &text.split('\n').collect::<Vec<_>>());
            echoed_paste(&mut f);
            enter_1085(&mut f);
            assert_eq!(pastes(&f, text), 1, "{why}");
            assert_eq!(count(&got(&f), b"\r"), 1, "{why}: its Enter went");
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
            assert_eq!(pastes(&f, HI), 1, "{why}");
        }
    }
}

/// What holds no Enter stops nothing: the row goes again as before. The same input and then Enter stops it.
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
                assert_eq!(pastes(&f, HI), if enter { 1 } else { 2 }, "{why}");
                assert_eq!(stopped(&f).len(), usize::from(enter), "{why}");
            }
        }
        // With nothing dropped, a hand Enter holds no message up: it is written in the same request.
        let mut f = seat(&format!("he-control-{n}-plain"), kind);
        key(&mut f, "enter", true);
        let id = f.id.clone();
        f.core.prompt_as_user(&id, HI.into()).unwrap();
        assert_eq!(pastes(&f, HI), 1, "{kind:?}");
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
        assert_eq!(shown(&got(&f)), shown(&want.concat()), "{kind:?}");
        assert_stopped(&f, &row, "recall");
    }
}

/// Ctrl+U bytes that the core wrote in each run of `drop_orders` before a hand Enter stopped anything.
const CLEARS: [[usize; 8]; 2] = [[6, 3, 42, 60, 57, 0, 45, 33], [6, 3, 3, 3, 6, 0, 0, 3]];

/// A small fixed generator: a seed names its whole run.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}
#[derive(Default)]
struct Seen {
    /// Rows that a hand Enter stopped.
    stopped: BTreeSet<String>,
    joined: BTreeMap<String, String>,
    /// How often each row was pasted, and its words.
    pasted: BTreeMap<String, usize>,
    words: BTreeMap<String, String>,
}
impl Seen {
    /// A paste whose Enter is due ends in the same step: dropped, or written.
    fn settle(&mut self, f: &mut Flood, lose: bool, why: &str) {
        let Some(enter) = &f.core.entries[&f.id].delivery.pending_enter else {
            return;
        };
        let row = enter.send.clone();
        assert!(!self.stopped.contains(&row), "{why}: pasted again");
        *self.pasted.entry(row.clone()).or_default() += 1;
        let text = send_row(f, &row).content;
        self.words.insert(row, text.clone());
        let kind = f.core.entries[&f.id].meta.kind;
        draw(f, kind, &[&text]);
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
#[test]
fn drop_orders() {
    for (n, kind) in KINDS.into_iter().enumerate() {
        for (seed, most) in CLEARS[n].into_iter().enumerate() {
            let clears = drop_order(kind, seed);
            assert!(clears <= most, "{kind:?} seed={seed}: {clears}");
        }
    }
}
fn drop_order(kind: AgentKind, seed: usize) -> usize {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed as u64 + 1));
    let mut f = seat(&format!("he-orders-{kind:?}-{seed}"), kind);
    let (sender, id) = (peer(&mut f), f.id.clone());
    let mut seen = Seen::default();
    for step in 0..36 {
        // Drawn first, so that a run takes the same steps whatever the core does.
        let (act, a, lose) = (rng.below(12), rng.below(8), rng.below(4) > 0);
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
                    r.status == "queued" && gone && !meta.spent.contains(&r.id)
                });
                if let Some(head) = head.filter(|h| !f.core.joined_rows.contains_key(&h.id)) {
                    let joined = join(&mut f, &sender, &head.id);
                    seen.joined.insert(joined, head.id);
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
                let due: Vec<String> = (rows(&f).into_iter())
                    .filter(|r| r.status == "queued" && !meta.spent.contains(&r.id))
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
        let head = seen.joined.get(&row.id).unwrap_or(&row.id);
        let due = seen.stopped.contains(head);
        assert!(bodies(&row.id) <= 1, "{why}: told twice");
        assert!(!due || bodies(&row.id) == 1, "{why}: {} not told", row.id);
    }
    let sent = got(&f);
    for (row, times) in &seen.pasted {
        let paste = paste_1085(&seen.words[row]);
        assert_eq!(count(&sent, &paste), *times, "{why}: {}", seen.words[row]);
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
