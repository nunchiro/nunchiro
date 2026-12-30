//! Pending Enter on a resting Codex seat. The fake terminal keeps showing the same frame after a write.
use super::*;

fn frame(above: &str, rows: &[&str], ruled: bool) -> String {
    let rule = if ruled { RULE.repeat(4) } else { String::new() };
    let body = rows.join("\r\n  ");
    format!(
        "\x1b[2J\x1b[H{above}{rule}\r\n› {body}\r\n{rule}\r\n  GPT-6 medium · ~/p\r\n  ⚠ 2 warnings · f2 to view\r\n"
    )
}

fn pasted(name: &str, sent: &str, after: &str) -> (Flood, String) {
    let before = codex_box("");
    let mut f = redrawing_seat(name, &before, after);
    f.core.entries.get_mut(&f.id).unwrap().meta.kind = AgentKind::Codex;
    f.core.tick().unwrap();
    let row = agent_line(&mut f, sent);
    assert_eq!(row.status, "attempting");
    wait_end(&f, before.len() + after.len());
    catch_up(&mut f);
    let e = f.core.entries.get_mut(&f.id).unwrap();
    let past = std::time::Instant::now() - SETTLE;
    e.observer.screen.set_changed_for_test(past);
    let enter = e.delivery.pending_enter.as_mut().unwrap();
    enter.last = e.observer.output_offset;
    enter.quiet = past;
    (f, row.id)
}

fn sent_enter(name: &str, sent: &str, screen: &str) {
    let (mut f, id) = pasted(name, sent, screen);
    past_deadline(&mut f);
    assert_eq!(status(&f, &id), "delivered", "{name}");
    assert_eq!(got(&f), [paste_1085(sent), vec![b'\r']].concat(), "{name}");
}

fn held(name: &str, sent: &str, screen: &str) {
    let (mut f, id) = pasted(name, sent, screen);
    past_deadline(&mut f);
    assert_eq!(got(&f), paste_1085(sent), "{name}");
    assert_ne!(status(&f, &id), "delivered");
}

#[test]
fn numbered_lines() {
    let screen = frame("", &["Read:", "1. Alpha", "2. Beta"], false);
    sent_enter("list", "Read:\n1. Alpha\n2. Beta", &screen);
}

#[test]
fn numbered_lines_with_wraps() {
    let screen = frame(
        "",
        &[
            "Read:",
            "1. Open report-",
            "123.html",
            "2. Check",
            "the file",
        ],
        true,
    );
    sent_enter(
        "wrap",
        "Read:\n1. Open report-123.html\n2. Check the file",
        &screen,
    );
}

#[test]
fn numbered_lines_with_a_blank_row() {
    let screen = frame("", &["Read:", "", "1. Alpha", "2. Beta"], true);
    sent_enter("blank", "Read:  \n  \n1. Alpha\n2. Beta", &screen);
}

#[test]
fn numbered_rows_at_the_start_of_a_longer_paste() {
    let screen = frame("", &["Read:", "1. Alpha", "2. Be"], true);
    sent_enter("prefix", "Read:\n1. Alpha\n2. Beta\n3. Gamma", &screen);
}

#[test]
fn every_visible_row_must_match_in_order() {
    let sent = "Read:\n1. Alpha\n2. Beta";
    for rows in [
        &["Read:", "2. Beta", "1. Alpha"][..],
        &["Read:", "1. Alpha", "2. Beta", "more"],
        &["Read:", "1. Alpha", "changed"],
        &["Read:", "", "1. Alpha", "2. Beta"],
        &["Other:", "1. Alpha", "2. Beta"],
    ] {
        held("different", sent, &frame("", rows, true));
    }
}

#[test]
fn choice_marks_stay_choices() {
    held(
        "first",
        "1. Yes\n2. No",
        &frame("", &["1. Yes", "2. No"], true),
    );
    held(
        "cursor",
        "Read:\n› 1. Yes\n2. No",
        &frame("", &["Read:", "› 1. Yes", "2. No"], true),
    );
}

