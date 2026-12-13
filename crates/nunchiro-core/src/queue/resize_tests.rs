use super::*;

fn queue(tag: &str) -> (PathBuf, Queue) {
    let home = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("queue-resize-{tag}-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let mut q = Queue::open(&home).unwrap();
    q.register("s", AgentKind::Claude, 1).unwrap();
    (home, q)
}
fn choices(second: &str, key: &str) -> Vec<Choice> {
    [("Yes", "1"), (second, key)]
        .iter()
        .map(|(label, key)| Choice {
            label: (*label).into(),
            keys: vec![(*key).into()],
            changes_settings: false,
        })
        .collect()
}
/// Look 11-17 N1: Claude's question card keeps the question and its options through screen redraws (a new frame,
/// a resize) while the screen still shows the question; a frame with another question takes the screen's text.
/// Look 11-17 v4f Home S2-8: a held permission hook still waits 10 minutes later while the window is there, so the
/// card's Allow and Deny go through the hook.
#[test]
fn s2_8_a_held_hook_still_waits_at_ten_minutes() {
    let (home, mut q) = queue("s2-8-hold");
    q.connect(1_000);
    assert!(q.begin_hook("ev", 1_000));
    assert!(q.hold_hook("ev", 1_000));
    let ten = 1_000 + 600_000;
    q.connect(ten - 1_000); // the window's lease, renewed as it is while it is open
    assert!(
        q.hook_waits("ev", ten),
        "10 minutes later the hook still answers the card"
    );
    fs::remove_dir_all(home).unwrap();
}
/// HOLD-CAP-01: permission hook holds last 12 hours (`43_200_000` ms) so multi-line Bash cards stay answerable after
/// extended away periods, while expiring cleanly once past `HOLD_MS`; derived agent hook timeouts keep >= 10 s margin.
#[test]
fn hold_cap_01_permission_hook_hold_is_twelve_hours_and_expires_past_cap() {
    const TWELVE_HOURS_MS: u64 = 12 * 60 * 60 * 1_000;
    assert_eq!(HOLD_MS, TWELVE_HOURS_MS);
    let agent_timeout_secs = HOLD_HOOK_TIMEOUT_SECS;
    assert!(agent_timeout_secs * 1_000 >= HOLD_MS + 10_000);
    let codex_args = crate::outward::codex_args("/opt/n/nunchiro hook outward --codex", None);
    let expected_timeout = format!("timeout={agent_timeout_secs}");
    assert!(
        codex_args[3].contains(&expected_timeout),
        "expected {expected_timeout} in {}",
        codex_args[3]
    );

    let (home, mut q) = queue("hold-cap-12h");
    let t0 = 1_000;
    let ask = serde_json::json!({
        "tool_name": "Bash",
        "tool_use_id": "tu-1",
        "tool_input": {"command": "echo line1\necho line2"},
        "nunchiro_event_id": "ev-live"
    });
    q.observe("s", "PermissionRequest", &ask, "hook", t0)
        .unwrap();
    q.connect(t0);
    assert!(q.begin_hook("ev-live", t0));
    assert!(q.hold_hook("ev-live", t0));
    let item = q
        .items()
        .into_iter()
        .find(|i| i.hook_event_id.as_deref() == Some("ev-live"))
        .unwrap();

    for offset in [
        60 * 60 * 1_000,     // 1 hour
        6 * 60 * 60 * 1_000, // 6 hours
        TWELVE_HOURS_MS - 1, // last ms before cap
    ] {
        let now = t0 + offset;
        q.connect(now - 1_000);
        assert!(q.hook_waits("ev-live", now), "still waiting at +{offset}ms");
        assert!(q.hook_live(&item, now), "still live at +{offset}ms");
    }

    // Past HOLD_MS: expires cleanly and cannot be answered through the hook.
    let expired = t0 + TWELVE_HOURS_MS;
    q.connect(expired - 1_000);
    assert!(!q.hook_waits("ev-live", expired));
    assert!(!q.hook_live(&item, expired));
    assert!(!q.answer_hook(&item, true, expired).unwrap());

    // Answering a 6-hour-old held permission card succeeds through the hook (separate event so time stays monotonic).
    let t1 = expired + 1_000;
    let ask2 = serde_json::json!({
        "tool_name": "Bash",
        "tool_use_id": "tu-2",
        "tool_input": {"command": "echo a\necho b"},
        "nunchiro_event_id": "ev-answer"
    });
    q.observe("s", "PermissionRequest", &ask2, "hook", t1)
        .unwrap();
    q.connect(t1);
    assert!(q.begin_hook("ev-answer", t1));
    assert!(q.hold_hook("ev-answer", t1));
    let item2 = q
        .items()
        .into_iter()
        .find(|i| i.hook_event_id.as_deref() == Some("ev-answer"))
        .unwrap();
    let six_hours = t1 + 6 * 60 * 60 * 1_000;
    q.connect(six_hours - 1_000);
    assert!(q.answer_hook(&item2, true, six_hours).unwrap());
    let resp = q.hook_response("ev-answer").expect("allow response");
    assert_eq!(
        resp["hookSpecificOutput"]["decision"]["behavior"],
        serde_json::json!("allow")
    );

    // Capped hold respects LEGACY_HOLD_MS (30 min) for pre-upgrade reattached sessions.
    let t2 = six_hours + 1_000;
    let ask3 = serde_json::json!({
        "tool_name": "Bash",
        "tool_use_id": "tu-3",
        "tool_input": {"command": "npm publish"},
        "nunchiro_event_id": "ev-legacy-cap"
    });
    q.observe("s", "PermissionRequest", &ask3, "hook", t2)
        .unwrap();
    q.connect(t2);
    assert!(q.begin_hook("ev-legacy-cap", t2));
    assert!(q.hold_hook_capped("ev-legacy-cap", t2, LEGACY_HOLD_MS));
    q.connect(t2 + LEGACY_HOLD_MS - 1_000);
    assert!(q.hook_waits("ev-legacy-cap", t2 + LEGACY_HOLD_MS - 1));
    assert!(!q.hook_waits("ev-legacy-cap", t2 + LEGACY_HOLD_MS));
    fs::remove_dir_all(home).unwrap();
}
/// A Codex approval prompt is read from the screen only, so its card stays risky whatever command it shows.
#[test]
fn w10_codex_prompt_stays_risky() {
    let (home, mut q) = queue("w10-codex");
    q.register("c", AgentKind::Codex, 1).unwrap();
    let text = "  Would you like to run the following command?\n\n  $ ls -la\n\n\u{203a} 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n".to_string();
    q.screen("c", Kind::Permission, text, choices("No", "2"), 10)
        .unwrap();
    let mut item = q.items().into_iter().find(|i| i.session_id == "c").unwrap();
    q.annotate(&mut item, &home, false, None);
    assert!(item.risky);
    fs::remove_dir_all(home).unwrap();
}
/// Look v31 a S2-1: a read tool of the Home lock's allow list, asked by a locked seat, is not risky and carries its
/// tool name for the card. The same tool from a session without the lock (a project's own server may take the
/// connector's name), a send tool and an unknown MCP tool stay risky; each still carries its name.
#[test]
fn v31_a_home_seat_mail_read_is_not_risky_and_names_its_tool() {
    let (home, mut q) = queue("v31-a");
    for (n, (tool, locked, risky)) in [
        ("mcp__claude_ai_Gmail__search_threads", true, false),
        ("mcp__claude_ai_Google_Calendar__list_events", true, false),
        ("mcp__claude_ai_Gmail__search_threads", false, true),
        ("mcp__claude_ai_Gmail__send_message", true, true),
        ("mcp__claude_ai_Gmail__trash_thread", true, true),
        ("mcp__other__search_threads", true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let event = format!("ev{n}");
        let ask = serde_json::json!({"tool_name": tool, "tool_use_id": event, "tool_input": {"query": format!("in:inbox {n}")}, "nunchiro_event_id": event});
        q.observe("s", "PermissionRequest", &ask, "hook", 10 + n as u64)
            .unwrap();
        let mut item = q
            .items()
            .into_iter()
            .find(|i| i.hook_event_id.as_deref() == Some(event.as_str()))
            .unwrap();
        q.annotate(&mut item, &home, locked, None);
        assert_eq!(item.risky, risky, "{tool} locked {locked}");
        assert_eq!(item.tool.as_deref(), Some(tool));
    }
    fs::remove_dir_all(home).unwrap();
}
/// Ticket 1130 S1: an outward call's card names its kind and is risky (no "allow always"); a read is no kind.
#[test]
fn t1130_outward_card_names_its_kind() {
    let (home, mut q) = queue("t1130");
    for (n, (tool, input, kind)) in [
        (
            "mcp__claude_ai_Gmail__send_message",
            serde_json::json!({"to": ["a@example.org"]}),
            Some("mail"),
        ),
        (
            "Bash",
            serde_json::json!({"command": "npm publish"}),
            Some("publish"),
        ),
        ("Bash", serde_json::json!({"command": "git push"}), None),
        (
            "mcp__claude_ai_Gmail__search_threads",
            serde_json::json!({"query": "x"}),
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let event = format!("ev{n}");
        let ask = serde_json::json!({"tool_name": tool, "tool_use_id": event, "tool_input": input, "nunchiro_event_id": event});
        q.observe("s", "PermissionRequest", &ask, "hook", 10 + n as u64)
            .unwrap();
        let mut item = q
            .items()
            .into_iter()
            .find(|i| i.hook_event_id.as_deref() == Some(event.as_str()))
            .unwrap();
        q.annotate(&mut item, &home, false, None);
        assert_eq!(item.outward.as_deref(), kind, "{tool}");
        if kind.is_some() {
            assert!(item.risky && item.allow_always.is_none(), "{tool}");
        }
    }
    fs::remove_dir_all(home).unwrap();
}
/// A Home seat's desktop words (`osascript`, `shortcuts run`, `open -a`) are outward on its card, as its hook asks for
/// them; outside Home they are not. What the session read is the caller's to give, and it takes the session rule away.
#[test]
fn a_home_seat_card_names_its_desktop_words_and_takes_what_was_read() {
    let (home, mut q) = queue("home-words");
    for (n, command) in ["osascript -e '1'", "shortcuts run SendMail", "open -a Mail"]
        .into_iter()
        .enumerate()
    {
        let event = format!("ev{n}");
        let ask = serde_json::json!({"tool_name": "Bash", "tool_use_id": event,
            "tool_input": {"command": command}, "nunchiro_event_id": event});
        q.observe("s", "PermissionRequest", &ask, "hook", 10 + n as u64)
            .unwrap();
        let item = q
            .items()
            .into_iter()
            .find(|i| i.hook_event_id.as_deref() == Some(event.as_str()))
            .unwrap();
        let shown = |locked, read| {
            let mut item = item.clone();
            q.annotate(&mut item, &home, locked, read);
            item
        };
        let locked = shown(true, None);
        assert_eq!(locked.outward.as_deref(), Some("publish"), "{command}");
        assert!(locked.risky, "{command}");
        assert_eq!(shown(false, None).outward, None, "{command}");
        let read = shown(false, Some(crate::team::Source::Web));
        assert_eq!(read.after_reading, Some(crate::team::Source::Web));
        assert_eq!(read.allow_always, None, "{command}");
    }
    fs::remove_dir_all(home).unwrap();
}
/// U3 (K1): a hooked outward call and an ACP request keep their marks on disk: after a restart (a new `Queue` on
/// the same file, `tools` empty) the annotated copy still names the outward kind, and an elicitation keeps its mark.
#[test]
fn policy_mf1_outward_and_elicitation_marks_survive_a_restart() {
    let (home, mut q) = queue("mf1");
    let ask = serde_json::json!({"tool_name": "mcp__claude_ai_Gmail__send_message", "tool_use_id": "ev", "tool_input": {"to": ["a@example.org"]}, "nunchiro_event_id": "ev"});
    q.observe("s", "PermissionRequest", &ask, "hook", 10)
        .unwrap();
    q.register("a", AgentKind::Acp, 1).unwrap();
    let post = q
        .acp_ask_with(
            "a",
            Kind::Permission,
            "Allow: Send message".into(),
            (None, Some("post".into())),
        )
        .unwrap();
    let asked = q
        .acp_ask_with(
            "a",
            Kind::Permission,
            "Which schema?".into(),
            (Some(ELICITATION.into()), None),
        )
        .unwrap();
    drop(q);
    let q = Queue::open(&home).unwrap();
    let annotated = |pick: &dyn Fn(&Decision) -> bool| {
        let mut item = q.items().into_iter().find(|i| pick(i)).unwrap();
        q.annotate(&mut item, &home, false, None);
        item
    };
    // A restart clears the hook id (`open`): the item is found by its source.
    let hooked = annotated(&|i| i.sources.contains("hook"));
    assert_eq!(hooked.outward.as_deref(), Some("mail"));
    assert_eq!(
        hooked.tool.as_deref(),
        Some("mcp__claude_ai_Gmail__send_message")
    );
    assert_eq!(
        annotated(&|i| i.id == post).outward.as_deref(),
        Some("post")
    );
    assert_eq!(
        annotated(&|i| i.id == asked).tool.as_deref(),
        Some(ELICITATION)
    );
    fs::remove_dir_all(home).unwrap();
}

/// R2-SF-1 / R3-MF-2 / R3-MF-3: in-place slot reuse preserves `tool`/`outward` marks while the same hooked MCP prompt
/// stays on screen (live windowless, redrawn, and post-restart), and clears them when a different prompt takes the slot.
#[test]
fn policy_r2_sf1_slot_reuse_clears_stale_outward_marks_on_new_prompt() {
    let (home, mut q) = queue("r2-sf1");
    let ask = serde_json::json!({
        "tool_name": "mcp__claude_ai_Gmail__send_message",
        "tool_use_id": "ev1",
        "tool_input": {"to": ["a@example.org"]},
        "nunchiro_event_id": "ev1"
    });
    q.observe("s", "PermissionRequest", &ask, "hook", 10)
        .unwrap();
    let id1 = q.items()[0].id.clone();
    assert_eq!(q.decision(&id1).unwrap().outward.as_deref(), Some("mail"));
    // 1. Live windowless wrapped screen frame for the SAME outward MCP prompt keeps marks across reset_replaced_item.
    q.upsert(
        "s",
        "main",
        Kind::Permission,
        "● claude_ai_Gmail - send_message\n  (MCP)\nDo you want to proceed?".into(),
        vec![],
        Evidence {
            source: "screen",
            at: 15,
            hook: None,
        },
    )
    .unwrap();
    assert_eq!(q.items().len(), 1);
    let kept1 = q.items().into_iter().find(|i| i.session_id == "s").unwrap();
    assert_ne!(kept1.id, id1, "reset_replaced_item must run in-place");
    assert_eq!(
        kept1.tool.as_deref(),
        Some("mcp__claude_ai_Gmail__send_message")
    );
    assert_eq!(kept1.outward.as_deref(), Some("mail"));
    // 2. A subsequent box-gutter redraw with multi-line wrapped arguments still preserves marks.
    q.upsert(
        "s",
        "main",
        Kind::Permission,
        "│ Tool use │\n│   claude_ai_Gmail - send_message(to: [\"a@example.org\"], │\n│   body: \"hello\") (MCP) │\n│ Do you want to proceed? │".into(),
        vec![],
        Evidence {
            source: "screen",
            at: 18,
            hook: None,
        },
    )
    .unwrap();
    assert_eq!(q.items().len(), 1);
    let kept2 = q.items().into_iter().find(|i| i.session_id == "s").unwrap();
    assert_ne!(kept2.id, kept1.id);
    assert_eq!(
        kept2.tool.as_deref(),
        Some("mcp__claude_ai_Gmail__send_message")
    );
    assert_eq!(kept2.outward.as_deref(), Some("mail"));
    // 3. Reusing the SAME non-empty "main" slot for a different local prompt clears stale outward marks.
    q.upsert(
        "s",
        "main",
        Kind::Permission,
        "Allow Bash: cargo test".into(),
        vec![],
        Evidence {
            source: "screen",
            at: 20,
            hook: None,
        },
    )
    .unwrap();
    assert_eq!(q.items().len(), 1);
    let item2 = q.items().into_iter().find(|i| i.session_id == "s").unwrap();
    assert_ne!(item2.id, kept2.id);
    assert_eq!(item2.tool, None, "new prompt must clear stale outward tool");
    assert_eq!(
        item2.outward, None,
        "new prompt must clear stale outward mark"
    );
    fs::remove_dir_all(home).unwrap();
    // 4. Post-restart reconciliation (Queue::open) preserves marks for argument-bearing wrapped MCP, clears for another.
    let (home2, mut q2) = queue("r2-sf1-reopen");
    q2.observe("s", "PermissionRequest", &ask, "hook", 25)
        .unwrap();
    let mut reopened = Queue::open(&home2).unwrap();
    reopened
        .upsert(
            "s",
            "main",
            Kind::Permission,
            "Tool use\n  claude_ai_Gmail - send_message(to: [\"a@example.org\"],\n  body: \"hello\") (MCP)\nDo you want to proceed?".into(),
            vec![],
            Evidence {
                source: "screen",
                at: 25,
                hook: None,
            },
        )
        .unwrap();
    let s2 = reopened
        .items()
        .into_iter()
        .find(|i| i.session_id == "s")
        .unwrap();
    assert_eq!(
        s2.tool.as_deref(),
        Some("mcp__claude_ai_Gmail__send_message")
    );
    assert_eq!(s2.outward.as_deref(), Some("mail"));
    reopened
        .upsert(
            "s",
            "main",
            Kind::Permission,
            "Tool use\n  fs - write_file(file_path: \"/p/a.txt\",\n  content: \"hi\") (MCP)\nDo you want to proceed?".into(),
            vec![],
            Evidence {
                source: "screen",
                at: 25,
                hook: None,
            },
        )
        .unwrap();
    let s2_other = reopened
        .items()
        .into_iter()
        .find(|i| i.session_id == "s")
        .unwrap();
    assert_eq!(s2_other.tool, None);
    assert_eq!(s2_other.outward, None);
    fs::remove_dir_all(home2).unwrap();
}
#[test]
fn n1_question_keeps_its_words_through_redraws() {
    let (home, mut q) = queue("n1");
    let input = serde_json::json!({"questions":[{"question":"Which name should go in the first-line comment of test_app.py?","options":[{"label":"alpha"},{"label":"beta"}]}]});
    let rule = "─".repeat(30);
    let frame = |tail: &str| {
        format!(
            "{rule}\n ☐ Name\n\nWhich name should go in the first-line comment\nof test_app.py?\n\n❯ 1. alpha\n  2. beta\n{rule}\n  4. Chat about this{tail}\n\nEnter to select"
        )
    };
    q.observe(
        "s",
        "Question",
        &serde_json::json!({"tool_input": input}),
        "transcript",
        900,
    )
    .unwrap();
    q.screen("s", Kind::Question, frame(""), choices("beta", "2"), 901)
        .unwrap();
    q.screen("s", Kind::Question, frame(" "), choices("beta", "2"), 902)
        .unwrap();
    q.resized("s", 1000);
    q.screen("s", Kind::Question, frame("  "), choices("beta", "2"), 1001)
        .unwrap();
    let items = q.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].text, input.to_string());
    let other = format!("{rule}\nPick a colour?\n❯ 1. red\n  2. blue");
    q.screen(
        "s",
        Kind::Question,
        other.clone(),
        choices("blue", "2"),
        1500,
    )
    .unwrap();
    assert_eq!(q.items()[0].text, other);
    fs::remove_dir_all(home).unwrap();
}
/// Look 1117 v10 N10-S2-5: Claude's plan approval is a question (no risky permission): its hook makes a question
/// item, the "Ready to code?" dialog (its question below a rule under the plan) is read as a question with Claude's own
/// options, and the card keeps the plan.
#[test]
fn n10_s2_5_plan_approval_is_a_question_with_the_plan() {
    let (home, mut q) = queue("n10-plan");
    let input = serde_json::json!({"plan":"# Create plan.txt\n\n## Context\nThe user wants a new file `plan.txt` in the repo root."});
    q.observe(
        "s",
        "PermissionRequest",
        &serde_json::json!({"tool_name":"ExitPlanMode","tool_input":input,"nunchiro_event_id":"ev"}),
        "hook",
        900,
    )
    .unwrap();
    assert_eq!(q.items()[0].kind, Kind::Question);
    let rule = "─".repeat(40);
    let dash = "╌".repeat(40);
    let frame = format!(
        "{rule}\n Ready to code?\n\n Here is Claude's plan:\n{dash}\n Create plan.txt\n\n Context\n\n The user wants a new file plan.txt in the\n repo root.\n{dash}\n\n{rule}\n Claude has written up a plan and is ready to execute. Would you like to proceed?\n\n ❯ 1. Yes, and switch to BYPASS PERMISSIONS\n   (no further prompts) for this session\n   2. Yes, manually approve edits\n   3. Tell Claude what to change\n      shift+tab to approve with this feedback\n"
    );
    let mut screen = crate::waiting::screen::Screen::new(100, 30);
    screen.feed(frame.replace('\n', "\r\n").as_bytes());
    let seen = screen.detect(AgentKind::Claude).unwrap();
    assert_eq!(seen.kind, Kind::Question);
    let labels: Vec<_> = seen.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Yes, and switch to BYPASS PERMISSIONS",
            "Yes, manually approve edits",
            "Tell Claude what to change"
        ]
    );
    assert!(seen.choices[0].changes_settings && seen.choices[2].takes_text());
    q.screen("s", seen.kind, seen.text, seen.choices, 1000)
        .unwrap();
    let items = q.items();
    assert_eq!(items.len(), 1);
    assert_eq!(
        (&items[0].kind, items[0].choices.len()),
        (&Kind::Question, 3)
    );
    assert_eq!(
        items[0].text,
        input.to_string(),
        "the card shows the plan, not the screen"
    );
    // Codex look of wave 17 (MUST): an agent never approves a plan, by the answer op or by keys; it may decline.
    assert!(is_plan(&items[0]));
    for yes in [Answer::Choose { index: 1 }, Answer::AllowOnce] {
        assert!(
            crate::grants::check_answer(&items[0], &yes, true).is_err(),
            "{yes:?}"
        );
    }
    assert!(crate::grants::check_answer(&items[0], &Answer::Deny, true).is_ok());
    fs::remove_dir_all(home).unwrap();
}
/// Look 11-18 v9 B N-S2-2: a 40-word question cut short inside a box is still the question; another one is not.
#[test]
fn v9_a_long_question_cut_on_screen_is_still_asked() {
    let q = "This is only a throwaway check of the question flow, so please choose either red or blue, and the Builder will then write your chosen word into the new file w3.txt inside its own worktree.";
    let input = serde_json::json!({"questions":[{"question":q}]}).to_string();
    let screen = "────\n ☐ Word\n│ This is only a throwaway check of the │\n│ question flow, so please choose…    │\n❯ 1. red";
    assert!(asked_on_screen(&Kind::Question, &input, screen));
    assert!(!asked_on_screen(
        &Kind::Question,
        &input,
        "────\nPick a colour?\n❯ 1. red"
    ));
    // Codex look w16: another question with the same eight opening words is not this one.
    let other = "────\n│ This is only a throwaway check of the │\n│ file names, so please pick one │\n❯ 1. a";
    assert!(!asked_on_screen(&Kind::Question, &input, other));
    let whole = format!("────\n{q}\n❯ 1. red\n  2. blue");
    assert!(asked_on_screen(&Kind::Question, &input, &whole));
}
const OLD: &str = "────────\n Bash command\n touch a b\n Do you want to proceed?";
const NEW: &str = "────\n Bash command\n touch a\n b\n\n Do you want to proceed?";

