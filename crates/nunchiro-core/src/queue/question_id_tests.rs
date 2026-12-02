//! Question card id: a Claude question keeps the id its hooks gave it through the frames of its own dialog
//! (`screen::question_redrawn`), and only through those.
use super::*;
use crate::waiting::screen::{Screen, choice_row};
use serde_json::json;

fn queue(tag: &str) -> (PathBuf, Queue) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!(
            "queue-question-id-{tag}-{}",
            store::new_id().unwrap()
        ));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 1).unwrap();
    (home, q)
}
/// The request of Claude 2.1.327's AskUserQuestion call (tests/decision_answers.rs `QUESTION_INPUT`, the eighth look).
fn input(header: &str, question: &str, options: &[&str]) -> Value {
    let options: Vec<Value> = options
        .iter()
        .map(|o| json!({"label": o, "description": format!("Write the letter {o} into x.txt.")}))
        .collect();
    json!({"questions":[{"header":header,"multiSelect":false,"options":options,"question":question}]})
}
/// The lines of the dialog Claude 2.1.327 draws for it (tests/decision_answers.rs `question_dialog`), the cursor on
/// option `cursor` (from 0).
fn dialog(header: &str, question: &str, options: &[&str], cursor: usize) -> Vec<String> {
    let rule = "\u{2500}".repeat(47);
    let mut lines = vec![rule.clone(), format!(" \u{2610} {header}"), String::new()];
    lines.extend(question.lines().map(str::to_string));
    lines.push(String::new());
    for (n, o) in options.iter().enumerate() {
        let mark = if n == cursor { '\u{276f}' } else { ' ' };
        lines.push(format!("{mark} {}. {o}", n + 1));
        lines.push(format!("     Write the letter {o} into x.txt."));
    }
    lines.push(format!("  {}. Type something.", options.len() + 1));
    lines.push(rule);
    lines.push(format!("  {}. Chat about this", options.len() + 2));
    lines.push(String::new());
    lines.push("Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel".into());
    lines
}
const HEADER: &str = "Letter";
const ASK: &str = "Which letter should I write into x.txt?";
fn letters() -> Vec<String> {
    dialog(HEADER, ASK, &["A", "B"], 0)
}
/// A frame as the core's screen reader hands it to the queue: the prompt's text and its numbered rows.
fn frame(lines: &[String]) -> (String, Vec<Choice>) {
    let text = lines.join("\n");
    let choices = text
        .lines()
        .filter_map(choice_row)
        .map(|(n, label, _)| Choice {
            label: label.into(),
            keys: vec![n.into(), "enter".into()],
            changes_settings: false,
        })
        .collect();
    (text, choices)
}
/// The same from the reader itself, for a dialog drawn whole (the reader calls no cut frame a question).
fn read(lines: &[String]) -> (String, Vec<Choice>) {
    let mut screen = Screen::new(100, 30);
    screen.feed(format!("\x1b[2J\x1b[H{}", lines.join("\r\n")).as_bytes());
    let seen = screen.detect(AgentKind::Claude).unwrap();
    assert_eq!(seen.kind, Kind::Question);
    (seen.text, seen.choices)
}
fn show(q: &mut Queue, session: &str, frame: &(String, Vec<Choice>), at: u64) {
    q.screen(
        session,
        Kind::Question,
        frame.0.clone(),
        frame.1.clone(),
        at,
    )
    .unwrap();
}
/// Claude's hooks for a question, in its order: PreToolUse, then PermissionRequest with the hook's event id.
fn ask(q: &mut Queue, input: &Value, event: Option<&str>, at: u64) {
    let call = json!({"tool_name":"AskUserQuestion","tool_input":input});
    q.observe("s", "PreToolUse", &call, "hook", at).unwrap();
    if let Some(event) = event {
        let mut call = call.clone();
        call["nunchiro_event_id"] = event.into();
        q.observe("s", "PermissionRequest", &call, "hook", at + 1)
            .unwrap();
    }
}
/// The session's one item.
fn card(q: &Queue, session: &str) -> Decision {
    let items = q.items_of(session);
    assert_eq!(items.len(), 1, "{items:?}");
    items[0].clone()
}
/// A queue whose question A/B was asked by its hooks at 10 and whose dialog, drawn whole, was read at 20.
fn asked(tag: &str, event: Option<&str>) -> (PathBuf, Queue, Decision) {
    let (home, mut q) = queue(tag);
    ask(&mut q, &input(HEADER, ASK, &["A", "B"]), event, 10);
    show(&mut q, "s", &read(&letters()), 20);
    let item = card(&q, "s");
    (home, q, item)
}

