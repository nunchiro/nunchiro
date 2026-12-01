use nunchiro_core::{api::AgentKind, queue::Kind, waiting::screen::Screen};
#[test]
fn split_ansi_trust_dialog_is_current_screen_state() {
    let mut screen = Screen::new(160, 50);
    screen.feed(b"\x1b[2J\x1b[HTrust this fol");
    screen.feed(b"der?\r\n1. Trust and continue\r\n2. Quit");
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
        s.feed(b"\x1b[HTrust this folder?");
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
const COLUMN: usize = 60;
fn rule(width: usize) -> String {
    "\u{2500}".repeat(width)
}
/// A screen of `rows`, as an agent that redraws from the top writes it.
fn drawn(rows: &[String]) -> Screen {
    let mut screen = Screen::new(140, 40);
    screen.feed(format!("\x1b[2J\x1b[H{}", rows.join("\r\n")).as_bytes());
    screen
}
/// A Claude Code screen with its side pane open: the conversation column (`width` wide) on the left, the pane right
/// of a `│` bar, the status line under both.
fn paned(width: usize, conversation: &[&str], pane: &[&str], status: &str) -> Screen {
    let mut rows: Vec<String> = (0..conversation.len().max(pane.len()))
        .map(|i| {
            let left = conversation.get(i).copied().unwrap_or("");
            let right = pane.get(i).copied().unwrap_or("");
            format!("{left:<width$}\u{2502}{right}")
        })
        .collect();
    rows.push(status.into());
    drawn(&rows)
}
/// The same conversation with the pane closed.
fn unpaned(conversation: &[&str], status: &str) -> Screen {
    let mut rows: Vec<String> = conversation.iter().map(|r| r.to_string()).collect();
    rows.push(status.into());
    drawn(&rows)
}
/// A guide about permission prompts, as the side pane shows the file: a line-number gutter, then the file's words.
/// They read like a prompt (its question, numbered options, the key footer) above, beside and below the input box.
fn guide() -> Vec<String> {
    let ask = ["Do you want", "to proceed?"].join(" ");
    [
        " docs/permissions-guide.md".to_string(),
        "  1  # How a permission prompt reads".into(),
        format!("  2  A prompt asks: {ask} [ ask ]"),
        "  3  ".into(),
        "  4  The agent stops and shows numbered options:".into(),
        "  5  ".into(),
        "  6      Bash command".into(),
        format!("  7      {ask}"),
        "  8      \u{276f} 1. Yes".into(),
        "  9        2. Yes, and don't ask again".into(),
        " 10        3. No".into(),
        " 11  ".into(),
        format!(" 12  Modes: [ ask ]  [ auto ]  {ask}"),
        " 13      Esc to cancel \u{b7} Tab to amend".into(),
    ]
    .into()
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
const WORKING: &str =
    "  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle) \u{b7} esc to interrupt";

#[test]
fn text_in_claudes_side_pane_is_no_dialog() {
    let line = rule(COLUMN);
    let conversation = [
        "\u{23fa} Update(docs/permissions-guide.md)",
        "  \u{23bf}  Updated docs/permissions-guide.md with 9 additions",
        "",
        "\u{273b} Working\u{2026} (41s \u{b7} esc to interrupt)",
        "",
        line.as_str(),
        "\u{276f} ",
        line.as_str(),
    ];
    let guide = guide();
    let pane: Vec<&str> = guide.iter().map(String::as_str).collect();
    let screen = paned(COLUMN, &conversation, &pane, WORKING);
    let found = screen
        .detect(AgentKind::Claude)
        .map(|d| (d.kind, d.choices.len()));
    assert_eq!(found, None, "the pane's file is not the agent's dialog");
    assert_eq!(
        observed("pane", AgentKind::Claude, &screen),
        (0, true),
        "no pending item, still working"
    );
}

#[test]
fn text_the_agent_only_shows_is_no_dialog() {
    let line = rule(100);
    let ask = ["Do you want", "to proceed?"].join(" ");
    let run = ["Would you like to run", "the following command?"].join(" ");
    // The agents' folder-trust questions, in pieces: this file's own source, printed by a working seat, was read as
    // a dialog (seen on a real seat: a "dialog" item from the screen, and a prompt to it refused).
    let trust = ["Trust this", "folder?"].join(" ");
    let safety = ["Is this a project you created", "or one you trust?"].join(" ");
    let (no, yes) = (
        ["No,", "exit"].join(" "),
        ["Yes, I trust", "this folder"].join(" "),
    );
    let short = rule(64);
    let frames: [(&str, AgentKind, Vec<String>); 7] = [
        (
            // A lead's own words at the end of its turn: it tells the user that a worker waits on a trust screen
            // (seen on a real lead: read as blocked, a "dialog" item with no choices). The helper's turn still
            // runs; what counts here is that nothing is read, filed or held.
            "prose",
            AgentKind::Claude,
            vec![
                "\u{23fa} The review has not started yet. The Reviewer (Codex) waits on".into(),
                "  a folder-trust screen, and only you can answer that screen.".into(),
                "".into(),
                format!("  \u{2192} What the screen asks. It asks \"{trust}\" for the"),
                "  worktree repo/mod, and it saves your answer.".into(),
                "".into(),
                "  \u{2192} Your choices. Choose \"1. Trust and continue\" in the Reviewer".into(),
                "  session, and the review starts. Choose \"2. Quit\", and there".into(),
                "  is no review.".into(),
                "".into(),
                "  Do you want to trust the folder for the Reviewer session?".into(),
                "".into(),
                "\u{273b} Worked for 7s".into(),
                "".into(),
                short.clone(),
                "\u{276f} ".into(),
                short,
                "  \u{23f5}\u{23f5} bypass permissions on (shift+tab to cycle) \u{b7} \u{2190} 2 agents".into(),
            ],
        ),
        (
            // A test's source in tool output: the words of Codex's trust question in one line of code.
            "trust-source",
            AgentKind::Claude,
            vec![
                "\u{23fa} Bash(sed -n 1,12p crates/nunchiro-core/tests/waiting_sources.rs)".into(),
                format!(
                    "  \u{23bf}  screen.feed(b\"{trust}\\r\\n1. Trust and continue\\r\\n2. Quit\");"
                ),
                "     let item = screen.detect(AgentKind::Codex).unwrap();".into(),
                "".into(),
                "\u{2736} Working\u{2026} (2s \u{b7} esc to interrupt)".into(),
                "".into(),
                line.clone(),
                "\u{276f} ".into(),
                line.clone(),
                WORKING.into(),
            ],
        ),
        (
            // A file view that holds both agents' trust questions row for row, as a dialog would draw them.
            "trust-file",
            AgentKind::Claude,
            vec![
                "\u{23fa} Read(docs/start-screens.md)".into(),
                format!("  \u{23bf}  {trust}"),
                "     1. Trust and continue".into(),
                "     2. Quit".into(),
                format!("     {safety}"),
                format!("     \u{276f} {no}"),
                format!("       {yes}"),
                "     Enter to confirm \u{b7} Esc to cancel".into(),
                "".into(),
                "\u{2736} Working\u{2026} (2s \u{b7} esc to interrupt)".into(),
                "".into(),
                line.clone(),
                "\u{276f} ".into(),
                line.clone(),
                WORKING.into(),
            ],
        ),
        (
            "trust-codex",
            AgentKind::Codex,
            vec![
                "\u{203a} show me the start screens file".into(),
                "".into(),
                "\u{2022} Ran cat docs/start-screens.md".into(),
                format!("  \u{2514} {trust}"),
                "    1. Trust and continue".into(),
                "    2. Quit".into(),
                "".into(),
                "\u{2022} Working (4s \u{2022} esc to interrupt)".into(),
                "".into(),
                "\u{203a} Ask Codex to do anything".into(),
                "".into(),
                "  gpt-5.2-codex high \u{b7} ~/project".into(),
            ],
        ),
        (
            // A diff hunk in tool output: numbered lines, a prompt's question and its key footer.
            "diff",
            AgentKind::Claude,
            vec![
                "\u{23fa} Bash(git diff docs/prompts.md)".into(),
                "  \u{23bf}  @@ -1,4 +1,8 @@".into(),
                "     1. Read the command".into(),
                "     2. Answer the prompt".into(),
                format!("     +{ask}"),
                "     +\u{276f} 1. Yes".into(),
                "     +  2. No".into(),
                "     +Esc to cancel \u{b7} Tab to amend".into(),
                "".into(),
                "\u{2736} Working\u{2026} (9s \u{b7} esc to interrupt)".into(),
                "".into(),
                line.clone(),
                "\u{276f} ".into(),
                line.clone(),
                WORKING.into(),
            ],
        ),
        (
            // The agent quotes a question it was asked earlier.
            "quote",
            AgentKind::Claude,
            vec![
                "\u{276f} what did you ask me before?".into(),
                "".into(),
                "\u{23fa} Earlier this session showed:".into(),
                "".into(),
                "  > Which colour?".into(),
                "  > \u{276f} 1. red".into(),
                "  >   2. blue".into(),
                "  > Enter to select \u{b7} Esc to cancel".into(),
                "".into(),
                "\u{2736} Working\u{2026} (3s \u{b7} esc to interrupt)".into(),
                "".into(),
                line.clone(),
                "\u{276f} ".into(),
                line.clone(),
                WORKING.into(),
            ],
        ),
        (
            // Codex shows a file that holds its own approval prompt, above its composer.
            "codex",
            AgentKind::Codex,
            vec![
                "\u{203a} show me the approvals guide".into(),
                "".into(),
                "\u{2022} Ran cat docs/approvals.md".into(),
                format!("  \u{2514} {run}"),
                "      $ rm -rf build".into(),
                "    \u{203a} 1. Yes, proceed (y)".into(),
                "      2. No, and tell Codex what to do differently (esc)".into(),
                "    Press enter to confirm or esc to cancel".into(),
                "".into(),
                "\u{2022} Working (12s \u{2022} esc to interrupt)".into(),
                "".into(),
                "\u{203a} Ask Codex to do anything".into(),
                "".into(),
                "  gpt-5.2-codex high \u{b7} ~/project".into(),
            ],
        ),
    ];
    // Every frame is read before the check, so a failure names all of them: (frame, what was read, pending items,
    // still working with no prompt held).
    let wrong: Vec<_> = frames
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

/// The dangerous direction: a real dialog is still read with the pane open, with its own options and its own text
/// (the card's text decides its id, so the pane must not change it), in a narrow column too.
#[test]
fn a_real_dialog_beside_the_side_pane_reads_as_without_it() {
    let guide = guide();
    let pane: Vec<&str> = guide.iter().map(String::as_str).collect();
    let status = "  \u{25d4} 30% \u{b7} main";
    let read = |screen: &Screen| {
        let d = screen.detect(AgentKind::Claude).expect("the dialog");
        let labels: Vec<String> = d.choices.into_iter().map(|c| c.label).collect();
        (d.kind, labels, d.text)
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
    let (kind, labels, text) = read(&paned(COLUMN, &permission, &pane, status));
    assert_eq!(kind, Kind::Permission);
    assert_eq!(
        labels,
        [
            "Yes",
            "Yes, and don't ask again for rm commands in /work",
            "No"
        ]
    );
    assert!(
        text.contains("rm -rf build") && !text.contains("guide"),
        "{text}"
    );
    assert_eq!(
        (kind, labels, text),
        read(&unpaned(&permission, status)),
        "the pane changes nothing"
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
    let (kind, labels, text) = read(&paned(COLUMN, &question, &pane, status));
    assert_eq!(kind, Kind::Question);
    assert_eq!(
        labels,
        ["Red", "Blue", "Type something.", "Chat about this"]
    );
    assert_eq!(
        (kind, labels, text),
        read(&unpaned(&question, status)),
        "the pane changes nothing"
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
    let (kind, labels, text) = read(&paned(40, &wrapped, &pane, status));
    assert_eq!(kind, Kind::Permission);
    assert_eq!(labels, ["Yes", "Yes, and don't ask again for rm", "No"]);
    assert_eq!((kind, labels, text), read(&unpaned(&wrapped, status)));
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