#[test]
fn same_prompt_drops_only_layout() {
    assert!(same_prompt(OLD, NEW));
    assert!(
        same_prompt("│ a b │\n┃ c", "a\n b c ┃"),
        "box sides and wraps are layout"
    );
    // Inside a line every character counts.
    assert!(!same_prompt("rm -rf ./build/", "rm -rf ./build /"));
    assert!(!same_prompt("rm -rf /tmp/a b", "rm -rf /tmp/ab"));
    assert!(!same_prompt("touch a  b", "touch a b"));
    assert!(!same_prompt("echo a│b", "echo ab"));
    assert!(!same_prompt("x\u{a0}y", "xy"));
    assert!(!same_prompt(OLD, &NEW.replace("a\n b", "a\n c")));
    assert!(!same_prompt("Touch a", "touch a"), "case is kept");
    assert!(
        !same_prompt("touch a-b", "touch a b"),
        "a dash is no rule glyph"
    );
}

/// Detects `OLD`, resizes at 1000, then shows `text` with `next` choices at `at`; returns (old id, new id).
fn redraw(text: &str, next: Vec<Choice>, at: u64, resize: bool) -> (String, String) {
    let (home, mut q) = queue("redraw");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let old = q.items()[0].id.clone();
    if resize {
        q.resized("s", 1000);
    }
    q.screen("s", Kind::Permission, text.into(), next.clone(), at)
        .unwrap();
    let items = q.items();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].screen_text.as_deref(), Some(text));
    assert_eq!(items[0].choices, next);
    fs::remove_dir_all(home).unwrap();
    (old, items[0].id.clone())
}

