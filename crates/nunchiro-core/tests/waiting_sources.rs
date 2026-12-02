use nunchiro_core::{api::AgentKind, queue::Kind, waiting::screen::Screen};
#[test]
fn split_ansi_trust_dialog_is_current_screen_state() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"\x1b[2J\x1b[HTrust this fol");
    screen.feed(b"der?\r\n\xe2\x80\xba 1. Trust and continue\r\n  2. Quit\r\n\r\n  enter continue \xc2\xb7 esc quit");
    let item = screen.detect(AgentKind::Codex).unwrap();
    assert_eq!(item.kind, Kind::Dialog);
    assert!(item.choices[0].changes_settings);
    assert!(!item.choices[1].changes_settings);
    screen.feed(b"\x1b[2J\x1b[HAsk Codex to do anything");
    assert!(screen.detect(AgentKind::Codex).is_none());
}
#[test]
fn erased_permission_is_not_found_in_scrollback() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"Do you want to proceed?\r\n1. Yes\r\n2. No");
    assert_eq!(
        screen.detect(AgentKind::Claude).unwrap().kind,
        Kind::Permission
    );
    screen.feed(b"\x1b[H\x1b[JDone");
    assert!(screen.detect(AgentKind::Claude).is_none());
}
#[test]
fn transcript_tool_calls_questions_and_turns_are_parsed() {
    use nunchiro_core::waiting::transcript::events;
    use serde_json::json;
    assert_eq!(events(AgentKind::Claude,&json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"AskUserQuestion","input":{"questions":[{"question":"red or blue?"}]}}]}}))[0].0,"Question");
    assert_eq!(
        events(
            AgentKind::Codex,
            &json!({"type":"event_msg","payload":{"type":"task_complete","turn_id":"turn-1"}})
        )[0]
        .0,
        "Stop"
    );
    assert_eq!(
        events(
            AgentKind::Codex,
            &json!({"type":"event_msg","payload":{"type":"turn_aborted","turn_id":"turn-1"}})
        )[0]
        .0,
        "Interrupted"
    );
}
#[test]
fn task_notifications_finish_background_work_without_starting_a_new_user_turn() {
    use nunchiro_core::waiting::transcript::events;
    use serde_json::json;
    let e = events(
        AgentKind::Claude,
        &json!({"type":"user","message":{"content":[{"type":"text","text":"<task-notification><task-id>task-1</task-id><status>completed</status></task-notification>"}]}}),
    );
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].0, "TaskCompleted");
    assert_eq!(e[0].1["task_id"], "task-1");
}
#[test]
fn untrusted_oversized_csi_parameters_cannot_panic_or_escape_screen_bounds() {
    for command in ['B', 'C', 'E', 'X'] {
        let mut s = Screen::new(160, 50);
        s.feed(format!("\n\x1b[18446744073709551615{command}").as_bytes());
        s.feed(b"\x1b[HTrust this folder?\r\n\xe2\x80\xba 1. Yes, continue\r\n  2. No, quit\r\n\r\n  enter continue \xc2\xb7 esc quit");
        assert!(s.detect(AgentKind::Codex).is_some());
    }
}
#[test]
fn ordinary_tools_are_not_actionable_permissions() {
    use nunchiro_core::waiting::transcript::events;
    use serde_json::json;
    let cases = [
        (
            AgentKind::Codex,
            json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"sleep 30\"}"}}),
        ),
        (
            AgentKind::Claude,
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"readme"}}]}}),
        ),
    ];
    for (kind, record) in cases {
        assert!(
            events(kind, &record)
                .iter()
                .all(|(e, _)| e != "PermissionRequest")
        );
    }
}
#[test]
fn split_hangul_question_text_keeps_its_original_letters() {
    let mut screen = Screen::new(160, 50);
    let bytes = "눈치로 질문: 빨강 또는 파랑?".as_bytes();
    for byte in bytes {
        screen.feed(&[*byte]);
    }
    assert!(screen.text().contains("눈치로 질문: 빨강 또는 파랑?"));
}

