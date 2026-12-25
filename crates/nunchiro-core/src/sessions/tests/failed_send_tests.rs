//! A message that fails after its sender got a normal reply is told to that sender, and a stopped row clears nothing.
use super::*;
use crate::room::{By, Log, Message};
use std::time::Instant;

pub(super) fn frame(kind: AgentKind, rows: &[&str]) -> String {
    let text = rows.join("\r\n  ");
    match kind {
        AgentKind::Codex => format!(
            "\x1b[?2004h\x1b[2J\x1b[H\u{203a} {text}\r\n\r\n  gpt-5-codex medium \u{b7} /p\r\n"
        ),
        _ => format!(
            "\x1b[?2004h\x1b[2J\x1b[H{RULE}{RULE}{RULE}\r\n\u{276f} {text}\r\n{RULE}{RULE}{RULE}\r\n  footer\r\n"
        ),
    }
}
pub(super) fn draw(f: &mut Flood, kind: AgentKind, rows: &[&str]) {
    let observer = &mut f.core.entries.get_mut(&f.id).unwrap().observer;
    observer.screen.feed(frame(kind, rows).as_bytes());
}
pub(super) fn seat(name: &str, kind: AgentKind) -> Flood {
    let mut f = unobserved(name, frame(kind, &[""]).as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = kind;
    f.core.tick().unwrap();
    f
}
pub(super) fn peer(f: &mut Flood) -> String {
    let script = f.home.join("peer.sh");
    fs::write(f.home.join("peer"), frame(AgentKind::Claude, &[""])).unwrap();
    let body = "#!/bin/sh\nstty raw -echo\ncat > peer-got <&0 &\ncat peer\nwait\n";
    fs::write(&script, body).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    fs::set_permissions(&script, mode).unwrap();
    let mut launch = f
        .core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: f.home.to_path_buf(),
            worktree: false,
            label: "secret label".into(),
            args: vec![script.to_str().unwrap().into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = f.core.start(&launch).unwrap().id;
    launch.committed = true;
    f.core.entries.get_mut(&id).unwrap().meta.kind = AgentKind::Claude;
    let drawn = (MARK.len() + frame(AgentKind::Claude, &[""]).len()) as u64;
    wait_for("the box of the sender", &mut || {
        f.core.entries[&id].pty.as_ref().unwrap().end() >= drawn
    });
    f.core.tick().unwrap();
    id
}
/// `text` of `sender` pasted into the box, its Enter due; the box shows `rows`.
pub(super) fn pasted(f: &mut Flood, sender: &str, text: &str, rows: &[&str]) -> String {
    let id = f.id.clone();
    let row = f
        .core
        .begin_send(sender, &id, text.into(), vec![], true, "attempting")
        .unwrap();
    let row = role_skills::headed(&mut f.core, &id, row).unwrap();
    assert_eq!(f.core.write_send(&id, &row), Ok(true), "its Enter is due");
    let kind = f.core.entries[&id].meta.kind;
    draw(f, kind, rows);
    row.id.clone()
}
/// As `pasted`, then a permission request drops the Enter and goes away.
pub(super) fn dropped(f: &mut Flood, sender: &str, text: &str) -> String {
    let row = pasted(f, sender, text, &[text]);
    drop_enter(f);
    assert_eq!(send_row(f, &row).status, "queued");
    row
}
pub(super) fn drop_enter(f: &mut Flood) {
    let (id, now) = (&f.id.clone(), queue::now_ms());
    let tool = serde_json::json!({"tool_name": "Bash", "tool_input": {"command": "ls"}});
    let queue = &mut f.core.queue;
    queue
        .observe(id, "PermissionRequest", &tool, "hook", now)
        .unwrap();
    f.core.flush_enters().unwrap();
    let queue = &mut f.core.queue;
    queue
        .observe(id, "PostToolUse", &serde_json::json!({}), "hook", now + 1)
        .unwrap();
    assert!(f.core.entries[id].delivery.pending_enter.is_none());
}
fn much_later(f: &mut Flood) {
    if let Some(enter) = f
        .core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .delivery
        .pending_enter
        .as_mut()
    {
        enter.offset = enter.offset.saturating_sub(1);
        enter.quiet -= SWITCH_SETTLE;
        enter.written -= SETTLE;
    }
    f.core.flush_enters().unwrap();
    for event in ["UserPromptSubmit", "Stop"] {
        hook(f, event);
        for _ in 0..3 {
            f.core.tick().unwrap();
        }
    }
}
pub(super) fn stopped(f: &Flood) -> Vec<String> {
    f.core
        .snapshot_session(&f.core.entries[&f.id].meta)
        .stopped_sends
}
pub(super) fn shown(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
fn assert_got(f: &Flood, parts: &[&[u8]], why: &str) {
    assert_eq!(shown(&got(f)), shown(&parts.concat()), "{why}");
}
pub(super) fn told(f: &mut Flood, sender: &str) -> Vec<Message> {
    f.core.tick().unwrap();
    let log = Log::open(&f.home, &f.core.room_project(sender).unwrap());
    let all = log.read().unwrap();
    all.into_iter()
        .filter(|m| m.created_by == By::Core)
        .collect()
}

pub(super) const UNSURE: &str = "not certain that it was taken";
pub(super) fn assert_told(f: &mut Flood, sender: &str, row: &str, fate: &str, why: &str) {
    let all = told(f, sender);
    assert_eq!(all.len(), 1, "{all:?}");
    let ends = (all[0].from.as_str(), all[0].to.as_str());
    assert_eq!(ends, (f.id.as_str(), sender));
    let want = format!(
        "Message {row} to {}: {fate} ({why}). It will not be sent again.",
        f.id
    );
    assert_eq!(all[0].body, want);
}
/// A seat whose agent reads nothing until `more` is there: a long write breaks off at the terminal's small queue.
pub(super) fn deaf(name: &str) -> Flood {
    let first = frame(AgentKind::Claude, &[""]);
    let body = "cat burst\nwhile [ ! -f more ]; do sleep 0.01; done\ncat > got <&0 &\n";
    let mut f = flood_script(name, first.as_bytes(), body);
    wait_end(&f, first.len());
    f.core.tick().unwrap();
    f
}
fn queued(f: &mut Flood, sender: &str, text: &str) -> String {
    let id = f.id.clone();
    let row = f
        .core
        .begin_send(sender, &id, text.into(), vec![], true, "queued");
    row.unwrap().id
}
/// Row `joined` of `sender` went into the box with `head`.
pub(super) fn join(f: &mut Flood, sender: &str, head: &str) -> String {
    let id = f.id.clone();
    let row = f
        .core
        .begin_send(sender, &id, "attached".into(), vec![], true, "attempting");
    let joined = row.unwrap().id;
    let rows = &mut f.core.joined_rows;
    rows.insert(head.into(), vec![joined.clone()]);
    joined
}
fn keys(f: &mut Flood, key: &str) -> Response {
    f.core
        .agent_keys("user", &f.id.clone(), vec![key.into()], true)
}

#[test]
fn a_message_dropped_for_good_is_told_once_without_words() {
    let mut f = seat("told-dropped", AgentKind::Claude);
    let sender = peer(&mut f);
    let row = pasted(&mut f, &sender, "secret words", &["secret words"]);
    f.core.send_meta.retried.insert(row.clone());
    drop_enter(&mut f);
    assert_eq!(send_row(&f, &row).status, "failed");
    assert_told(&mut f, &sender, &row, UNSURE, "dropped");
    // The usual line tells the sender to read its room; it says nothing of the message.
    let entry = &f.core.entries[&sender].meta;
    let lines: Vec<_> = entry.send_log.iter().chain(&entry.send_queue).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].content, crate::room::notice(1));
    much_later(&mut f);
    assert_told(&mut f, &sender, &row, UNSURE, "dropped");
}
#[test]
fn a_message_that_goes_again_is_not_told() {
    let mut f = seat("told-first-drop", AgentKind::Claude);
    let sender = peer(&mut f);
    dropped(&mut f, &sender, "secret words");
    assert!(told(&mut f, &sender).is_empty());
}
#[test]
fn a_paste_that_broke_off_is_told_as_not_certain() {
    let mut f = deaf("told-write");
    let sender = peer(&mut f);
    // Input that the agent does not read fills the terminal's queue, so the paste finds no place. (A long paste never
    // breaks off: the holder sends its rest in the background.)
    let id = f.id.clone();
    let fill = "x".repeat(8192);
    let full = crate::pty::write_seat_text(f.core.live(&id).unwrap(), &id, fill.as_bytes());
    assert!(full.is_err());
    let row = queued(&mut f, &sender, "secret words");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &row).status, "failed");
    assert_told(&mut f, &sender, &row, UNSURE, "write_failed");
}
#[test]
fn an_enter_that_was_not_written_is_told_as_not_certain() {
    let mut f = deaf("told-enter");
    let sender = peer(&mut f);
    let row = pasted(&mut f, &sender, "secret words", &["secret words"]);
    // The owner's long text fills the terminal's queue, so the Enter finds no place.
    assert!(
        f.core
            .handle(text_request(&f, &"x".repeat(8192), false, &[]))
            .is_err()
    );
    let kind = AgentKind::Claude;
    draw(&mut f, kind, &["secret words"]);
    much_later(&mut f);
    assert_eq!(send_row(&f, &row).status, "failed");
    assert_told(&mut f, &sender, &row, UNSURE, "write_failed");
}
#[test]
fn a_refused_message_did_not_go_in() {
    let mut f = seat("told-refused", AgentKind::Claude);
    let sender = peer(&mut f);
    let row = queued(&mut f, &sender, "/model opus");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &row).status, "failed");
    assert_got(&f, &[], "nothing written");
    assert_told(&mut f, &sender, &row, "did not go in", "stopped");
}
/// No clean box for CLEAN_WAIT: the message is stopped. Pasted once before, it may have been taken.
#[test]
fn a_message_stopped_for_want_of_a_clean_box_is_told() {
    for (before, fate) in [(true, UNSURE), (false, "did not go in")] {
        let mut f = seat(&format!("told-stopped-{before}"), AgentKind::Claude);
        let sender = peer(&mut f);
        let row = queued(&mut f, &sender, "secret words");
        let delivery = &mut f.core.entries.get_mut(&f.id).unwrap().delivery;
        delivery.left_typed = true;
        if before {
            f.core.send_meta.retried.insert(row.clone());
        }
        let text = ["another", "copy"];
        draw(&mut f, AgentKind::Claude, &text);
        let now = Instant::now();
        let long_ago = now - CLEAN_WAIT - std::time::Duration::from_secs(1);
        let waits = &mut f.core.send_meta.clean_wait;
        waits.insert(row.clone(), (long_ago, now));
        f.core.flush_delivery().unwrap();
        assert_eq!(send_row(&f, &row).status, "failed", "{before}");
        assert_told(&mut f, &sender, &row, fate, "stopped");
    }
}
/// Someone may have pressed Enter behind the paste, so the message is not certain.
#[test]
fn an_esc_of_send_keys_tells_the_sender() {
    for key in ["esc", "ctrl+c"] {
        for (n, hand) in ["", "x", "\r"].into_iter().enumerate() {
            let mut f = seat(&format!("told-{key}-{n}"), AgentKind::Claude);
            let sender = peer(&mut f);
            let row = pasted(&mut f, &sender, "secret words", &["secret words"]);
            if !hand.is_empty() {
                f.core.handle(text_request(&f, hand, false, &[])).unwrap();
            }
            keys(&mut f, key).unwrap();
            assert_eq!(send_row(&f, &row).status, "canceled", "{key} {hand:?}");
            assert_told(&mut f, &sender, &row, UNSURE, "hand");
        }
    }
}
#[test]
fn a_refused_esc_tells_nobody() {
    let mut f = seat("told-refused-esc", AgentKind::Claude);
    let (sender, id) = (peer(&mut f), f.id.clone());
    let row = pasted(&mut f, &sender, "secret words", &["secret words"]);
    f.core.close_hold.handoff_stopping.insert(id.clone());
    assert!(keys(&mut f, "esc").is_err());
    assert_eq!(send_row(&f, &row).status, "attempting");
    f.core.close_hold.handoff_stopping.remove(&id);
    assert!(told(&mut f, &sender).is_empty());
}
#[test]
fn the_sender_of_a_joined_message_is_told() {
    for stopped_head in [false, true] {
        let mut f = seat(&format!("told-joined-{stopped_head}"), AgentKind::Claude);
        let sender = peer(&mut f);
        let text = "hi there";
        let head = match stopped_head {
            true => dropped(&mut f, "user", text),
            false => pasted(&mut f, "user", text, &[text]),
        };
        let joined = join(&mut f, &sender, &head);
        if stopped_head {
            f.core.send_meta.drops.insert(head.clone(), REPASTES + 1);
            much_later(&mut f);
            assert_eq!(stopped(&f), [head]);
            assert_told(&mut f, &sender, &joined, UNSURE, "stopped");
        } else {
            keys(&mut f, "esc").unwrap();
            assert_eq!(send_row(&f, &joined).status, "canceled");
            assert_told(&mut f, &sender, &joined, UNSURE, "hand");
        }
    }
}
#[test]
fn a_failed_line_of_the_core_is_not_told() {
    for case in ["notice", "wake", "core", "memory", "remote", "other-mac"] {
        let mut f = seat(&format!("told-none-{case}"), AgentKind::Claude);
        let sender = peer(&mut f);
        let text = if case == "notice" {
            crate::room::notice(3)
        } else {
            "a line".into()
        };
        let row = pasted(&mut f, &sender, &text, &[&text]);
        let id = f.id.clone();
        match case {
            "wake" => drop(f.core.wake_rows.insert(row.clone())),
            "core" => drop(f.core.core_rows.insert(row.clone())),
            "memory" => drop(f.core.memory_rows.insert(row.clone())),
            "remote" => {
                let queue = &mut f.core.entries.get_mut(&id).unwrap().meta.send_queue;
                queue.iter_mut().find(|s| s.id == row).unwrap().remote = Some(true);
            }
            "other-mac" => {
                let meta = &mut f.core.entries.get_mut(&sender).unwrap().meta;
                meta.machine = Some("other".into());
            }
            _ => {}
        }
        f.core.send_meta.retried.insert(row.clone());
        drop_enter(&mut f);
        assert_eq!(send_row(&f, &row).status, "failed", "{case}");
        assert!(told(&mut f, &sender).is_empty(), "{case}");
        assert!(f.core.entries[&sender].meta.send_queue.is_empty(), "{case}");
    }
}
#[test]
fn an_error_that_send_returned_is_no_second_notice() {
    let mut f = seat("told-direct", AgentKind::Claude);
    let (sender, id) = (peer(&mut f), f.id.clone());
    let reply = f
        .core
        .send(&sender, &id, "/model opus".into(), vec![], true);
    assert!(reply.unwrap_err().contains("slash command refused"));
    assert!(told(&mut f, &sender).is_empty());
}
#[test]
fn a_stopped_row_never_clears_the_box() {
    for before in [false, true] {
        let mut f = seat(&format!("spent-first-{before}"), AgentKind::Claude);
        let row = dropped(&mut f, "user", "hi there");
        if before {
            f.core.send_meta.spent.insert(row.clone());
        } else {
            f.core.send_meta.drops.insert(row.clone(), REPASTES + 1);
        }
        f.core.send_meta.retry_at.clear();
        much_later(&mut f);
        assert_got(&f, &[&paste_1085("hi there")], "no Ctrl+U");
        assert_eq!(stopped(&f), [row]);
        let meta = &f.core.entries[&f.id].meta;
        assert!(f.core.snapshot_session(meta).send_waits.is_empty());
    }
}
#[test]
fn the_pass_that_stops_a_row_for_want_of_a_clean_box_clears_nothing() {
    let mut f = seat("stops-unclean", AgentKind::Claude);
    let row = dropped(&mut f, "user", "hi there");
    f.core.send_meta.retry_at.clear();
    f.core.flush_delivery().unwrap();
    let paste = paste_1085("hi there");
    let want: [&[u8]; 2] = [&paste, b"\x15\x15\x15"];
    assert_got(&f, &want, "an earlier pass asks for a clean box");
    let now = Instant::now();
    let long_ago = now - CLEAN_WAIT - std::time::Duration::from_secs(1);
    let waits = &mut f.core.send_meta.clean_wait;
    waits.insert(row.clone(), (long_ago, now));
    f.core.flush_delivery().unwrap();
    assert_eq!(stopped(&f), [row]);
    assert_got(&f, &want, "the pass that stops it writes nothing");
}
#[test]
fn a_stopped_row_does_not_hold_the_next_message() {
    let mut f = seat("spent-next", AgentKind::Claude);
    let row = dropped(&mut f, "user", "hi there");
    f.core.send_meta.spent.insert(row.clone());
    f.core.prompt_as_user(&f.id.clone(), "next".into()).unwrap();
    f.core.tick().unwrap();
    draw(&mut f, AgentKind::Claude, &[""]);
    f.core.tick().unwrap();
    let want: [&[u8]; 3] = [
        &paste_1085("hi there"),
        b"\x15\x15\x15",
        &paste_1085("next"),
    ];
    assert_got(&f, &want, "cleared by the next row, then pasted");
    assert_eq!(stopped(&f), [row]);
}