#[test]
fn only_the_same_prompt_redrawn_within_the_grace_keeps_its_id() {
    let (old, new) = redraw(NEW, choices("No", "2"), 1000 + RESIZE_GRACE_MS, true);
    assert_eq!(old, new);
    let (old, new) = redraw(NEW, choices("No", "2"), 1000, false);
    assert_ne!(old, new, "no resize");
    let (old, new) = redraw(NEW, choices("No", "2"), 1001 + RESIZE_GRACE_MS, true);
    assert_ne!(old, new, "grace over");
    let (old, new) = redraw(NEW, choices("No, and tell Claude", "2"), 1000, true);
    assert_ne!(old, new, "changed label");
    let (old, new) = redraw(NEW, choices("No", "3"), 1000, true);
    assert_ne!(old, new, "changed key");
    let (old, new) = redraw(&NEW.replace("b\n", "c\n"), choices("No", "2"), 1000, true);
    assert_ne!(old, new, "changed command");
}

#[test]
fn the_grace_covers_one_redraw() {
    let (home, mut q) = queue("once");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let old = q.items()[0].id.clone();
    q.resized("s", 1000);
    q.screen("s", Kind::Permission, "x".into(), choices("No", "2"), 1000)
        .unwrap();
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "2"), 1001)
        .unwrap();
    assert_ne!(q.items()[0].id, old);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn clear_screen_keeps_a_screen_item_only_within_the_grace() {
    let (home, mut q) = queue("clear");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    q.resized("s", now_ms());
    q.clear_screen("s").unwrap();
    assert_eq!(q.items().len(), 1);
    // The prompt went away during the grace: it goes when the grace ends.
    q.tick(
        now_ms() + RESIZE_GRACE_MS + 1,
        DEFAULT_STALE_MS,
        &BTreeSet::new(),
    )
    .unwrap();
    assert!(q.items().is_empty());
    // v1a-77: a second resize inside the grace does not move the clear later (it used to: the old assertion
    // ticked after a mark moved forward; now the item goes when the FIRST grace ends).
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let t0 = now_ms();
    q.resized("s", t0);
    q.clear_screen("s").unwrap();
    q.resized("s", t0 + 1000);
    q.tick(t0 + RESIZE_GRACE_MS + 1, DEFAULT_STALE_MS, &BTreeSet::new())
        .unwrap();
    assert!(q.items().is_empty());
    // Past the grace a frame without the prompt clears it at once.
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    q.resized("s", now_ms() - RESIZE_GRACE_MS - 1);
    q.clear_screen("s").unwrap();
    assert!(q.items().is_empty());
    fs::remove_dir_all(home).unwrap();
}

