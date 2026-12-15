//! A screen that reads as a dialog as a whole while the agent's own prompt region shows none: text the agent only
//! shows above its input box, or a dialog still being drawn over the old box. The screen cannot tell the two apart,
//! so no card is filed and nothing is typed until the screen has stood still for `SWITCH_SETTLE`.
use super::*;

#[allow(dead_code)] // the screen reader's test uses the rest (tests/waiting_sources.rs)
#[path = "../../../tests/fixtures/shown_frames.rs"]
mod shown_frames;

fn bytes(rows: &[String]) -> Vec<u8> {
    format!("\x1b[?2004h\x1b[2J\x1b[H{}", rows.join("\r\n")).into_bytes()
}
/// An idle seat of `kind` whose terminal holds `rows`, read by no pass yet; input lands in `got`.
fn seat(name: &str, kind: AgentKind, rows: &[String]) -> Flood {
    let mut f = unobserved(name, &bytes(rows));
    let id = f.id.clone();
    f.core.entries.get_mut(&id).unwrap().meta.kind = kind;
    f
}
/// The owner's prompt, queued: its send id.
fn owner_prompt(f: &mut Flood, text: &str) -> String {
    let prompt = Request::Session(crate::api::SessionReq::AgentPrompt {
        id: f.id.clone(),
        text: text.into(),
    });
    match f.core.handle(prompt) {
        Ok(Reply::Delivery { send }) => send.id,
        other => panic!("not taken: {other:?}"),
    }
}
/// A queued send may be typed now (`send_ready`, what a delivery pass asks).
fn ready(f: &mut Flood) -> bool {
    let id = f.id.clone();
    let meta = f.core.entries[&id].meta.clone();
    let snapshot = f.core.snapshot_session(&meta);
    f.core.send_ready(&id, &snapshot).unwrap()
}
fn ask() -> String {
    ["Do you want", "to proceed?"].join(" ")
}
/// Claude's Bash permission dialog, from its rule down.
fn dialog() -> Vec<String> {
    vec![
        shown_frames::rule(100),
        " Bash command".into(),
        "".into(),
        "   rm -rf build".into(),
        "   Remove the build folder".into(),
        "".into(),
        format!(" {}", ask()),
        " \u{276f} 1. Yes".into(),
        "   2. Yes, and don't ask again for rm commands in /work".into(),
        "   3. No".into(),
        "".into(),
        " Esc to cancel \u{b7} Tab to amend".into(),
    ]
}
fn claude_box() -> Vec<String> {
    let rule = shown_frames::rule(100);
    vec![
        rule.clone(),
        "\u{276f} ".into(),
        rule,
        "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)".into(),
    ]
}

/// Reads the buffered frame into the screen and pins `changed` so wall-clock load between `owner_prompt` and
/// `flush_delivery` cannot expire `SWITCH_SETTLE` prematurely.
fn observe_unsettled(f: &mut Flood) {
    f.core.observe().unwrap();
    f.core
        .entries
        .get_mut(&f.id)
        .unwrap()
        .observer
        .screen
        .pin_unsettled_for_test();
}
/// Advances `changed` past `SWITCH_SETTLE` deterministically (falling back to a sleep only if uptime is shorter).
fn settle_screen(f: &mut Flood) {
    let past =
        std::time::Instant::now().checked_sub(SWITCH_SETTLE + std::time::Duration::from_millis(10));
    match past {
        Some(at) => f
            .core
            .entries
            .get_mut(&f.id)
            .unwrap()
            .observer
            .screen
            .set_changed_for_test(at),
        None => std::thread::sleep(SWITCH_SETTLE),
    }
}

