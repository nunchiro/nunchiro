//! The refusal of the worker's question tool, and the worker's own question.
use super::*;

/// Claude's own question on the worker's terminal.
pub(super) fn draws(f: &mut Fix, worker: &str, text: &str) {
    let rule = "\u{2500}".repeat(60);
    let frame = format!(
        "\x1b[2J\x1b[H{rule}\r\n \u{2610} Port\r\n\r\n{text}\r\n\r\n\u{276f} 1. 8080\r\n     the default\r\n  2. 9090\r\n  3. Type something.\r\n{rule}\r\n  4. Chat about this\r\n\r\nEnter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel\r\n"
    );
    let pty = f.core.live(worker).unwrap();
    crate::pty::write_seat_text(pty, worker, frame.as_bytes()).unwrap();
    wait_for("the question on the screen", &mut || {
        f.core.observe().unwrap();
        questions(f, worker) == 1
    });
}

#[test]
fn a_question_on_the_terminal_stays_the_workers_own() {
    let (mut f, lead, worker, _) = led("lf-shows");
    let payload = words(&new_event(), "Which port?");
    let d = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    draws(&mut f, &worker, "Which port?");
    told(&mut f, &worker, payload, false);
    for _ in 0..3 {
        pass(&mut f);
        assert_eq!((questions(&f, &worker), cards(&f).len()), (1, 0));
    }
    assert!(reply(&mut f, &lead, &ask_id(&d), "8080").is_err());
}
#[test]
fn the_same_call_again_is_the_same_question() {
    let (mut f, lead, worker, _) = led("lf-again");
    let payload = words(&new_event(), "Which port?");
    let first = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    told(&mut f, &worker, payload.clone(), true);
    let again = hook(&mut f, &worker, "PreToolUse", payload.clone()).unwrap();
    assert_eq!(first, again);
    assert_eq!((questions(&f, &worker), cards(&f).len()), (0, 0));
    told(&mut f, &worker, payload, true);
    reply(&mut f, &lead, &ask_id(&first), "8080").unwrap();
    pass(&mut f);
    assert!(cards(&f).is_empty() && log(&f).len() == 2);
}
#[test]
fn a_repeated_call_whose_refusal_is_lost_leaves_the_first_question() {
    let (mut f, lead, worker, _) = led("lf-joined");
    let ask = asks(&mut f, &worker);
    let second = words(&new_event(), "Which port?");
    let d = hook(&mut f, &worker, "PreToolUse", second.clone()).unwrap();
    assert_eq!(ask_id(&d), ask);
    told(&mut f, &worker, second, false);
    pass(&mut f);
    assert_eq!((questions(&f, &worker), cards(&f).len()), (1, 0));
    reply(&mut f, &lead, &ask, "8080").unwrap();
}