fn tick_at(q: &mut Queue, now: u64) {
    q.tick(now, DEFAULT_STALE_MS, &BTreeSet::new()).unwrap();
}

#[test]
fn a_used_grace_is_not_rearmed() {
    let (home, mut q) = queue("rearm");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let first = q.items()[0].id.clone();
    q.resized("s", 1000);
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "2"), 1100)
        .unwrap();
    assert_eq!(q.items()[0].id, first, "the one redraw keeps the id");
    q.resized("s", now_ms());
    q.clear_screen("s").unwrap();
    assert!(q.items().is_empty(), "a used grace was re-armed");
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "2"), 1200)
        .unwrap();
    assert_ne!(q.items()[0].id, first);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn two_resizes_before_the_redraw_keep_the_id() {
    for (redraw_at, kept) in [
        (1300, true),
        (1000 + RESIZE_GRACE_MS, true),
        (1001 + RESIZE_GRACE_MS, false),
    ] {
        let (home, mut q) = queue("two");
        q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
            .unwrap();
        let first = q.items()[0].id.clone();
        q.resized("s", 1000);
        q.resized("s", 1100); // does not move the mark: the grace runs from 1000
        q.screen(
            "s",
            Kind::Permission,
            NEW.into(),
            choices("No", "2"),
            redraw_at,
        )
        .unwrap();
        assert_eq!(q.items()[0].id == first, kept, "redraw at {redraw_at}");
        fs::remove_dir_all(home).unwrap();
    }
}

