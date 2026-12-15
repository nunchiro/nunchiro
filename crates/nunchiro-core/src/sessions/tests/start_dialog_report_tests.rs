//! A terminal's own reports (xterm.js's answers to an agent's questions) and a dialog on the agent's screen.
use super::*;

/// A folder question as Codex 0.161 draws it: a digit alone picks an option. The words are joined from pieces:
/// printed whole on a terminal, the installed app reads them as a real dialog.
fn report_fixture_screen() -> String {
    [
        "\x1b[2J\x1b[H  Folder access\r\n\r\n  Tr",
        "ust this fol",
        "der? Codex can read, edit, and run files here.\r\n\r\n\u{203a} 1. Tr",
        "ust and con",
        "tinue\r\n  2. Qu",
        "it\r\n\r\n  enter continue \u{b7} esc quit\r\n",
    ]
    .concat()
}
/// Reports a terminal sends by itself. The window sends the colour answers, the DCS string and the focus reports
/// today; it leaves the device reports and the cursor position to the holder. The core's check is the boundary for
/// every client, so all are here.
const REPORTS: [&str; 10] = [
    "\x1b]10;rgb:1e1e/1e1e/1e1e\x1b\\",
    "\x1b]11;rgb:1111/1111/1111\x07",
    "\x1b[?62;22c",
    "\x1b[>0;276;0c",
    "\x1bP1$r0m\x1b\\",
    "\x1b[12;1R",
    "\x1b[0n",
    "\x1b[4;2$y",
    "\x1b[I",
    "\x1b[O",
];
fn report_typed(f: &mut Flood, text: &str) -> Response {
    f.core.handle(Request::Chat(crate::api::ChatReq::SendText {
        id: f.id.clone(),
        text: text.into(),
        seen: vec![],
        composer: false,
        unheard: false,
    }))
}

/// A window passes xterm.js's answers on as typed input. An agent that does not read one as an answer may take its
/// characters as keys, and on a dialog that takes a digit alone a digit picks an option (one possible path, not
/// proven, of a bot trial's accepted folder question). None reaches a dialog; the owner's own key in the terminal,
/// his wheel or click, and his answer on the card still do.
#[test]
fn a_terminal_report_never_reaches_a_dialog() {
    let screen = report_fixture_screen();
    let mut f = unobserved("report-dialog", screen.as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.tick().unwrap();
    let cards = f.core.queue.items_of(&f.id);
    assert!(
        matches!(&cards[..], [i] if i.kind == queue::Kind::Dialog),
        "the folder question has its card ({} cards)",
        cards.len()
    );
    for report in REPORTS {
        assert!(
            report_typed(&mut f, report).is_ok(),
            "{report:?} is refused"
        );
    }
    assert_eq!(got(&f), b"", "a terminal report was typed into the dialog");
    assert!(
        !f.core.entries[&f.id].delivery.input.edited(),
        "a report is no key of the owner's"
    );
    report_typed(&mut f, "\x1b[<64;10;5M").unwrap();
    assert_eq!(got(&f), b"\x1b[<64;10;5M", "the owner's wheel is his own");
    report_typed(&mut f, "1").unwrap();
    assert_eq!(
        got(&f),
        b"\x1b[<64;10;5M1",
        "the owner's own key is his answer"
    );
}

/// The owner's click on the card still goes: a dialog's card takes only Deny (its choices are answered in the agent's
/// terminal, as the test above does), and the held reports change nothing for it.
#[test]
fn the_owners_card_deny_reaches_the_dialog_after_dropped_reports() {
    let screen = report_fixture_screen();
    let mut f = unobserved("report-card", screen.as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.tick().unwrap();
    for report in REPORTS {
        report_typed(&mut f, report).unwrap();
    }
    let item = f.core.queue.items_of(&f.id)[0].id.clone();
    f.core
        .handle(Request::Approval(crate::api::ApprovalReq::Answer {
            item,
            answer: queue::Answer::Deny,
            confirmed: true,
        }))
        .unwrap();
    assert_eq!(
        got(&f),
        b"\x1b",
        "the card's Deny is the one key the agent got"
    );
}

/// Claude's own folder question (the fixture of the resize test): no report reaches it either.
#[test]
fn a_terminal_report_never_reaches_claudes_start_question() {
    let mut f = unobserved("report-claude", V5_TRUST.as_bytes());
    f.core.tick().unwrap();
    let cards = f.core.queue.items_of(&f.id);
    assert!(
        matches!(&cards[..], [i] if i.kind == queue::Kind::Dialog),
        "the question has its card ({} cards)",
        cards.len()
    );
    for report in REPORTS {
        report_typed(&mut f, report).unwrap();
    }
    assert_eq!(
        got(&f),
        b"",
        "a terminal report was typed into the question"
    );
}

/// The dialog is on the terminal and no observer pass has read it yet: the request's own read finds it (`handle`
/// observes before the check), and no report goes.
#[test]
fn a_terminal_report_never_reaches_a_dialog_its_own_request_reads_first() {
    let screen = report_fixture_screen();
    let mut f = unobserved("report-unread", screen.as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    assert!(f.core.queue.items_of(&f.id).is_empty() && behind(&f));
    for report in REPORTS {
        assert!(
            report_typed(&mut f, report).is_ok(),
            "{report:?} is refused"
        );
    }
    assert_eq!(
        got(&f),
        b"",
        "a terminal report was typed into an unread screen"
    );
}

/// With no dialog and a read screen a report goes on as before: an agent asks for the terminal's colours at start.
#[test]
fn a_terminal_report_reaches_an_agent_that_shows_no_dialog() {
    let screen = "\x1b[2J\x1b[Hready\r\n";
    let mut f = unobserved("report-plain", screen.as_bytes());
    f.core.tick().unwrap();
    report_typed(&mut f, REPORTS[0]).unwrap();
    assert_eq!(got(&f), REPORTS[0].as_bytes());
}

/// More output than one read takes hides a dialog at its end: after the request's own read the screen is still
/// behind and proves nothing, so no report goes (the check fails closed).
#[test]
fn a_terminal_report_never_reaches_a_screen_that_stays_behind() {
    let mut f = unobserved("report-behind", &dialog_after(4 * OBSERVE_BYTES));
    for report in &REPORTS[..3] {
        report_typed(&mut f, report).unwrap();
    }
    assert!(
        behind(&f) && f.core.queue.items_of(&f.id).is_empty(),
        "the reads reached the dialog"
    );
    assert_eq!(
        got(&f),
        b"",
        "a terminal report was typed behind the screen"
    );
}

/// The shell an agent left has no dialog: with the question's words still on its screen it gets its colour and mode
/// answers.
#[test]
fn a_terminal_report_reaches_the_shell_an_ended_agent_left() {
    let screen = report_fixture_screen();
    let mut f = unobserved("report-ended", screen.as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.tick().unwrap();
    assert_eq!(f.core.queue.items_of(&f.id).len(), 1, "the question's card");
    f.core.entries.get_mut(&f.id).unwrap().agent_ended = true;
    let answers = [REPORTS[0], "\x1b[4;2$y"];
    for report in answers {
        report_typed(&mut f, report).unwrap();
    }
    assert_eq!(got(&f), answers.concat().as_bytes());
}
