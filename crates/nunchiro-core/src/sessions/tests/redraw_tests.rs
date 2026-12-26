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

fn queued(f: &Flood) -> Vec<String> {
    let rows = &f.core.entries[&f.id].meta.send_queue;
    rows.iter().map(|s| s.content.clone()).collect()
}
/// The agent has drawn its empty box again, so the redraw is over.
fn drawn(f: &mut Flood) {
    let entry = f.core.entries.get_mut(&f.id).unwrap();
    entry.observer.redraw = None;
    let bytes = footer_bytes("\u{23f5}\u{23f5} auto mode on");
    entry.observer.screen.feed(&bytes);
    f.core.observe().unwrap();
}
/// As the window's message box: the text, then its Enter.
fn box_message(f: &mut Flood, text: &str) {
    let text = text_request(f, text, true, &[]);
    f.core.handle(text).unwrap();
    composer_keys(f, &["enter"], &[]).unwrap();
}

/// A message sent after the redraw goes in behind those that still wait from it, not ahead of them or glued to one.
#[test]
fn a_message_after_the_redraw_goes_behind_the_ones_that_wait() {
    for during in [vec!["first", "second"], vec!["first"]] {
        let mut f = taken_over(
            &format!("redraw-order-{}", during.len()),
            Some(Instant::now()),
        );
        for text in &during {
            box_message(&mut f, text);
        }
        drawn(&mut f);
        if during.len() == 2 {
            f.core.flush_delivery().unwrap();
            assert_eq!(queued(&f), ["second"], "the first one is in");
        } // else: the next text comes before the delivery walk ran
        box_message(&mut f, "last");
        let mut all = during.concat();
        all.push_str("last");
        for _ in 0..3 {
            f.core.flush_delivery().unwrap();
            hook(&mut f, "UserPromptSubmit");
            hook(&mut f, "Stop");
        }
        let got = String::from_utf8(got(&f)).unwrap();
        assert_eq!(got.replace('\r', ""), all, "in order, each once: {got:?}");
        assert_eq!(got.matches('\r').count(), during.len() + 1, "{got:?}");
    }
}

/// A message that was stopped never goes in, so the next one does not wait behind it.
#[test]
fn a_message_passes_one_that_was_stopped() {
    let mut f = taken_over("redraw-stopped", Some(Instant::now()));
    box_message(&mut f, "stopped");
    let row = rows(&f)[0].id.clone();
    f.core.send_meta.spent.insert(row);
    drawn(&mut f);
    box_message(&mut f, "next");
    assert_eq!(got(&f), b"next\r");
}

/// The redraw is given up and the agent never shows an input box. After a finished turn the message goes in all the
/// same. Without one it stays in the queue with its words, as every prompt did before there was a redraw.
#[test]
fn a_message_is_not_lost_when_no_box_ever_shows() {
    for finished in [true, false] {
        let mut f = taken_over(&format!("redraw-no-box-{finished}"), Some(Instant::now()));
        if finished {
            hook(&mut f, "UserPromptSubmit");
            hook(&mut f, "Stop");
        }
        box_message(&mut f, "go on");
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.observer.redraw = None;
        entry.observer.screen.feed(b"words of the agent");
        for _ in 0..5 {
            f.core.tick().unwrap();
        }
        let (typed, waits): (&[u8], &[&str]) = if finished {
            (b"go on\r", &[])
        } else {
            (b"", &["go on"])
        };
        assert_eq!(got(&f), typed);
        assert_eq!(queued(&f), waits);
    }
}

