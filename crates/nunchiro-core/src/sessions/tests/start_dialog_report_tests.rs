//! A terminal's own reports (xterm.js's answers to an agent's questions) and a dialog on the agent's screen.
use super::*;

/// A folder question as Codex 0.161 draws it: a digit alone picks an option. The words are joined from pieces:
/// printed whole on a terminal, the installed app reads them as a real dialog.
fn folder_question() -> String {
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
/// What a window's xterm.js sends by itself: colour answers (each holds a `1`), device and mode reports, a cursor
/// position, a focus report.
const REPORTS: [&str; 8] = [
    "\x1b]10;rgb:1e1e/1e1e/1e1e\x1b\\",
    "\x1b]11;rgb:1111/1111/1111\x07",
    "\x1b[?62;22c",
    "\x1b[>0;276;0c",
    "\x1bP1$r0m\x1b\\",
    "\x1b[12;1R",
    "\x1b[I",
    "\x1b[O",
];
fn typed(f: &mut Flood, text: &str) -> Response {
    f.core.handle(Request::SendText {
        id: f.id.clone(),
        text: text.into(),
        seen: vec![],
        composer: false,
        unheard: false,
    })
}

/// Bot trial: a Codex seat showed its folder question with nobody at the Mac, a window opened on the seat, and the
/// question was accepted. The window passes xterm.js's answers on as typed input; an agent that does not read one as
/// an answer takes its characters as keys, and a `1` picks the first option. None reaches a dialog; the owner's own
/// key in the terminal still does.
#[test]
fn a_terminal_report_never_reaches_a_dialog() {
    let screen = folder_question();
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
        assert!(typed(&mut f, report).is_ok(), "{report:?} is refused");
    }
    assert_eq!(got(&f), b"", "a terminal report was typed into the dialog");
    assert!(
        !f.core.entries[&f.id].input.edited(),
        "a report is no key of the owner's"
    );
    typed(&mut f, "1").unwrap();
    assert_eq!(got(&f), b"1", "the owner's own key is his answer");
}

/// The dialog is on the terminal and no observer pass has read it yet: the screen proves nothing, so no report goes.
#[test]
fn a_terminal_report_never_reaches_a_screen_the_core_has_not_read() {
    let screen = folder_question();
    let mut f = unobserved("report-unread", screen.as_bytes());
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    assert!(f.core.queue.items_of(&f.id).is_empty() && behind(&f));
    for report in REPORTS {
        assert!(typed(&mut f, report).is_ok(), "{report:?} is refused");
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
    typed(&mut f, REPORTS[0]).unwrap();
    assert_eq!(got(&f), REPORTS[0].as_bytes());
}
