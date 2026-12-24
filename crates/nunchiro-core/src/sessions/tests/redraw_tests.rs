//! The full redraw a new core asks of a session it took over: what ends it, and what does not wait for it.
use super::*;
use std::time::Instant;

fn redraw() -> waiting::Redraw {
    waiting::Redraw::of(AgentKind::Claude, Some((120, 40))).unwrap()
}
/// An idle Claude whose redraw has made `asked` and nothing more.
fn taken_over(name: &str, asked: Option<Instant>) -> Flood {
    let mut f = footer_session(name, "\u{23f5}\u{23f5} auto mode on");
    let observer = &mut f.core.entries.get_mut(&f.id).unwrap().observer;
    observer.screen.feed(b"\x1b[2J"); // the new core's picture lacks the input box
    observer.redraw = Some(waiting::Redraw { asked, ..redraw() });
    f.core.observe().unwrap();
    assert!(f.core.entries[&f.id].observer.behind);
    f
}

/// The redraw alone refuses no message: each waits in the queue and goes in after it, in order. A Stop goes at once.
/// Only a change of the mode or the model is to be tried again.
#[test]
fn the_redraw_after_a_takeover_refuses_no_message() {
    let mut f = taken_over("redraw-held", Some(Instant::now()));
    let id = f.id.clone();
    f.core
        .send("user", &id, "first".into(), vec![], true)
        .unwrap();
    let text = text_request(&f, "second", true, &[]);
    f.core.handle(text).unwrap();
    composer_keys(&mut f, &["enter"], &[]).unwrap();
    stop_key(&mut f, &[]).unwrap();
    for refused in [switch(&mut f), f.core.set_mode("user", &id, "plan")] {
        let refused = refused.unwrap_err();
        assert!(refused.contains("screen not current"), "{refused}");
    }
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"\x1b", "nothing is typed during the redraw");
    let queued = |f: &Flood| -> Vec<String> {
        let rows = &f.core.entries[&f.id].meta.send_queue;
        rows.iter().map(|s| s.content.clone()).collect()
    };
    assert_eq!(queued(&f), ["first", "second"]);
    let entry = f.core.entries.get_mut(&id).unwrap();
    entry.observer.redraw = None;
    let drawn = footer_bytes("\u{23f5}\u{23f5} auto mode on");
    entry.observer.screen.feed(&drawn);
    f.core.flush_delivery().unwrap();
    f.core.flush_delivery().unwrap();
    assert_eq!(got(&f), b"\x1bfirst\r", "once, and the next one after it");
    assert_eq!(queued(&f), ["second"]);
}

/// Output the core has not read may hold a dialog: it still refuses all of them, also during the redraw.
#[test]
fn unread_output_during_the_redraw_refuses_as_before() {
    let mut f = taken_over("redraw-unread", Some(Instant::now()));
    let id = f.id.clone();
    f.core.entries.get_mut(&id).unwrap().observer.read_to(true);
    for refused in [
        f.core.key_gate(&id, &[]).unwrap_err(),
        f.core.dialog_on_screen(&id).unwrap_err(),
    ] {
        assert!(refused.contains("screen not current"), "{refused}");
    }
}

/// A background task's note blocks no delivery, so the redraw does not wait for it as it does for a question.
#[test]
fn a_background_note_does_not_hold_the_redraw_back() {
    let mut f = taken_over("redraw-note", None);
    let payload = serde_json::json!({"background_tasks": [{"id": "t", "status": "running"}]});
    f.core
        .handle(Request::Session(crate::api::SessionReq::Hook {
            id: f.id.clone(),
            event: "Stop".into(),
            payload,
        }))
        .unwrap();
    let kinds: Vec<_> = (f.core.queue.items_of(&f.id).into_iter())
        .map(|i| i.kind)
        .collect();
    assert_eq!(kinds, [queue::Kind::Background]);
    send::redraw_taken_over(&mut f.core);
    let entry = &f.core.entries[&f.id];
    assert_eq!(entry.pty_size, Some((120, 39)));
}

/// The window's size stays, also when it is the very size the redraw has just set for a moment.
#[test]
fn a_size_the_window_sets_ends_the_redraw() {
    for (n, size) in [(100, 30), (120, 39), (120, 40)].into_iter().enumerate() {
        let mut f = taken_over(&format!("redraw-size-{n}"), None);
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&f.id].pty_size, Some((120, 39)));
        let id = f.id.clone();
        f.core.resize_pty(&id, size.0, size.1).unwrap();
        assert!(f.core.entries[&id].observer.redraw.is_none(), "{size:?}");
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&id].pty_size, Some(size));
    }
}

/// A holder that does not answer the window's resize may have made it, so the redraw never sets the old size after it.
#[test]
fn a_window_size_the_holder_left_unanswered_is_not_undone() {
    use crate::sessions::reattach_tests::{recorded, silent_holder};
    let (home, mut agent, _unused, old) = recorded("redraw-silent", crate::holder::frame::PROTOCOL);
    let _asked = silent_holder(&home.join("holders/old.sock"), agent.id());
    let mut other = Sessions::open(&home).unwrap();
    let mut silent = other.entry(&old).unwrap().pty.take();
    assert!(silent.is_some(), "attached");
    for (n, (stepped, size, next)) in [
        (false, (100, 30), None),
        (true, (100, 30), Some((100, 30))),
        (true, (100, 1), Some((120, 40))), // no size for a redraw: the old one stays
    ]
    .into_iter()
    .enumerate()
    {
        let mut f = taken_over(&format!("redraw-late-{n}"), None);
        let id = f.id.clone();
        if stepped {
            send::redraw_taken_over(&mut f.core);
            assert_eq!(f.core.entries[&id].pty_size, Some((120, 39)));
        }
        std::mem::swap(&mut f.core.entry(&id).unwrap().pty, &mut silent);
        let late = f.core.resize_pty(&id, size.0, size.1).unwrap_err();
        assert!(late.contains("did not answer"), "{late}");
        let entry = f.core.entry(&id).unwrap();
        std::mem::swap(&mut entry.pty, &mut silent);
        if let Some(redraw) = &mut entry.observer.redraw {
            redraw.asked = (redraw.asked).and_then(|at| at.checked_sub(waiting::REDRAW_WAIT));
        }
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&id].pty_size, next, "case {n}");
    }
    drop(silent);
    drop(other);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