/// The red-first test. Claude's hooks make the question's item; its dialog is drawn a moment later, here in the
/// frames a terminal redraw can stop at (after the question line, after the first option, before the footer), then
/// whole, then with the cursor on the second row. One request: one card id from the hook to the last frame.
#[test]
fn a_question_keeps_one_card_id_from_its_hooks_through_its_dialogs_frames() {
    let (home, mut q) = queue("frames");
    let request = input(HEADER, ASK, &["A", "B"]);
    ask(&mut q, &request, Some("ev-q"), 10);
    let first = card(&q, "s");
    assert!(first.choices.is_empty() && first.screen_text.is_none());
    let lines = letters();
    let (whole, by_hand) = (read(&lines), frame(&lines));
    assert_eq!(
        (whole.0.trim_end(), &whole.1),
        (by_hand.0.as_str(), &by_hand.1),
        "the cut frames below are in the reader's form"
    );
    let cursor_on_b = dialog(HEADER, ASK, &["A", "B"], 1);
    let frames = [
        ("after the question line", frame(&lines[..4])),
        ("after the first option", frame(&lines[..6])),
        ("before the footer", frame(&lines[..12])),
        ("whole", whole.clone()),
        ("the cursor on another row", read(&cursor_on_b)),
    ];
    for (n, (name, shown)) in frames.iter().enumerate() {
        show(&mut q, "s", shown, 20 + n as u64);
        let item = card(&q, "s");
        assert_eq!(
            item.id, first.id,
            "frame {n} ({name}) gave the card a second id"
        );
        // The card takes the newest frame: its rows, and the text an answer is checked against.
        assert_eq!(
            (&item.choices, item.screen_text.as_ref()),
            (&shown.1, Some(&shown.0))
        );
        assert_eq!(item.text, request.to_string(), "the question's own words");
    }
    let labels: Vec<_> = whole.1.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["A", "B", "Type something.", "Chat about this"]);
    fs::remove_dir_all(home).unwrap();
}

/// Attack (i): question A is answered and question B, with the same first line and other options, comes next. B gets
/// a new id: when A's card went with its answer, and also when A's item is still there (its PostToolUse hook and the
/// screen without its dialog were never read), with or without B's own hooks before its dialog.
#[test]
fn the_next_question_with_the_same_first_line_and_other_options_gets_a_new_id() {
    let b = read(&dialog(HEADER, ASK, &["A", "C"], 0));
    // A answered from its card: the item is gone, B is a new one.
    let (home, mut q, a) = asked("next-answered", Some("ev-a"));
    q.remove(&a.id).unwrap();
    ask(&mut q, &input(HEADER, ASK, &["A", "C"]), Some("ev-b"), 30);
    show(&mut q, "s", &b, 40);
    assert_ne!(card(&q, "s").id, a.id);
    fs::remove_dir_all(home).unwrap();
    // A's item still there, B's dialog read before any hook of B.
    let (home, mut q, a) = asked("next-frame", Some("ev-a"));
    show(&mut q, "s", &b, 40);
    assert_ne!(card(&q, "s").id, a.id, "B's frame alone");
    fs::remove_dir_all(home).unwrap();
    // B's hooks first: its PermissionRequest is another event, so the id changes there, before B's dialog.
    let (home, mut q, a) = asked("next-hooks", Some("ev-a"));
    ask(&mut q, &input(HEADER, ASK, &["A", "C"]), Some("ev-b"), 30);
    let hooked = card(&q, "s");
    assert_ne!(hooked.id, a.id, "B's own hook event");
    show(&mut q, "s", &b, 40);
    assert_eq!(
        card(&q, "s").id,
        hooked.id,
        "B keeps the id of its own hook"
    );
    fs::remove_dir_all(home).unwrap();
    // No event ids at all (only PreToolUse hooks): B's request is another question call, which ends A's id
    // (`another_request`) before B's dialog is drawn.
    let (home, mut q, a) = asked("next-no-event", None);
    ask(&mut q, &input(HEADER, ASK, &["A", "C"]), None, 30);
    let hooked = card(&q, "s");
    assert_ne!(hooked.id, a.id, "B's PreToolUse");
    assert!(hooked.choices.is_empty() && hooked.screen_text.is_none());
    show(&mut q, "s", &b, 40);
    assert_eq!(card(&q, "s").id, hooked.id);
    fs::remove_dir_all(home).unwrap();
}