#[test]
fn permission_below_the_same_words() {
    let sent = "Read:\n1. Yes, proceed (y)\n2. No, and tell Codex what to do differently (esc)";
    let screen = "\x1b[2J\x1b[H› Read:\r\n  1. Yes, proceed (y)\r\n  2. No, and tell Codex what to do differently (esc)\r\n\r\n  Would you like to run the following command?\r\n\r\n  $ ls\r\n\r\n› 1. Yes, proceed (y)\r\n  2. No, and tell Codex what to do differently (esc)\r\n\r\n  Press enter to confirm or esc to cancel\r\n";
    held("permission", sent, screen);
}

#[test]
fn choice_list_below_the_same_words() {
    let sent = "Read:\n1. Switch\n2. Keep current model";
    let screen = "\x1b[2J\x1b[H› Read:\r\n  1. Switch\r\n  2. Keep current model\r\n\r\n  Approaching rate limits\r\n  Switch to a smaller model?\r\n\r\n› 1. Switch\r\n  2. Keep current model\r\n\r\n  enter select · esc back\r\n";
    held("menu", sent, screen);
}

#[test]
fn dialog_above_list() {
    let above = "  Approaching rate limits\r\n  Switch to a smaller model?\r\n\r\n› 1. Switch\r\n  2. Keep current model\r\n\r\n  enter select · esc back\r\n";
    held(
        "dialog",
        "Read:\n1. Alpha",
        &frame(above, &["Read:", "1. Alpha"], true),
    );
}

#[test]
fn dialog_footer_below_matching_rows() {
    let screen = frame("", &["Read:", "1. Alpha"], false)
        .replace("GPT-6 medium · ~/p", "enter select · esc back");
    held("footer", "Read:\n1. Alpha", &screen);
    let second = frame("", &["Read:", "1. Alpha"], true).replace(
        "⚠ 2 warnings · f2 to view",
        "Press enter to confirm or esc to cancel",
    );
    held("footer-two", "Read:\n1. Alpha", &second);
}

#[test]
fn matching_words_do_not_answer_a_question() {
    let screen = frame("", &["Read:", "Question 1/2", "1. Alpha", "2. Beta"], true);
    held(
        "question",
        "Read:\nQuestion 1/2\n1. Alpha\n2. Beta",
        &screen,
    );
}

#[test]
fn collapsed_text_and_image() {
    sent_enter(
        "collapsed",
        &"a".repeat(1200),
        &codex_box("[Pasted Content 1200 chars]"),
    );
    sent_enter("image", "/data/images/s1/a.png", &codex_box("[Image #1]"));
}

#[test]
fn transcript_and_shortcuts_footer() {
    let above = "  Enter to confirm\r\n  › item\r\n";
    let screen =
        format!("\x1b[2J\x1b[H{above}{RULE}\r\n› Fix the bug\r\n{RULE}\r\n  ? for shortcuts\r\n");
    sent_enter("shortcuts", "Fix the bug", &screen);
}

#[test]
fn trailing_spaces_and_blank_lines() {
    sent_enter("space", "Hello ", &codex_box("Hello"));
    sent_enter("spaces", "a\n  \nb", &frame("", &["a", "", "b"], true));
}

#[test]
fn an_exact_box_survives_frequent_redraws() {
    let (mut f, id) = pasted("redraw", "Alpha", &codex_box("Alpha"));
    let pending = |f: &mut Flood| {
        let e = f.core.entries.get_mut(&f.id).unwrap();
        e.delivery.pending_enter.as_mut().unwrap().quiet = std::time::Instant::now();
    };
    pending(&mut f);
    f.core.flush_enters().unwrap();
    assert!(
        f.core.entries[&f.id]
            .delivery
            .pending_enter
            .as_ref()
            .unwrap()
            .held
    );
    pending(&mut f);
    past_deadline(&mut f);
    assert_eq!(status(&f, &id), "delivered");
    assert_eq!(got(&f), [paste_1085("Alpha"), vec![b'\r']].concat());
}

#[test]
fn submitted_words_are_not_an_owner_draft() {
    let (mut f, id) = pasted("still", "Alpha", &codex_box("Alpha"));
    past_deadline(&mut f);
    assert_eq!(status(&f, &id), "delivered");
    let saved = f.core.entries[&f.id].delivery.submitted.as_ref().unwrap();
    assert_eq!(saved.send.as_deref(), Some(id.as_str()));
    assert!(!f.core.owner_text(&f.id));
}