#[test]
fn corrupt_transcript_line_does_not_hide_the_next_turn() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch");
    let path = home.join(format!("corrupt-lines-{}.jsonl", std::process::id()));
    std::fs::write(&path,b"{broken\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\",\"turn_id\":\"t\"}}\n").unwrap();
    let (_, end, records) = nunchiro_core::waiting::transcript::read(&path, "", 0)
        .unwrap()
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(end, std::fs::metadata(&path).unwrap().len());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn invalid_utf8_preserves_the_byte_starting_the_next_character() {
    let mut screen = Screen::new(20, 3);
    screen.feed(&[0xe2, b'Q']);
    assert!(screen.text().contains("\u{fffd}Q"));
    screen.reset();
    screen.feed(b"\x1b[3;1HX");
    let text = screen.text();
    assert_eq!(text.lines().count(), 3);
    assert_eq!(text.lines().nth(2).unwrap().trim(), "X");
}
#[test]
fn malformed_and_oversized_lines_advance_a_counted_durable_cursor() {
    use nunchiro_core::{queue::Queue, waiting::transcript::read_batch};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("skip-lines-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let path = home.join("input.jsonl");
    let mut bytes = vec![b'x'; 1024 * 1024 + 10];
    bytes.extend_from_slice(b"\n{broken\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\",\"turn_id\":\"t\"}}\n");
    std::fs::write(&path, bytes).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Codex, 0).unwrap();
    let batch = read_batch(&path, "", 0, false).unwrap().unwrap();
    assert_eq!(batch.skipped, 1);
    assert!(batch.discarding);
    q.transcript_batch("s", batch, 1).unwrap();
    drop(q);
    let mut q = Queue::open(&home).unwrap();
    let (key, offset) = q.transcript_cursor("s");
    let batch = read_batch(&path, &key, offset, q.transcript_discarding("s"))
        .unwrap()
        .unwrap();
    assert_eq!(batch.skipped, 1);
    assert_eq!(batch.records.len(), 1);
    q.transcript_batch("s", batch, 2).unwrap();
    assert_eq!(q.attention("s").skipped_transcript_lines, 2);
    assert!(q.attention("s").working);
    std::fs::remove_dir_all(home).unwrap();
}
#[test]
fn refused_transcript_record_is_skipped_and_the_turn_still_ends() {
    // Q9 pin-J7-1: an over-limit question once failed the whole batch every tick, so Stop never arrived. The records
    // come from a crafted Claude transcript file, read as the core's tick reads it.
    use nunchiro_core::{queue::Queue, waiting::transcript::read_batch};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("refused-record-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 0).unwrap();
    let huge = "x".repeat(70_000); // a question input over the queue's 64 KiB
    let lines = [
        serde_json::json!({"type":"user","uuid":"u1","message":{"content":"hi"}}),
        serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"AskUserQuestion","input":{"q":huge}}]}}),
        serde_json::json!({"type":"assistant","message":{"content":[],"stop_reason":"end_turn"}}),
    ];
    let path = home.join("transcript.jsonl");
    std::fs::write(&path, lines.map(|l| l.to_string() + "\n").concat()).unwrap();
    let batch = read_batch(&path, "", 0, false).unwrap().unwrap();
    assert_eq!(batch.records.len(), 3);
    let (key, end) = (batch.key.clone(), batch.end);
    q.transcript_batch("s", batch, 1).unwrap();
    assert_eq!(q.transcript_cursor("s"), (key, end));
    assert_eq!(end, std::fs::metadata(&path).unwrap().len());
    assert!(!q.attention("s").working);
    std::fs::remove_dir_all(home).unwrap();
}
#[test]
fn reworded_trust_dialog_fails_closed_as_dialog() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"Do you want to work in this directory?\r\n\xe2\x9d\xaf 1. Yes, continue\r\n  2. No, exit\r\nEnter to confirm");
    let item = screen.detect(AgentKind::Codex).unwrap();
    assert_eq!(item.kind, Kind::Dialog);
    assert_eq!(item.choices.len(), 2);
}
#[test]
fn unknown_numbered_dialog_fails_closed_as_dialog() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"Pick a theme\r\n> 1. Dark\r\n  2. Light\r\n  3. Solarized\r\nEsc to cancel");
    assert_eq!(screen.detect(AgentKind::Claude).unwrap().kind, Kind::Dialog);
}
#[test]
fn plain_numbered_output_is_not_a_dialog() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"Steps:\r\n1. build\r\n2. test");
    assert!(screen.detect(AgentKind::Claude).is_none());
}
#[test]
fn working_footer_over_numbered_plan_is_not_waiting() {
    let mut screen = Screen::new(160, 50);
    screen.feed(
        "Plan:\r\n1. Install\r\n2. Configure\r\n✳ Working… (12s · esc to interrupt)\r\n❯ "
            .as_bytes(),
    );
    assert!(screen.detect(AgentKind::Claude).is_none());
}
#[test]
fn quoted_numbered_list_is_not_waiting() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"> 1. Install\r\n> 2. Configure\r\nPress esc to cancel the quote");
    assert!(screen.detect(AgentKind::Claude).is_none());
}