/// The eight frames of shown text: the pass that reads the frame types nothing (the screen just changed and reads as
/// a dialog), no card is filed, and once the screen stood still for the settle time the send goes.
#[test]
fn shown_text_delays_a_send_by_the_settle_time_and_files_no_card() {
    for (name, kind, rows) in shown_frames::shown() {
        let mut f = seat(&format!("shown-{name}"), kind, &rows);
        observe_unsettled(&mut f);
        let send = owner_prompt(&mut f, "next step");
        f.core.flush_delivery().unwrap();
        assert_eq!(
            send_row(&f, &send).status,
            "queued",
            "{name}: typed at once"
        );
        assert!(pending_ids(&f).is_empty(), "{name}: a card");
        settle_screen(&mut f);
        f.core.flush_delivery().unwrap();
        let typed = got(&f);
        assert!(
            String::from_utf8_lossy(&typed).contains("next step"),
            "{name}: the send did not go after the settle time"
        );
        assert!(pending_ids(&f).is_empty(), "{name}: a card");
    }
}

/// A dialog drawn over the frame before it, the old input box still under it (Claude draws top down and erases what
/// is left last). Read at that moment the box is up, and the rows over it are the dialog: nothing is typed.
#[test]
fn a_dialog_over_the_old_box_takes_no_send() {
    let rows = [
        vec![
            "\u{276f} clean the build".to_string(),
            "".into(),
            "\u{23fa} Bash(rm -rf build)".into(),
            "".into(),
        ],
        dialog(),
        vec!["".into()],
        claude_box(),
    ]
    .concat();
    let mut f = seat("shown-over-box", AgentKind::Claude, &rows);
    observe_unsettled(&mut f);
    let send = owner_prompt(&mut f, "next step");
    f.core.flush_delivery().unwrap();
    assert_eq!(send_row(&f, &send).status, "queued");
    assert_eq!(got(&f), b"", "typed into the dialog");
}

/// The same redraw as the terminal delivers it, row by row over a taller old frame (a task list, then the box), with
/// a pass after every row: from the row that holds the dialog's question on, no pass finds the seat ready for a
/// send, and the dialog drawn whole is a card.
#[test]
fn a_dialog_drawn_row_by_row_over_the_old_frame_takes_no_send() {
    let mut old: Vec<String> = vec![
        "\u{276f} clean the build".into(),
        "".into(),
        "\u{23fa} Bash(rm -rf build)".into(),
        "".into(),
        "\u{273b} Working\u{2026} (41s)".into(),
    ];
    old.extend((0..12).map(|i| format!("  \u{2610} task {i}")));
    old.push("".into());
    old.extend(claude_box());
    // Up to the row under the tool row, every new row over an old one, then what is left of the old frame erased.
    let mut chunks: Vec<String> = dialog()
        .iter()
        .map(|row| format!("\x1b[2K{row}\r\n"))
        .collect();
    chunks[0].insert_str(0, &format!("\x1b[{}A\r", old.len() - 5));
    chunks.push("\x1b[J".into());
    let body = format!(
        "cat > got <&0 &\ncat burst\nn=0; while [ $n -lt {} ]; do while [ ! -f go$n ]; do [ -f stop ] && exit 0; sleep 0.01; done; cat chunk$n; n=$((n+1)); done\n",
        chunks.len()
    );
    let first = bytes(&old);
    let mut f = flood_script("shown-redraw", &first, &body);
    for (i, chunk) in chunks.iter().enumerate() {
        fs::write(f.home.join(format!("chunk{i}")), chunk).unwrap();
    }
    wait_end(&f, first.len());
    f.core.flush_delivery().unwrap();
    assert!(ready(&mut f), "the old frame: an idle seat at its box");
    let (mut drawn, mut asked) = (first.len(), false);
    for (i, chunk) in chunks.iter().enumerate() {
        fs::write(f.home.join(format!("go{i}")), "").unwrap();
        drawn += chunk.len();
        wait_end(&f, drawn);
        f.core.flush_delivery().unwrap();
        asked |= f.core.entries[&f.id]
            .observer
            .screen
            .text()
            .contains(&ask());
        assert!(
            !(asked && ready(&mut f)),
            "row {i}: a send would be typed into the dialog"
        );
    }
    assert!(asked, "the question was drawn");
    assert_eq!(pending_ids(&f).len(), 1, "the whole dialog is a card");
}