/// A question on the screen that has no card yet holds the redraw back as a card does: the resize would blank the
/// screen, and an Enter of the message box would then answer a question nobody reads.
#[test]
fn a_question_without_a_card_holds_the_redraw_back() {
    let question = dialog_after(0);
    for (n, bytes) in [V5_TRUST.as_bytes(), &question].into_iter().enumerate() {
        let mut f = unobserved(&format!("redraw-asked-{n}"), bytes);
        let size = f.core.entries[&f.id].pty_size;
        // As `reattach` leaves it: the kept output is on the screen, and nothing of it made a card.
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.observer.screen.feed(bytes);
        entry.observer.output_offset = entry.pty.as_ref().unwrap().end();
        entry.observer.redraw = Some(redraw());
        entry.observer.read_to(false);
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&f.id].pty_size, size, "no resize");
        let refused = composer_keys(&mut f, &["enter"], &[]).unwrap_err();
        assert!(refused.contains("a question is on the screen"), "{refused}");
        assert_eq!(got(&f), b"");
        let entry = f.core.entries.get_mut(&f.id).unwrap();
        entry.observer.screen.feed(b"\x1b[2J\x1b[Hanswered"); // the redraw comes after it
        send::redraw_taken_over(&mut f.core);
        assert_eq!(f.core.entries[&f.id].pty_size, Some((120, 39)));
    }
}

/// An Enter with no message is the one thing the redraw refuses: the blank screen may hide a question it would answer.
#[test]
fn an_enter_alone_is_refused_during_the_redraw() {
    let mut f = taken_over("redraw-enter", None);
    send::redraw_taken_over(&mut f.core);
    assert_eq!(f.core.entries[&f.id].pty_size, Some((120, 39)));
    f.core.observe().unwrap();
    let blank = ["\r", "\x1b[200~\x1b[201~\r"].map(|text| text_request(&f, text, true, &[]));
    let mut refused = Vec::from(blank.map(|text| f.core.handle(text)));
    refused.push(composer_keys(&mut f, &["enter"], &[]));
    for refused in refused {
        let refused = refused.unwrap_err();
        assert!(
            refused.contains("screen not current, try again"),
            "{refused}"
        );
    }
    assert_eq!(got(&f), b"", "no Enter, and nothing cleared");
    assert!(queued(&f).is_empty());
    stop_key(&mut f, &[]).unwrap();
    assert_eq!(got(&f), b"\x1b");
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
        let observer = &f.core.entries[&id].observer;
        assert!(observer.redraw.is_none() && !observer.behind, "{size:?}");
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
    assert!(
        !entry.observer.behind,
        "current at once, not from the next tick on"
    );
    entry.pty = pty;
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

/// The agent drew nothing after a resize and the grace is over. When a tick has given the old screen back, the answer
/// is taken at its first try; when none ran yet, at the first try after the next one. Tries are counted, not timed: the
/// time of an answer is mostly its save, and that follows the disk.
#[test]
fn an_answer_after_the_grace_waits_for_no_more_than_one_tick() {
    for ticked in [true, false] {
        let mut f = flood_script(
            &format!("answer-undrawn-{ticked}"),
            W96_PERMISSION.as_bytes(),
            "cat > got <&0 &\ncat burst\n",
        );
        wait_end(&f, W96_PERMISSION.len());
        f.core.tick().unwrap();
        let card = f.core.queue.items_of(&f.id)[0].id.clone();
        f.core
            .handle(Request::Session(crate::api::SessionReq::Resize {
                id: f.id.clone(),
                cols: 100,
                rows: 40,
            }))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(
            queue::RESIZE_GRACE_MS + 100,
        ));
        if ticked {
            f.core.tick().unwrap();
        }
        let spare_home = scratch("answer-undrawn-spare");
        let spare = Sessions::open(&spare_home).unwrap(); // `Flood` keeps a core while the registry has its own
        let registry = std::sync::Mutex::new(std::mem::replace(&mut f.core, spare));
        let mut tries = 0;
        let reply = Sessions::past_busy_worktree(&registry, |core| {
            tries += 1;
            if tries == 2 {
                core.tick()?; // the core's own tick, while the answer has the registry released
            }
            core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: card.clone(),
                answer: queue::Answer::AllowOnce,
                confirmed: true,
            }))
        })
        .map(|(_, reply)| reply);
        f.core = registry.into_inner().unwrap();
        assert!(
            matches!(reply, Ok(Reply::Ack)),
            "ticked {ticked}: {reply:?}"
        );
        assert_eq!(tries, if ticked { 1 } else { 2 }, "ticked {ticked}");
        assert_eq!(got(&f), b"1\r", "ticked {ticked}: typed once");
    }
}