// A dialog is read only where the agent draws its own: text the agent merely shows (a file in Claude Code's side pane,
// a diff, tool output, a quoted prompt) is none. Seen on a real seat: a working session read "blocked" with a
// permission item that had no choices, while the side pane showed a guide about permission prompts.

/// The width of the conversation column in the frames below, and Claude's rule across it.
#[path = "fixtures/shown_frames.rs"]
mod shown_frames;
use shown_frames::{COLUMN, guide, rule};
/// A screen of `rows`, as an agent that redraws from the top writes it.
fn drawn(rows: &[String]) -> Screen {
    let mut screen = Screen::new(140, 40);
    screen.feed(format!("\x1b[2J\x1b[H{}", rows.join("\r\n")).as_bytes());
    screen
}
/// A Claude Code screen with its side pane open (`shown_frames::paned`).
fn paned(width: usize, conversation: &[&str], pane: &[String], status: &str) -> Screen {
    drawn(&shown_frames::paned(width, conversation, pane, status))
}
/// The same conversation with the pane closed.
fn unpaned(conversation: &[&str], status: &str) -> Screen {
    let mut rows: Vec<String> = conversation.iter().map(|r| r.to_string()).collect();
    rows.push(status.into());
    drawn(&rows)
}
/// One observer pass over `screen` for a session in a turn (sessions/observe.rs: a detection is filed with the queue,
/// none clears the screen's items): its pending items, and whether it still works, does not wait and holds no prompt
/// sent to it (`delivery::blocked`, the core's "agent_blocked" refusal).
fn observed(name: &str, kind: AgentKind, screen: &Screen) -> (usize, bool) {
    use nunchiro_core::queue::Queue;
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("shown-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", kind, 0).unwrap();
    q.observe("s", "UserPromptSubmit", &serde_json::json!({}), "hook", 1)
        .unwrap();
    assert!(q.attention("s").working, "the turn runs");
    match screen.detect(kind) {
        Some(d) => q.screen("s", d.kind, d.text, d.choices, 2).unwrap(),
        None => q.clear_screen("s").unwrap(),
    }
    let attention = q.attention("s");
    let pending = q.items_of("s");
    std::fs::remove_dir_all(home).unwrap();
    let held = nunchiro_core::delivery::blocked(&pending);
    (
        pending.len(),
        attention.working && !attention.waiting && !held,
    )
}

#[test]
fn text_in_claudes_side_pane_is_no_dialog() {
    let (_, _, rows) = shown_frames::shown().swap_remove(0);
    let screen = drawn(&rows);
    assert!(
        rows[1].contains('\u{2502}') && rows.iter().any(|r| r.contains("[ ask ]")),
        "the pane frame"
    );
    let found = screen
        .detect(AgentKind::Claude)
        .map(|d| (d.kind, d.choices.len()));
    assert_eq!(found, None, "the pane's file is not the agent's dialog");
    assert_eq!(
        observed("side-pane", AgentKind::Claude, &screen),
        (0, true),
        "no pending item, still working"
    );
}

#[test]
fn text_the_agent_only_shows_is_no_dialog() {
    // Every frame is read before the check, so a failure names all of them: (frame, what was read, pending items,
    // still working with no prompt held). The helper's turn runs in every frame; what counts is that nothing is
    // read, filed or held.
    let wrong: Vec<_> = shown_frames::shown()
        .into_iter()
        .filter_map(|(name, kind, rows)| {
            let screen = drawn(&rows);
            let found = screen.detect(kind).map(|d| (d.kind, d.choices.len()));
            let (pending, works) = observed(name, kind, &screen);
            (found.is_some() || pending > 0 || !works).then_some((name, found, pending, works))
        })
        .collect();
    assert!(wrong.is_empty(), "shown text read as a dialog: {wrong:?}");
}