/// The review's sequence: A's item never took a frame (or only the start of one) and was never ended, so nothing of
/// A's dialog stands between it and B's. B's request must end A's id itself: B's frame would find nothing to carry and
/// pair with it. With B's hooks unread, B's frame does not show A's request.
#[test]
fn a_question_that_took_no_whole_frame_never_hands_its_id_to_the_next() {
    let b = read(&dialog("Colour", "Which colour?", &["A", "B"], 0));
    let same_start = read(&dialog(HEADER, ASK, &["A", "C"], 0));
    for (cut, event) in [(0, None), (0, Some("ev-a")), (4, None), (6, Some("ev-a"))] {
        let start = |tag: &str| {
            let (home, mut q) = queue(tag);
            ask(&mut q, &input(HEADER, ASK, &["A", "B"]), event, 10);
            if cut > 0 {
                show(&mut q, "s", &frame(&letters()[..cut]), 20);
            }
            let a = card(&q, "s");
            (home, q, a)
        };
        // B's PreToolUse, then B's dialog before B's PermissionRequest reaches the core.
        let (home, mut q, a) = start("unframed-hook");
        ask(
            &mut q,
            &input("Colour", "Which colour?", &["A", "B"]),
            None,
            30,
        );
        assert_ne!(card(&q, "s").id, a.id, "cut {cut}: B's PreToolUse");
        show(&mut q, "s", &b, 40);
        assert_ne!(card(&q, "s").id, a.id, "cut {cut}: B's frame");
        fs::remove_dir_all(home).unwrap();
        // The same with a B that shares A's header, question and first option.
        let (home, mut q, a) = start("unframed-same-start");
        ask(&mut q, &input(HEADER, ASK, &["A", "C"]), None, 30);
        assert_ne!(
            card(&q, "s").id,
            a.id,
            "cut {cut}: a B with A's first lines"
        );
        fs::remove_dir_all(home).unwrap();
        // No hook of B was read.
        for (name, next) in [("another question", &b), ("A's first lines", &same_start)] {
            let (home, mut q, a) = start("unframed-frame");
            show(&mut q, "s", next, 40);
            assert_ne!(card(&q, "s").id, a.id, "cut {cut}: {name}, its frame alone");
            fs::remove_dir_all(home).unwrap();
        }
    }
    // The call's own later events keep the id: its PermissionRequest, and its transcript record.
    let (home, mut q, a) = asked("own-events", None);
    let call = json!({"tool_name":"AskUserQuestion","tool_input":input(HEADER, ASK, &["A", "B"])});
    let mut hook = call.clone();
    hook["nunchiro_event_id"] = "ev-a".into();
    q.observe("s", "PermissionRequest", &hook, "hook", 30)
        .unwrap();
    q.observe("s", "Question", &call, "transcript", 31).unwrap();
    let item = card(&q, "s");
    assert_eq!((&item.id, &item.choices), (&a.id, &a.choices));
    fs::remove_dir_all(home).unwrap();
}

/// Attack (ii): a permission prompt right after a question never takes the question's card id, whether its screen
/// frame or its hook is read first, and with or without an event id on the question.
#[test]
fn a_permission_prompt_right_after_a_question_gets_its_own_id() {
    let rule = "\u{2500}".repeat(47);
    let prompt = format!(
        "{rule}\n Bash command\n\n   rm -rf x\n\n Do you want to proceed?\n \u{276f} 1. Yes\n   2. No\n\n Esc to cancel"
    );
    let yes_no = frame(&prompt.lines().map(str::to_string).collect::<Vec<_>>()).1;
    let eventless = json!({"tool_name":"Bash","tool_input":{"command":"rm -rf x"}});
    let mut with_event = eventless.clone();
    with_event["nunchiro_event_id"] = "ev-p".into();
    for event in [Some("ev-q"), None] {
        let (home, mut q, a) = asked("perm-screen", event);
        q.screen("s", Kind::Permission, prompt.clone(), yes_no.clone(), 40)
            .unwrap();
        let item = card(&q, "s");
        assert_eq!(item.kind, Kind::Permission);
        assert_ne!(item.id, a.id, "screen first, question event {event:?}");
        fs::remove_dir_all(home).unwrap();
        // The permission's hook first, with an event id or (the review's sequence) without one, on a question that
        // took its dialog's frame or none.
        for (hook, framed) in [
            (&with_event, true),
            (&eventless, true),
            (&with_event, false),
            (&eventless, false),
        ] {
            let (home, mut q) = queue("perm-hook");
            ask(&mut q, &input(HEADER, ASK, &["A", "B"]), event, 10);
            if framed {
                show(&mut q, "s", &read(&letters()), 20);
            }
            let a = card(&q, "s");
            q.observe("s", "PermissionRequest", hook, "hook", 40)
                .unwrap();
            let item = card(&q, "s");
            let case = format!("question event {event:?}, framed {framed}, hook {hook}");
            assert_eq!(item.kind, Kind::Permission, "{case}");
            assert_ne!(item.id, a.id, "{case}");
            assert!(
                item.choices.is_empty() && item.screen_text.is_none(),
                "it took something of the question's dialog: {case}"
            );
            fs::remove_dir_all(home).unwrap();
        }
    }
}