/// A holder that refuses every resize: the redraw ends, and the session takes messages as before it.
#[test]
fn a_redraw_that_never_works_is_given_up() {
    let mut f = taken_over("redraw-refused", None);
    let id = f.id.clone();
    let pty = f.core.entries.get_mut(&id).unwrap().pty.take();
    for _ in 0..=waiting::REDRAW_TRIES {
        assert!(f.core.entries[&id].observer.redraw.is_some(), "too early");
        send::redraw_taken_over(&mut f.core);
        let entry = f.core.entries.get_mut(&id).unwrap();
        entry.pty_size = None;
        if let Some(redraw) = &mut entry.observer.redraw {
            redraw.asked = redraw.asked.unwrap().checked_sub(waiting::REDRAW_WAIT);
        }
    }
    let entry = f.core.entries.get_mut(&id).unwrap();
    assert!(entry.observer.redraw.is_none());
    entry.pty = pty;
    f.core.observe().unwrap();
    assert!(!f.core.entries[&id].observer.behind);
}

/// The whole box is on the screen, as it can be once a card is gone: nothing is drawn again.
#[test]
fn a_whole_box_ends_the_redraw_before_its_first_step() {
    let mut f = taken_over("redraw-whole", None);
    let size = f.core.entries[&f.id].pty_size;
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    let drawn = footer_bytes("\u{23f5}\u{23f5} auto mode on");
    entry.observer.screen.feed(&drawn);
    send::redraw_taken_over(&mut f.core);
    let entry = &f.core.entries[&f.id];
    assert!(entry.observer.redraw.is_none());
    assert_eq!(entry.pty_size, size);
}

/// Screens as a new core rebuilt them from the newest output. Every line of the box counts: one taken for whole by
/// mistake gets no redraw, and then a message waits for ever or its Enter is dropped.
#[test]
fn a_box_with_a_line_missing_is_not_whole() {
    let rule = "\u{2500}".repeat(160);
    let words = "  \u{23f5}\u{23f5} auto mode on (shift+tab to cycle)";
    let status = "  \u{1f916} Opus \u{2502} p\n  \u{1f4ca} 84%/1M";
    let cut =
        "                             2      s \u{b7} \u{2190} 2 agents \u{b7} \u{2193} to manage";
    let row = "\u{276f} go on and report";
    let claude = |s: &str| whole_box(s, AgentKind::Claude);
    assert!(claude(&format!("{rule}\n{row}\n{rule}\n{words}")));
    assert!(claude(&format!("{rule}\n{row}\n{rule}\n{status}\n{cut}")));
    // The lower line is lost, with the mode words cut and with them there (`composer` reads the second as a box).
    assert!(!claude(&format!("{rule}\n{row}\n\n{status}\n{cut}")));
    let read = format!("{rule}\n{row}\n\n{status}\n{words}");
    assert!(composer(&read, AgentKind::Claude).is_some() && !claude(&read));
    assert!(!claude(&format!("\n{row}\n{rule}\n{words}")), "no upper");
    assert!(!claude(&format!("\n{row}\n\n{words}")), "no line");
    assert!(!claude(&format!("{rule}\n\n{rule}\n{words}")), "no row");
    let codex = "\u{203a} Ask Codex to do anything\n\n  gpt-6.1-sol default \u{b7} ~/p";
    assert!(whole_box(codex, AgentKind::Codex));
    assert!(!whole_box(
        "  gpt-6.1-sol default \u{b7} ~/p",
        AgentKind::Codex
    ));
}

/// The card of a question that came during the redraw takes its answer, as it did before there was a redraw.
#[test]
fn an_answer_does_not_wait_for_the_redraw_after_a_takeover() {
    let bytes = dialog_after(0);
    let mut f = flood_script("redraw-answer", &bytes, "cat > got <&0 &\ncat burst\n");
    wait_end(&f, bytes.len());
    f.core.observe().unwrap();
    let item = f.core.queue.items_of(&f.id)[0].id.clone();
    let asked = Some(Instant::now());
    f.core.entries.get_mut(&f.id).unwrap().observer.redraw =
        Some(waiting::Redraw { asked, ..redraw() });
    f.core.observe().unwrap();
    assert!(f.core.entries[&f.id].observer.behind);
    f.core
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item,
            answer: queue::Answer::AllowOnce,
            confirmed: true,
        }))
        .unwrap();
    assert!(!got(&f).is_empty(), "typed at once");
}

/// `Pty::resize` refuses these, so no redraw starts for them.
#[test]
fn no_redraw_starts_for_a_size_that_cannot_be_set() {
    for size in [(501, 40), (120, 301), (0, 40), (120, 1)] {
        assert!(waiting::Redraw::of(AgentKind::Claude, Some(size)).is_none());
    }
    assert!(waiting::Redraw::of(AgentKind::Shell, Some((120, 40))).is_none());
}