/// The dangerous direction: a real dialog beside the open pane is never missed, in a narrow column too. A dialog
/// takes the place of the input box, and only that box's two rules give the pane's column (`conversation`): the rows
/// are read whole. The card holds the prompt (so a send waits), with the dialog's own options by number and key, and
/// each label starts with the option's words; the pane's words follow in the rows, and may decide its kind.
#[test]
fn a_real_dialog_beside_the_side_pane_is_still_a_card() {
    let pane = guide();
    let status = "  \u{25d4} 30% \u{b7} main";
    let read = |screen: &Screen| {
        let d = screen.detect(AgentKind::Claude).expect("the dialog");
        let holds = matches!(d.kind, Kind::Permission | Kind::Question | Kind::Dialog);
        let keys: Vec<Vec<String>> = d.choices.iter().map(|c| c.keys.clone()).collect();
        let labels: Vec<String> = d.choices.into_iter().map(|c| c.label).collect();
        (d.kind, holds, keys, labels)
    };
    // The same dialog with the pane open and closed: (kind, options by key and label) of the closed one, after the
    // checks that the open one is a card with those options.
    let both = |width: usize, dialog: &[&str]| {
        let (_, holds, keys, labels) = read(&paned(width, dialog, &pane, status));
        let closed = read(&unpaned(dialog, status));
        assert!(holds, "a card that holds the prompt");
        assert_eq!(keys, closed.2, "the dialog's own options");
        assert!(
            labels.iter().zip(&closed.3).all(|(l, c)| l.starts_with(c)),
            "{labels:?}"
        );
        (closed.0, closed.3)
    };
    let line = rule(COLUMN);
    let permission = [
        "\u{23fa} Bash(rm -rf build)",
        "",
        line.as_str(),
        " Bash command",
        "",
        "   rm -rf build",
        "   Remove the build folder",
        "",
        " Do you want to proceed?",
        " \u{276f} 1. Yes",
        "   2. Yes, and don't ask again for rm commands in /work",
        "   3. No",
        "",
        " Esc to cancel \u{b7} Tab to amend",
    ];
    let (kind, labels) = both(COLUMN, &permission);
    assert_eq!(kind, Kind::Permission);
    assert_eq!(
        labels,
        [
            "Yes",
            "Yes, and don't ask again for rm commands in /work",
            "No"
        ]
    );

    // Claude 2.1.326's question: a second rule inside it, above its last option.
    let question = [
        "\u{23fa} I need one answer before I go on.",
        "",
        line.as_str(),
        " \u{2610} Colour",
        "",
        "Which colour should the button be?",
        "",
        "\u{276f} 1. Red",
        "     The brand colour",
        "  2. Blue",
        "  3. Type something.",
        line.as_str(),
        "  4. Chat about this",
        "",
        "Enter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel",
    ];
    let (kind, labels) = both(COLUMN, &question);
    assert_eq!(kind, Kind::Question);
    assert_eq!(
        labels,
        ["Red", "Blue", "Type something.", "Chat about this"]
    );

    // A narrow column wraps the long option onto a second row.
    let narrow = rule(40);
    let wrapped = [
        "\u{23fa} Bash(rm -rf build)",
        "",
        narrow.as_str(),
        " Bash command",
        "",
        "   rm -rf build",
        "",
        " Do you want to proceed?",
        " \u{276f} 1. Yes",
        "   2. Yes, and don't ask again for rm",
        "      commands in /work",
        "   3. No",
        "",
        " Esc to cancel \u{b7} Tab to amend",
    ];
    let (kind, labels) = both(40, &wrapped);
    assert_eq!(kind, Kind::Permission);
    assert_eq!(labels, ["Yes", "Yes, and don't ask again for rm", "No"]);
}

/// A real dialog keeps its own kind under shown text that reads like another one: the words are read from the
/// dialog's region (from its rule down), not from the transcript above it.
#[test]
fn a_dialog_under_shown_text_keeps_its_own_kind() {
    let line = rule(100);
    let ask = ["Do you want", "to proceed?"].join(" ");
    let screen = drawn(&[
        "\u{23fa} Bash(git diff docs/prompts.md)".into(),
        format!("  \u{23bf}  +{ask}"),
        "     +Esc to cancel \u{b7} Tab to amend".into(),
        "".into(),
        line.clone(),
        " \u{2610} Colour".into(),
        "".into(),
        "Which colour?".into(),
        "".into(),
        "\u{276f} 1. red".into(),
        "  2. blue".into(),
        line,
        "".into(),
        "Enter to select \u{b7} Esc to cancel".into(),
    ]);
    let d = screen.detect(AgentKind::Claude).expect("the question");
    assert_eq!(d.kind, Kind::Question);
    assert_eq!(d.choices.len(), 2);
}