/// Attack (iii): a question an agent writes to look like the last one's continuation. Its dialog starts with the
/// last question's words and goes on, or holds the last dialog's rows and footer above its own options. Neither is
/// the last request's dialog, with or without the new request's hook read first.
#[test]
fn a_question_written_as_the_last_ones_continuation_gets_a_new_id() {
    let longer = format!("{ASK} And should I delete y.txt?");
    let old = letters();
    // The last dialog's rows, rule and footer as lines of the new question, above the new dialog's own rows.
    let nested = old[3..].join("\n");
    for (name, question) in [("goes on", longer.as_str()), ("holds the rows", &nested)] {
        let next = read(&dialog(HEADER, question, &["A", "B"], 0));
        let (home, mut q, a) = asked("continued-frame", Some("ev-a"));
        show(&mut q, "s", &next, 40);
        assert_ne!(card(&q, "s").id, a.id, "{name}: its frame alone");
        fs::remove_dir_all(home).unwrap();
        let (home, mut q, a) = asked("continued-hook", None);
        ask(&mut q, &input(HEADER, question, &["A", "B"]), None, 30);
        show(&mut q, "s", &next, 40);
        assert_ne!(card(&q, "s").id, a.id, "{name}: its hook, then its frame");
        fs::remove_dir_all(home).unwrap();
    }
    // The rule itself, on what it must refuse.
    let request = input(HEADER, ASK, &["A", "B"]).to_string();
    let proven = |lines: &[String], input: &str| {
        let (text, choices) = frame(lines);
        screen::question_redrawn(&text, &choices, input, (None, &[]))
    };
    assert!(proven(&old, &request), "the request's own dialog");
    // The nested dialog with its question kept in the frame (the reader's region above starts at the nested rule):
    // not the old request's dialog, and its own request's question is not what stands above the first row.
    let nested_whole = dialog(HEADER, &nested, &["A", "B"], 0);
    let nested_request = input(HEADER, &nested, &["A", "B"]).to_string();
    assert!(!proven(&nested_whole, &request), "the old rows nested");
    assert!(!proven(&nested_whole, &nested_request));
    let mut described = letters();
    described[6] = "     Delete x.txt.".into();
    assert!(!proven(&described, &request), "another description");
    let third = dialog(HEADER, ASK, &["A", "B", "C"], 0);
    assert!(!proven(&third, &request), "an option the request has not");
    let joined = input(
        "Letter Which",
        "letter should I write into x.txt?",
        &["A", "B"],
    );
    assert!(
        !proven(&old, &joined.to_string()),
        "the header chip is a line of its own"
    );
    let mut unlisted = input(HEADER, ASK, &["A", "B"]);
    unlisted["questions"][0]["options"] = Value::Null;
    assert!(
        !proven(&old, &unlisted.to_string()),
        "no options to compare"
    );
    let cut = dialog(HEADER, "Which letter should I\u{2026}", &["A", "B"], 0);
    assert!(!proven(&cut, &request), "a question cut short");
    let other_header = dialog("Delete", ASK, &["A", "B"], 0);
    assert!(!proven(&other_header, &request), "another header");
    let swapped = dialog(HEADER, ASK, &["B", "A"], 0);
    assert!(!proven(&swapped, &request), "the options in another order");
    let plan = json!({"plan":"# Plan"}).to_string();
    assert!(!proven(&old, &plan), "a plan approval");
    let mut two = input(HEADER, ASK, &["A", "B"]);
    let second = two["questions"][0].clone();
    two["questions"].as_array_mut().unwrap().push(second);
    assert!(!proven(&old, &two.to_string()), "two questions in one call");
    // Codex draws no such dialog: its question items take the usual rules.
    let (text, choices) = frame(&old);
    let mut item = Decision {
        kind: Kind::Question,
        text: request,
        ..asked_item()
    };
    assert!(screen::own_frame(
        AgentKind::Claude,
        &Kind::Question,
        &text,
        &choices,
        &item
    ));
    assert!(!screen::own_frame(
        AgentKind::Codex,
        &Kind::Question,
        &text,
        &choices,
        &item
    ));
    item.kind = Kind::Permission;
    assert!(!screen::own_frame(
        AgentKind::Claude,
        &Kind::Question,
        &text,
        &choices,
        &item
    ));
}
/// Any hook-made item (the fields `own_frame` does not read are a real one's).
fn asked_item() -> Decision {
    let (home, mut q) = queue("item");
    ask(&mut q, &json!({}), None, 10);
    let item = card(&q, "s");
    fs::remove_dir_all(home).unwrap();
    item
}