#[test]
fn a_new_prompt_after_a_used_grace_gets_a_grace() {
    let (home, mut q) = queue("newprompt");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    q.resized("s", 1000);
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "2"), 1100)
        .unwrap();
    let first = q.items()[0].id.clone();
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "3"), 1500)
        .unwrap();
    let second = q.items()[0].id.clone();
    assert_ne!(first, second);
    q.resized("s", 2000);
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "3"), 2100)
        .unwrap();
    assert_eq!(q.items()[0].id, second, "the new prompt got no grace");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_grace_that_ended_unused_is_spent() {
    let (home, mut q) = queue("unused");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let t0 = now_ms();
    q.resized("s", t0);
    tick_at(&mut q, t0 + RESIZE_GRACE_MS + 1);
    assert_eq!(q.items().len(), 1, "the prompt is still there");
    q.resized("s", now_ms());
    q.clear_screen("s").unwrap();
    assert!(q.items().is_empty(), "a spent grace was re-armed");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn graced_ids_are_pruned() {
    let (home, mut q) = queue("prune");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let first = q.items()[0].id.clone();
    q.resized("s", 1000);
    q.screen("s", Kind::Permission, NEW.into(), choices("No", "2"), 1100)
        .unwrap();
    assert_eq!(q.graced, BTreeSet::from([first]));
    q.clear_screen("s").unwrap();
    assert!(q.items().is_empty());
    assert!(q.graced.is_empty(), "{:?}", q.graced);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_dropped_mark_spends_its_items() {
    let (home, mut q) = queue("dropped");
    q.screen("s", Kind::Permission, OLD.into(), choices("No", "2"), 900)
        .unwrap();
    let first = q.items()[0].id.clone();
    q.resized("s", 1000);
    // The first frame after the resize comes after the grace and is the very same frame: the item keeps its id
    // through the usual rules and the mark is dropped without a match.
    q.screen(
        "s",
        Kind::Permission,
        OLD.into(),
        choices("No", "2"),
        1001 + RESIZE_GRACE_MS,
    )
    .unwrap();
    assert_eq!(q.items()[0].id, first);
    q.resized("s", now_ms());
    q.clear_screen("s").unwrap();
    assert!(
        q.items().iter().all(|i| i.id != first),
        "a later Resize armed a grace for a prompt whose mark was dropped"
    );
    fs::remove_dir_all(home).unwrap();
}

/// BUG-DF-3: when parallel `PermissionRequest --hold` hooks arrive for the same session/scope, replacing the
/// pending item's `hook_event_id` must immediately end the displaced hook's hold so it neither blocks the agent
/// for `HOLD_MS` nor leaks slots against `HOLDS = 8`. Likewise, clearing/removing a held item (e.g. PostToolUse
/// or Stop) must release its hold.
#[test]
fn replaced_or_cleared_permission_hook_ends_its_hold_and_frees_holds_cap() {
    let (home, mut q) = queue("df3-parallel-hold");
    q.connect(1_000);
    // Simulate 10 parallel PermissionRequest --hold arrivals (> HOLDS = 8) on the same session.
    for n in 0..10u64 {
        let ev = format!("ev-{n}");
        let ask = serde_json::json!({
            "tool_name": "Bash",
            "tool_use_id": ev,
            "tool_input": {"command": format!("echo {n}")},
            "nunchiro_event_id": ev,
            "nunchiro_hold": true,
        });
        let now = 1_000 + n * 10;
        q.connect(now);
        q.observe("s", "PermissionRequest", &ask, "hook", now)
            .unwrap();
        assert!(q.begin_hook(&ev, now), "begin_hook failed at {n}");
        assert!(
            q.hold_hook(&ev, now),
            "hold_hook should succeed at {n} because displaced holds were released"
        );
        if n > 0 {
            let prev = format!("ev-{}", n - 1);
            assert!(
                !q.hook_waits(&prev, now),
                "displaced hook {prev} must stop waiting as soon as {ev} replaces its card"
            );
            assert!(
                !q.long_held(&prev),
                "displaced hook {prev} must be removed from long holds"
            );
        }
    }
    // The newest hook is still held until cleared by PostToolUse/Stop.
    assert!(q.hook_waits("ev-9", 1_100));
    let done = serde_json::json!({"tool_name": "Bash", "tool_use_id": "ev-9"});
    q.observe("s", "PostToolUse", &done, "hook", 1_110).unwrap();
    assert!(
        !q.hook_waits("ev-9", 1_110),
        "PostToolUse clearing the card must release its hold"
    );
    assert!(!q.long_held("ev-9"));
    fs::remove_dir_all(home).unwrap();
}

/// DF-04: closing a session must clear `hook_event_id` on its items so `end_orphaned_hooks` immediately releases
/// any held permission hook and frees its slot against `HOLDS = 8`.
#[test]
fn closing_session_ends_held_permission_hook_and_frees_holds_cap() {
    let (home, mut q) = queue("df04-close-hold");
    for n in 0..8u64 {
        let session = format!("s-{n}");
        let ev = format!("ev-close-{n}");
        let ask = serde_json::json!({
            "tool_name": "Bash",
            "tool_use_id": ev,
            "tool_input": {"command": format!("echo {n}")},
            "nunchiro_event_id": ev,
            "nunchiro_hold": true,
        });
        let now = 1_000 + n * 10;
        q.register(&session, AgentKind::Claude, now).unwrap();
        q.connect(now);
        q.observe(&session, "PermissionRequest", &ask, "hook", now)
            .unwrap();
        assert!(q.begin_hook(&ev, now), "begin_hook failed at {n}");
        assert!(q.hold_hook(&ev, now), "hold_hook failed at {n}");
        assert!(q.hook_waits(&ev, now));
        assert!(q.long_held(&ev));

        q.close(&session, false).unwrap();
        assert!(
            !q.hook_waits(&ev, now),
            "closing session {session} must stop waiting on held hook {ev}"
        );
        assert!(
            !q.long_held(&ev),
            "closing session {session} must remove {ev} from long holds"
        );
    }

    // A 9th live session must still be able to acquire a long hold (HOLDS = 8 slots were freed).
    let now = 1_100;
    let ev9 = "ev-close-8";
    let ask9 = serde_json::json!({
        "tool_name": "Bash",
        "tool_use_id": ev9,
        "tool_input": {"command": "echo 8"},
        "nunchiro_event_id": ev9,
        "nunchiro_hold": true,
    });
    q.register("s-8", AgentKind::Claude, now).unwrap();
    q.connect(now);
    q.observe("s-8", "PermissionRequest", &ask9, "hook", now)
        .unwrap();
    assert!(q.begin_hook(ev9, now));
    assert!(
        q.hold_hook(ev9, now),
        "9th live session hold_hook must succeed after 8 closed sessions released their holds"
    );
    fs::remove_dir_all(home).unwrap();
}
/// An expired-hook permission card: no live hook hold and no screen proof means only the terminal can answer it, so the
/// snapshot copy says `terminal_only` and the window offers no dead Allow. A held hook, a screen-proved prompt and an
/// ACP request each still answer from the card.
#[test]
fn annotate_terminal_only_when_no_hook_hold_and_no_screen() {
    let (home, mut q) = queue("terminal-only");
    let now = now_ms();
    let ask = serde_json::json!({"tool_name": "Bash", "tool_use_id": "tu-t", "tool_input": {"command": "ls"}, "nunchiro_event_id": "ev-t"});
    q.observe("s", "PermissionRequest", &ask, "hook", now)
        .unwrap();
    q.connect(now);
    assert!(q.begin_hook("ev-t", now));
    assert!(q.hold_hook("ev-t", now));
    let hooked = |q: &Queue| {
        q.items()
            .into_iter()
            .find(|i| i.hook_event_id.as_deref() == Some("ev-t"))
            .unwrap()
    };
    let mut item = hooked(&q);
    q.annotate(&mut item, &home, false, None);
    assert!(!item.terminal_only, "a held hook answers the card");
    q.end_hook("ev-t");
    let mut item = hooked(&q);
    assert!(item.screen_text.is_none());
    q.annotate(&mut item, &home, false, None);
    assert!(
        item.terminal_only,
        "no hook and no screen proof: terminal only"
    );
    let wire = serde_json::to_value(&item).unwrap();
    assert_eq!(wire["terminal_only"], true);
    // An item still waiting on reconciliation, or one no answer may reach, is not "answer in the terminal": the answer
    // path refuses it for another reason, and the card shows its own state.
    for (actionable, reconciled) in [(false, false), (true, true)] {
        let mut item = hooked(&q);
        item.actionable = actionable;
        item.reconciled = reconciled;
        q.annotate(&mut item, &home, false, None);
        assert!(
            !item.terminal_only,
            "actionable {actionable}, reconciled {reconciled}: not terminal only"
        );
    }

    q.register("c", AgentKind::Codex, 1).unwrap();
    let text = "  Would you like to run the following command?\n\n  $ ls -la\n\n\u{203a} 1. Yes, proceed (y)\n  2. No, and tell Codex what to do differently (esc)\n".to_string();
    q.screen("c", Kind::Permission, text, choices("No", "2"), 10)
        .unwrap();
    let mut item = q.items().into_iter().find(|i| i.session_id == "c").unwrap();
    q.annotate(&mut item, &home, false, None);
    assert!(
        !item.terminal_only,
        "a screen-proved prompt answers the card"
    );
    assert!(
        serde_json::to_value(&item)
            .unwrap()
            .get("terminal_only")
            .is_none(),
        "false is left out of the wire"
    );

    q.register("a", AgentKind::Acp, 1).unwrap();
    q.acp_ask_with("a", Kind::Permission, "ls".into(), (None, None))
        .unwrap();
    let mut item = q.items().into_iter().find(|i| i.session_id == "a").unwrap();
    q.annotate(&mut item, &home, false, None);
    assert!(!item.terminal_only, "an ACP request is answered over ACP");
    fs::remove_dir_all(home).unwrap();
}