/// Codex draws a `›` row of its own inside some dialogs: a question's answer field or notes row, the cursor of a list
/// without numbers. Such a row is not its composer (that has the composer's shape and a path at the end of its
/// footer), so the dialog over it is read. Hand-built from Codex's layouts: no recorded frame of its question overlay
/// exists.
#[test]
fn a_codex_dialog_with_a_mark_row_of_its_own_is_still_read() {
    let run = ["Would you like to run", "the following command?"].join(" ");
    let trust = ["Trust this", "folder?"].join(" ");
    let question = |mark: &str, pad: &str| {
        vec![
            "  Question 1/2 (2 unanswered)".to_string(),
            "  Which approach?".into(),
            "".into(),
            format!("{mark}1. Small change  Only the reader"),
            format!("{pad}2. Large change  The reader and the queue"),
            format!("{pad}3. None of the above"),
            "".into(),
            "\u{203a} Add notes".into(),
            "".into(),
            "  tab to add notes | enter to submit answer | esc to interrupt".into(),
        ]
    };
    let list = |first: &str, second: &str| {
        vec![
            format!("  {trust} Codex can read, edit, and run files here."),
            "".into(),
            format!("{first}Trust and continue"),
            format!("{second}Quit"),
            "".into(),
            "  enter continue \u{b7} esc quit".into(),
        ]
    };
    let frames = [
        (
            "a question's answer field",
            vec![
                "\u{2022} I need one answer.".to_string(),
                "".into(),
                "  Question 1/1 (1 unanswered)".into(),
                "  What should the file be called?".into(),
                "".into(),
                "\u{203a} Type your answer".into(),
                "".into(),
                "  enter to submit answer | esc to interrupt".into(),
            ],
            (Kind::Question, 0),
        ),
        (
            "a notes row, the cursor indented",
            question("  \u{203a} ", "    "),
            (Kind::Question, 3),
        ),
        (
            "a notes row, no cursor mark",
            question("  ", "  "),
            (Kind::Question, 3),
        ),
        (
            "a list without numbers",
            list("\u{203a} ", "  "),
            (Kind::Dialog, 0),
        ),
        (
            "a list without numbers, the cursor on its last row",
            list("  ", "\u{203a} "),
            (Kind::Dialog, 0),
        ),
        (
            "an approval without numbers",
            vec![
                format!("  {run}"),
                "".into(),
                "  $ touch done".into(),
                "".into(),
                "\u{203a} Yes, proceed (y)".into(),
                "  No, and tell Codex what to do differently (esc)".into(),
                "".into(),
                "  Press enter to confirm or esc to cancel".into(),
            ],
            (Kind::Permission, 0),
        ),
    ];
    let wrong: Vec<_> = frames
        .into_iter()
        .filter_map(|(name, rows, want)| {
            let found = drawn(&rows)
                .detect(AgentKind::Codex)
                .map(|d| (d.kind, d.choices.len()));
            (found != Some(want)).then_some((name, found))
        })
        .collect();
    assert!(wrong.is_empty(), "a Codex dialog was not read: {wrong:?}");
}

/// A card says what the user approves. Rows the agent only shows (rule characters, then a bar) must not cut it: a
/// command's end right of that column would be hidden. Only the two rules of Claude's own input box give the pane's
/// column, and a dialog is not under that box.
#[test]
fn shown_rows_of_rule_and_bar_cut_no_card() {
    let ask = ["Do you want", "to proceed?"].join(" ");
    let shown = format!("{}\u{2502}", rule(30));
    let dialog = [
        rule(100),
        " Bash command".into(),
        "".into(),
        "   rm -rf build && echo aaaaaa\u{2502}; echo the-rest".into(),
        "".into(),
        format!(" {ask}"),
        " \u{276f} 1. Yes".into(),
        "   2. No".into(),
        "".into(),
        " Esc to cancel \u{b7} Tab to amend".into(),
    ];
    let above = [
        ("one row", vec![shown.clone(), "".into()]),
        (
            "a whole box",
            vec![shown.clone(), "\u{276f} ".into(), shown.clone(), "".into()],
        ),
    ];
    for (name, above) in above {
        let d = drawn(&[above, dialog.to_vec()].concat())
            .detect(AgentKind::Claude)
            .expect(name);
        assert_eq!((d.kind, d.choices.len()), (Kind::Permission, 2), "{name}");
        assert!(d.text.contains("; echo the-rest"), "{name}: {}", d.text);
    }
}