/// Attack (iv): an answer sent for the id of the first frame after the frame grew. The id names the same dialog, and
/// every row the card showed is the same row there: same index, same label, same keys; the text an answer is checked
/// against is the newest frame's. A frame whose row changed is another dialog: the old id names nothing, so its
/// answer is refused. (tests/decision_answers.rs types such an answer on a real core.)
#[test]
fn a_row_the_card_showed_is_the_same_row_after_the_frame_grew() {
    let (home, mut q) = queue("grew");
    let request = input(HEADER, ASK, &["A", "B"]);
    ask(&mut q, &request, Some("ev-q"), 10);
    let lines = letters();
    show(&mut q, "s", &frame(&lines[..6]), 20);
    let first = card(&q, "s");
    assert_eq!(first.choices.len(), 1);
    let whole = read(&lines);
    show(&mut q, "s", &whole, 21);
    let grown = card(&q, "s");
    assert_eq!(grown.id, first.id);
    assert_eq!(grown.choices[0], first.choices[0], "index 0 is still A");
    for (index, label) in ["A", "B"].iter().enumerate() {
        assert_eq!(grown.choices[index].label, *label);
        assert_eq!(
            request["questions"][0]["options"][index]["label"], *label,
            "the row the request's card names at this index"
        );
        assert_eq!(grown.choices[index].keys[0], (index + 1).to_string());
    }
    assert_eq!(grown.screen_text.as_ref(), Some(&whole.0));
    // Row 2 now reads C under the same question: not this dialog.
    show(&mut q, "s", &read(&dialog(HEADER, ASK, &["A", "C"], 0)), 22);
    assert!(
        q.items().iter().all(|i| i.id != first.id),
        "the first id would answer a row the card never showed"
    );
    // Nor is a frame that lost a line the card showed (its first option's description).
    let (home2, mut q2, a) = asked("grew-lost", Some("ev-q"));
    let mut lost = letters();
    lost.remove(6);
    show(&mut q2, "s", &frame(&lost), 30);
    assert_ne!(card(&q2, "s").id, a.id);
    fs::remove_dir_all(home).unwrap();
    fs::remove_dir_all(home2).unwrap();
}

/// Attack (v): the same dialog on another session's screen never pairs with this session's question.
#[test]
fn a_frame_of_another_session_never_matches() {
    let (home, mut q) = queue("other-session");
    q.register("t", AgentKind::Claude, 1).unwrap();
    ask(&mut q, &input(HEADER, ASK, &["A", "B"]), Some("ev-q"), 10);
    let mine = card(&q, "s");
    show(&mut q, "t", &read(&letters()), 20);
    let still = card(&q, "s");
    assert_eq!(
        (
            &still.id,
            &still.choices,
            &still.screen_text,
            &still.sources
        ),
        (&mine.id, &mine.choices, &mine.screen_text, &mine.sources),
        "the other session's frame changed this session's card"
    );
    let theirs = card(&q, "t");
    assert_ne!(theirs.id, mine.id);
    assert!(!theirs.sources.contains("hook"));
    fs::remove_dir_all(home).unwrap();
}

/// A terminal resize redraws the dialog at another width, which `question_redrawn` does not prove. The paired card
/// keeps its id through the resize grace as it did before (then as a screen-only item, `redrawable`), and a frame
/// with no resize before it does not.
#[test]
fn a_paired_question_keeps_its_id_through_a_resize_redraw() {
    let narrow = |q: &mut Queue, at: u64| {
        let mut lines = letters();
        lines[0] = "\u{2500}".repeat(30);
        lines[10] = "\u{2500}".repeat(30);
        lines[3] = "Which letter should I write".into();
        lines.insert(4, "into x.txt?".into());
        show(q, "s", &frame(&lines), at);
    };
    let (home, mut q, a) = asked("resize", Some("ev-q"));
    q.resized("s", 1000);
    narrow(&mut q, 1001);
    let item = card(&q, "s");
    assert_eq!(item.id, a.id);
    assert_eq!(item.text, a.text, "the question's own words");
    fs::remove_dir_all(home).unwrap();
    let (home, mut q, a) = asked("no-resize", Some("ev-q"));
    narrow(&mut q, 1001);
    assert_ne!(card(&q, "s").id, a.id);
    fs::remove_dir_all(home).unwrap();
}
