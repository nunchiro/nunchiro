use super::*;

/// Ticket 1192: Claude's Edit diff of a test fixture that holds a start question's whole screen is no dialog, with
/// the working footer and input box below it or with the diff's last row at the bottom; the live question still is.
#[test]
fn t1190_no_yes_choice_with_the_cursor_already_on_yes() {
    let live = " Accessing workspace:\r\n\r\n /tmp/p\r\n\r\n Quick safety check: Is this a project you created or one you trust?\r\n\r\n   No, exit\r\n \u{276f} Yes, I trust this folder\r\n\r\n Enter to confirm \u{b7} Esc to cancel\r\n";
    let mut s = Screen::new(120, 40);
    s.feed(live.as_bytes());
    let d = s.detect(AgentKind::Claude).expect("a dialog");
    assert_eq!(d.kind, Kind::Dialog);
    assert!(
        d.choices.is_empty(),
        "a Yes the core would refuse on every click"
    );
}

/// Ticket 1192 (below).
#[test]
fn t1192_a_start_question_inside_a_diff_is_no_dialog() {
    let diff = " \u{23fa} Update(crates/x/tests.rs)\n  \u{23bf}  Updated crates/x/tests.rs with 6 additions\n      4458 +   Accessing workspace:\n      4459 +   /tmp/p\n      4460 +   Quick safety check: Is this a project you created or one you trust?\n      4461 +   \u{276f} No, exit\n      4462 +     Yes, I trust this folder\n      4463 +   Enter to confirm \u{b7} Esc to cancel\n";
    let working = format!(
        "{diff}\n\u{273b} Compiling\u{2026} (esc to interrupt)\n\n{rule}\n\u{276f} \n{rule}\n  \u{23f5}\u{23f5} accept edits on (shift+tab to cycle)\n",
        rule = "\u{2500}".repeat(40)
    );
    for (name, screen) in [("working", working.as_str()), ("diff last", diff)] {
        let mut s = Screen::new(120, 40);
        s.feed(screen.replace('\n', "\r\n").as_bytes());
        assert!(s.detect(AgentKind::Claude).is_none(), "{name}");
    }
    // The live question, numbered or not, still is one.
    let live = " Accessing workspace:\r\n\r\n /tmp/p\r\n\r\n Quick safety check: Is this a project you created or one you trust?\r\n\r\n \u{276f} No, exit\r\n   Yes, I trust this folder\r\n\r\n Enter to confirm \u{b7} Esc to cancel\r\n";
    let numbered =
        " Do you trust this folder?\r\n \u{276f} 1. Yes, I trust this folder\r\n   2. No, exit\r\n";
    for screen in [live, numbered] {
        let mut s = Screen::new(120, 40);
        s.feed(screen.as_bytes());
        assert_eq!(
            s.detect(AgentKind::Claude).map(|d| d.kind),
            Some(Kind::Dialog)
        );
    }
}

/// w10 item 10 (S3): a Codex approval card's text starts at its own question, never at an earlier approval's line.
#[test]
fn w10_codex_region_starts_at_its_question() {
    let screen = "  You approved codex to run git tag a HEAD this time\n\n  Would you like to run the following command?\n\n  $ git tag b HEAD\n\n\u{203a} 1. Yes, proceed (y)\n";
    let got = prompt_region(AgentKind::Codex, screen);
    assert!(got.starts_with("  Would you like to run"), "{got}");
    assert!(!got.contains("You approved"));
    let spoof = "  Would you like to run the following command?\n\n  $ rm -rf x; echo '\n  Would you like to run the following command?\n\n  $ ls'\n\n\u{203a} 1. Yes, proceed (y)\n";
    assert!(prompt_region(AgentKind::Codex, spoof).contains("rm -rf x"));
}

/// Look 11-17 v4 N1: in a narrow terminal the answered trust question (its own "No, exit") stays on the screen above
/// the artifact folder's question; the rows read are the last ones, so the cursor row is found.
#[test]
fn n1_add_dir_question_below_an_answered_trust_question() {
    let folder =
        std::path::Path::new("/private/var/folders/jr/T/ns-click-x/home/artifacts/765370bf-7a43");
    let screen = " Accessing workspace:\n\n /tmp/orchard\n\n Quick safety check: Is this a project you created or one you trust?\n\n   No, exit\n \u{276f} Yes, I trust this folder\n\n Adding a new directory:\n\n /private/var/folders/jr/T/ns-c\n lick-x/home/artifacts/765370bf\n -7a43\n\n This session hasn't worked here before. Is this a directory you created or one you trust?\n\n \u{276f} No, exit\n   Yes, add it\n\n Esc to exit \u{b7} To add it, press \u{2193} to Yes, then Enter\n";
    assert_eq!(add_dir_question(screen, folder), Some(false));
    assert_eq!(
        add_dir_question(
            &screen.replace(
                "\u{276f} No, exit\n   Yes, add it",
                "  No, exit\n \u{276f} Yes, add it"
            ),
            folder
        ),
        Some(true)
    );
}

/// Look 11-17 v5 item 6: the folder's path cut at any column (40, 60, 80; inside a word, as "ns-c" / "lick-…"),
/// by Claude's own wrap (each row indented) or by the terminal's (rows from column 0), is read whole.
#[test]
fn v5_6_a_wrapped_folder_path_is_read_whole() {
    let artifacts = "/private/var/folders/jr/yqyyd28j0z94g1w76lmd37hh0000gn/T/ns-click-p5pjqw61/home/artifacts/7d9f088a-1b2c-4d5e-8f90-123456789abc";
    let home =
        "/private/var/folders/jr/yqyyd28j0z94g1w76lmd37hh0000gn/T/ns-click-p5pjqw61/home/team/home";
    for cols in [40usize, 60, 80] {
        let rows = |path: &str| {
            let chars: Vec<char> = path.chars().collect();
            chars
                .chunks(cols - 2)
                .map(|c| format!(" {}\r\n", c.iter().collect::<String>()))
                .collect::<String>()
        };
        let add = format!(
            " Adding a new directory:\r\n\r\n{}\r\n This session hasn't worked here before. Is this a directory you created or one you trust?\r\n\r\n \u{276f} No, exit\r\n   Yes, add it\r\n\r\n Enter to confirm \u{b7} Esc to cancel\r\n",
            rows(artifacts)
        );
        let trust = format!(
            " Accessing workspace:\r\n\r\n{}\r\n Quick safety check: Is this a project you created or one you trust?\r\n\r\n \u{276f} No, exit\r\n   Yes, I trust this folder\r\n\r\n Enter to confirm \u{b7} Esc to cancel\r\n",
            rows(home)
        );
        // Claude's own wrap, then the terminal's: the whole path printed on one row at `cols` columns.
        let terminal = format!(
            " Adding a new directory:\r\n\r\n {artifacts}\r\n\r\n This session hasn't worked here before. Is this a directory you created or one you trust?\r\n\r\n \u{276f} No, exit\r\n   Yes, add it\r\n"
        );
        for (bytes, folder, add_dir) in [
            (add, artifacts, true),
            (trust, home, false),
            (terminal, artifacts, true),
        ] {
            let mut screen = Screen::new(cols, 40);
            screen.feed(bytes.as_bytes());
            let text = screen.text();
            let folder = std::path::Path::new(folder);
            let got = if add_dir {
                add_dir_question(&text, folder)
            } else {
                trust_question(&text, folder)
            };
            assert_eq!(got, Some(false), "{cols} columns:\n{text}");
        }
    }
}

/// Look 11-17 C7: Claude 2.1.326's folder-trust question, as its screen draws it; another folder is not read.
#[test]
fn c7_trust_question_names_the_folder_and_the_cursor_row() {
    let folder = std::path::Path::new("/Users/me/.nunchiro/team/home");
    let ask = |no: &str, yes: &str| {
        format!(
            " Accessing workspace:\n\n /Users/me/.nunchiro/team/home\n\n Quick safety check: Is this a project you created or one you trust?\n\n Security guide\n\n {no}No, exit\n {yes}Yes, I trust this folder\n\n Enter to confirm \u{b7} Esc to cancel\n"
        )
    };
    assert_eq!(trust_question(&ask("\u{276f} ", "  "), folder), Some(false));
    assert_eq!(trust_question(&ask("  ", "\u{276f} "), folder), Some(true));
    let other = std::path::Path::new("/Users/me/Projects/app");
    assert_eq!(trust_question(&ask("\u{276f} ", "  "), other), None);
    assert_eq!(
        add_dir_question(&ask("\u{276f} ", "  "), folder),
        None,
        "not the add-dir question"
    );
}

/// Look 11-17 N1: Claude 2.1.326's question dialog has a second rule above "4. Chat about this"; the item's text is
/// the whole dialog from its heading, with the question and every option, not the tail below that rule.
#[test]
fn n1_question_region_starts_at_its_heading() {
    let rule = "\u{2500}".repeat(40);
    let screen = format!(
        "\u{276f} ask me\n{rule}\n \u{2610} Colour\n\nWhich colour should go in a comment?\n\n\u{276f} 1. red\n  2. blue\n  3. Type something.\n{rule}\n  4. Chat about this\n\nEnter to select \u{b7} \u{2191}/\u{2193} to navigate \u{b7} Esc to cancel\n"
    );
    let got = prompt_region(AgentKind::Claude, &screen);
    assert!(got.starts_with(&rule), "{got}");
    assert!(
        got.contains("Which colour should go in a comment?"),
        "{got}"
    );
    assert!(got.contains("4. Chat about this"), "{got}");
    // One rule above the options, as before: from that rule.
    let one = format!(
        "output\n{rule}\n Bash command\n Do you want to proceed?\n\u{276f} 1. Yes\n  2. No\n"
    );
    assert_eq!(prompt_region(AgentKind::Claude, &one), &one[7..]);
}

/// Claude 2.1.326's question about an `--add-dir` folder, as its screen draws it (the path wrapped at 64 columns).
#[test]
fn add_dir_question_names_the_folder_and_the_cursor_row() {
    let folder = std::path::Path::new(
        "/private/var/folders/jr/T/ns-click-x/home/artifacts/be76ce43-0d25-4934-8def-30c5d8ed7558",
    );
    let ask = |cursor_on_yes: bool| {
        let (no, yes) = if cursor_on_yes {
            ("  ", "\u{276f} ")
        } else {
            ("\u{276f} ", "  ")
        };
        format!(
            " Adding a new directory:\n /private/var/folders/jr/T/ns-c\n lick-x/home/artifacts/be76ce43-0d25-4934-8def-30c5d8ed\n 7558\n\n This session hasn't worked here before. Is this a directory you created or one you trust?\n\n Security guide\n\n {no}No, exit\n {yes}Yes, add it\n\n Enter to confirm · Esc to cancel\n"
        )
    };
    assert_eq!(add_dir_question(&ask(false), folder), Some(false));
    assert_eq!(add_dir_question(&ask(true), folder), Some(true));
    // Another folder, a folder below it, and the plain folder-trust question are not it.
    assert_eq!(
        add_dir_question(
            &ask(false),
            std::path::Path::new("/private/var/folders/jr/T/ns-click-x/home/artifacts/be76ce43")
        ),
        None
    );
    assert_eq!(add_dir_question(&ask(false), &folder.join("sub")), None);
    // The question's first rows alone name no folder yet; the whole question names it with the wrap joined.
    assert_eq!(
        add_dir_folder(" Adding a new directory:\n /private/var/folders/jr/T/ns-c\n"),
        None
    );
    assert_eq!(add_dir_folder(&ask(false)).as_deref(), folder.to_str());
    // A path that differs only by a space is another folder (Codex look).
    let spaced = ask(false).replace("30c5d8ed\n 7558", "30c5d8ed\n 75 58");
    assert_eq!(add_dir_question(&spaced, folder), None);
    assert_eq!(
        add_dir_question(
            " Accessing workspace:\n /tmp/p\n \u{276f} No, exit\n   Yes, I trust this folder\n",
            std::path::Path::new("/tmp/p")
        ),
        None
    );
    // As Claude draws it: the options with no mark, a keyboard query (`CSI ? u`), then the mark by rows counted
    // up from where the drawing ended. The query moves no cursor, so the mark lands on its option.
    let mut live = Screen::new(160, 50);
    live.feed(
        format!(
            "\x1b7\x1b[r\x1b8\r\r\n────\r\r\n\x1b[2GAdding a new directory:\r\r\n\r\r\n\x1b[2G{}\r\r\n\r\r\n\x1b[2GThis session hasn't worked here before.\r\r\n\r\r\n\x1b[4GNo, exit\r\r\n\x1b[4GYes, add it\r\r\n\r\r\n\x1b[2GEnter to confirm · Esc to cancel\r\r\n\x1b[>0q\x1b[?u\x1b[c\r\x1b[1C\x1b[4A\u{276f}\x1b[4GNo, exit\r\x1b[3C\x1b[1BYes, add it\r\r\n\r\n\r\n",
            folder.display()
        )
        .as_bytes(),
    );
    assert_eq!(
        add_dir_question(&live.text(), folder),
        Some(false),
        "{}",
        live.text()
    );
    live.feed("\x1b[1C\x1b[4A\x1b[1D\x1b[4B\r\x1b[1C\x1b[4A \x1b[4GNo, exit\r\x1b[1C\x1b[1B\u{276f}\x1b[4GYes, add it\r\r\n\r\n\r\n".as_bytes());
    assert_eq!(
        add_dir_question(&live.text(), folder),
        Some(true),
        "{}",
        live.text()
    );
    // The question is a dialog card when the core does not answer it.
    let mut s = Screen::new(120, 20);
    s.feed(ask(false).replace('\n', "\r\n").as_bytes());
    assert_eq!(
        s.detect(AgentKind::Claude).map(|d| d.kind),
        Some(Kind::Dialog)
    );
}

#[test]
fn has_non_bg_dialog_matches_detect_across_mutations() {
    let start_dialog = CLAUDE_NOTES.replace('\n', "\r\n");
    let perm = " \u{2500}\u{2500}\u{2500}\u{2500}\r\n Bash command\r\n   ls\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n";
    let expect_eq = |s: &Screen, label: &str| {
        let want = s
            .detect(AgentKind::Claude)
            .is_some_and(|d| d.kind != Kind::Background);
        assert_eq!(s.has_non_bg_dialog(AgentKind::Claude), want, "{label}");
        // Second read exercises the cached hit path.
        assert_eq!(
            s.has_non_bg_dialog(AgentKind::Claude),
            want,
            "{label} (cached)"
        );
    };
    let mut s = Screen::new(120, 30);
    expect_eq(&s, "empty");
    assert!(!s.has_non_bg_dialog(AgentKind::Shell));

    // feed: start dialog is detected before mark_started().
    s.feed(start_dialog.as_bytes());
    assert!(s.has_non_bg_dialog(AgentKind::Claude));
    expect_eq(&s, "after feed start dialog");

    // mark_started: start dialog is no longer a non-bg dialog.
    s.mark_started();
    assert!(!s.has_non_bg_dialog(AgentKind::Claude));
    expect_eq(&s, "after mark_started");

    // direct write to started (simulating future callers) must also never serve stale cache.
    s.started.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(s.has_non_bg_dialog(AgentKind::Claude));
    expect_eq(&s, "after direct started=false");

    // feed a permission dialog while started=true, then fit to a narrower size, then reset.
    s.mark_started();
    s.feed(b"\x1b[2J\x1b[H");
    s.feed(perm.as_bytes());
    assert!(s.has_non_bg_dialog(AgentKind::Claude));
    expect_eq(&s, "after feed permission");

    let mut s = s.fit(80, 24);
    expect_eq(&s, "after fit");

    s.reset();
    assert!(!s.has_non_bg_dialog(AgentKind::Claude));
    expect_eq(&s, "after reset");
}

/// w25-m: below 30 rows Claude 2.1.328 cuts its start questions off, draws no Yes row and takes only "No"; its hint
/// says to make the window taller. That screen is a dialog card (no choices), and never one the core answers.
#[test]
fn w25m_cut_off_start_question_is_a_card() {
    let folder = std::path::Path::new("/tmp/orchard");
    let add = " Adding a new directory:\n /tmp/orchard\n \u{2193} No, exit\n Esc to exit \u{b7} To add it, first make the window taller\n";
    let trust = " Accessing workspace:\n   \u{2193} No, exit\n\n \u{26a0} To trust this folder, first make the\n window taller \u{b7} Esc to cancel\n";
    for text in [add, trust] {
        assert!(cut_off(text), "{text}");
        let mut s = Screen::new(63, 4);
        s.feed(text.replace('\n', "\r\n").as_bytes());
        let d = s.detect(AgentKind::Claude).expect(text);
        assert_eq!(d.kind, Kind::Dialog);
        assert!(d.choices.is_empty());
        assert_eq!(add_dir_question(text, folder), None);
        assert_eq!(trust_question(text, folder), None);
    }
    assert!(!cut_off(" \u{276f} No, exit\n   Yes, add it\n"));
}

/// Look 1117 v17 B (w25-s): a narrow side pane wraps the trust question onto more rows than the terminal has, and
/// its heading ("Accessing workspace", "Is this a project ... you trust?") scrolls off the top. Its own option rows
/// are still on the screen: still a dialog card, never one the core answers (no folder to check).
#[test]
fn w25s_start_question_with_its_heading_scrolled_off_is_a_card() {
    let folder = std::path::Path::new("/tmp/harbor");
    let trust = " trust? (Like your own code, a\n well-known open source project,\n or work from your team). If\n not, take a moment to review\n what's in this folder first.\n\n Claude Code'll be able to read,\n edit, and execute files here.\n\n Security guide\n\n \u{276f} No, exit\n   Yes, I trust this folder\n\n Enter to confirm \u{b7}\n Esc to cancel\n";
    let add = " here before.\n\n \u{276f} No, exit\n   Yes, add it\n\n Enter to confirm \u{b7}\n Esc to cancel\n";
    for text in [trust, add] {
        let mut s = Screen::new(32, 16);
        s.feed(text.replace('\n', "\r\n").as_bytes());
        let d = s.detect(AgentKind::Claude).expect(text);
        assert_eq!(d.kind, Kind::Dialog);
        assert_eq!(trust_question(&s.text(), folder), None);
        assert_eq!(add_dir_question(&s.text(), folder), None);
    }
    // Prose or code that only names the rows is no question.
    let mut s = Screen::new(80, 10);
    s.feed(b"  let rows = [\"No, exit\", \"Yes, add it\"];\r\n");
    assert!(s.detect(AgentKind::Claude).is_none());
}

#[test]
fn past_start_is_claudes_input_box_and_no_start_question() {
    assert!(past_start(
        " Claude Code v2.1.326\n\n────\n\u{276f} \n────\n"
    ));
    assert!(!past_start(
        " Security guide\n\n \u{276f} No, exit\n   Yes, add it\n"
    ));
    assert!(!past_start(
        " Do you trust this folder?\n \u{276f} 1. Yes, I trust this folder\n   2. No, exit\n"
    ));
    assert!(!past_start("────\n Adding a new directory:\n"));
    // w10 item 3: another start dialog's numbered cursor row, or an indented one, is no input box.
    assert!(!past_start(
        "Choose the text style\n\u{276f} 1. Dark mode\n  2. Light mode\n"
    ));
    assert!(!past_start(
        "Select login method:\n \u{276f} 1. Claude account\n   2. Console account\n"
    ));
    assert!(past_start(
        "\u{2500}\u{2500}\n\u{276f} Try \"fix lint errors\"\n\u{2500}\u{2500}\n"
    ));
}

/// Ticket 991 (B2): Claude 2.1.325 draws the placeholder and its suggested next prompt faint (`ESC[2m`).
#[test]
fn faint_input_row_is_a_suggestion_not_a_draft() {
    let mut screen = Screen::new(60, 6);
    screen.feed("────\r\n\u{276f}\u{a0}\x1b[2mcommit this\x1b[22m\r\n────\r\n".as_bytes());
    assert!(screen.composer_faint());
    assert_eq!(
        screen.text().lines().nth(1),
        Some("\u{276f}\u{a0}commit this"),
        "the text reads as before"
    );
    // Typed text is drawn plain; a colour's parameters are not the faint switch.
    let mut typed = Screen::new(60, 6);
    typed.feed(
        "────\r\n\u{276f}\u{a0}\x1b[38;2;200;200;200mfix the bug\x1b[39m\r\n────\r\n".as_bytes(),
    );
    assert!(!typed.composer_faint());
    // An empty box is no suggestion, and an erase leaves no faint cell behind.
    screen.feed(b"\x1b[2;1H\x1b[2K\xe2\x9d\xaf ");
    assert!(!screen.composer_faint());
}

/// Ticket 1010: Claude's ↯ under its box: in colour while fast mode is on, faint in a cooldown (2.1.330 `Lqe`:
/// `dim(promptBorder(↯))`); one typed into the box, or in the chat above, is not the sign.
#[test]
fn fast_mark_is_claudes_own_under_its_box() {
    let draw = |below: &str| {
        let mut s = Screen::new(60, 12);
        s.feed(format!("\u{23fa} about \u{21af}\r\n────\r\n\u{276f} typed \u{21af}\r\n  more \u{21af}\r\n────\r\n{below}").as_bytes());
        s
    };
    assert_eq!(draw("  \u{23f8} plan mode on\r\n").fast_mark(), None);
    assert_eq!(
        draw("  Opus 5.5 \x1b[38;2;255;120;20m\u{21af}\x1b[39m\r\n").fast_mark(),
        Some(false)
    );
    assert_eq!(
        draw("  Opus 5.5 \x1b[2m\x1b[38;2;136;136;136m\u{21af}\x1b[39m\x1b[22m\r\n").fast_mark(),
        Some(true)
    );
    // No box on the screen: nothing to read from.
    let mut bare = Screen::new(60, 4);
    bare.feed("  Opus 5.5 \u{21af}\r\n".as_bytes());
    assert_eq!(bare.fast_mark(), None);
}

/// Ticket 991 B4: a wrapped code row above the prompt (`0..100` read as option "0") and prose numbered above it are
/// not the prompt's options; the last run counted from 1 is.
#[test]
fn b4_only_the_prompts_own_numbered_run_is_choices() {
    let mut s = Screen::new(80, 20);
    s.feed(
        " Steps:\r\n 1. read\r\n 2. write\r\n  7    raise ValueError(f'percent must be\r\n     0..100, got {percent}')\r\n Do you want to make this edit to app.py?\r\n \u{276f} 1. Yes\r\n   2. No\r\n Esc to cancel\r\n"
            .as_bytes(),
    );
    let d = s.detect(AgentKind::Claude).unwrap();
    let labels: Vec<_> = d.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Yes", "No"]);
}

/// Ticket 991 B3/B4: the blinking tool row above Claude's prompt is not part of the decision's text.
#[test]
fn b3_a_claude_prompts_text_is_the_region_below_its_rule() {
    let rule = "\u{2500}".repeat(40);
    let frame = |bullet: &str| {
        let mut s = Screen::new(80, 20);
        s.feed(
            format!(" Claude Code v2.1.325\r\n{bullet} Running pytest\r\n{rule}\r\n Bash command\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n Esc to cancel\r\n")
                .as_bytes(),
        );
        s.detect(AgentKind::Claude).unwrap().text
    };
    let on = frame("\u{23fa}");
    assert_eq!(on, frame(" "), "a blink changes nothing");
    assert!(on.starts_with(&rule) && !on.contains("Claude Code"));
    // A rule inside the request (indented, as Claude draws a command) is no boundary: the command above it stays.
    let mut s = Screen::new(80, 20);
    s.feed(
        format!("{rule}\r\n Bash command\r\n   rm -rf /work/data\r\n   {rule}\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n")
            .as_bytes(),
    );
    assert!(
        s.detect(AgentKind::Claude)
            .unwrap()
            .text
            .contains("rm -rf /work/data")
    );
    // Without a rule above the options the whole screen stays.
    let mut s = Screen::new(80, 10);
    s.feed(" Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n".as_bytes());
    assert!(
        s.detect(AgentKind::Claude)
            .unwrap()
            .text
            .contains("Do you want to proceed?")
    );
}

#[test]
fn idle_tick_skips_unchanged_screen() {
    let mut s = Screen::new(80, 10);
    s.feed(b"hello\r\n");
    TEXT_CALLS.with(|c| c.set(0));
    let first = s.text();
    assert_eq!(s.text(), first);
    assert_eq!(TEXT_CALLS.with(|c| c.get()), 1, "unchanged screen rebuilt");
    s.feed(b"more");
    assert!(s.text().contains("more"));
    assert_eq!(
        TEXT_CALLS.with(|c| c.get()),
        2,
        "changed screen not rebuilt"
    );
}
#[test]
fn alternate_screen_is_followed() {
    let mut s = Screen::new(80, 10);
    s.feed(b"\x1b[?1049h\x1b[H~");
    assert!(s.alt);
    s.feed(b"\x1b[?25h");
    assert!(s.alt, "another mode is no exit");
    s.feed(b"\x1b[?1049l$ ");
    assert!(!s.alt);
}
#[test]
fn read_once_until_the_screen_changes() {
    let mut s = Screen::new(80, 10);
    s.feed(b"mode a");
    let reads = std::cell::Cell::new(0);
    let read = |t: &str| {
        reads.set(reads.get() + 1);
        Some(t.trim().to_string())
    };
    assert_eq!(s.read_once(read).as_deref(), Some("mode a"));
    assert_eq!(s.read_once(read).as_deref(), Some("mode a"));
    assert_eq!(reads.get(), 1, "unchanged screen read again");
    s.feed(b"\rmode b");
    assert_eq!(s.read_once(read).as_deref(), Some("mode b"));
    assert_eq!(reads.get(), 2);
}

/// Look 1117 v12 N12-S2-2: Codex's rate-limit dialog (numbered options under its question, one `›` cursor, its
/// "enter select · esc back" footer) is a card; Codex's plain numbered output is none.
#[test]
fn n12_codex_rate_limit_dialog_is_a_card() {
    let dialog = "\u{2500} Worked for 7s \u{2022} 5:02 AM\r\n\r\n  Approaching rate limits\r\n  Switch to gpt-6-luna for lower credit usage?\r\n\r\n\u{203a} 1. Switch to gpt-6-luna\r\n  2. Keep current model\r\n  3. Keep current model (never show again)\r\n\r\n  enter select \u{b7} esc back\r\n\r\n  \u{26a0} weekly 10% left\r\n\r\n\u{203a} Ask Codex to do anything\r\n\r\n  GPT-6-Luna medium \u{b7} /tmp/x\r\n  ? for shortcuts\r\n";
    let plain = "\u{2022} Steps:\r\n  1. Run ls\r\n  2. Read the output\r\n\r\n\u{203a} Ask Codex to do anything\r\n\r\n  ? for shortcuts\r\n";
    let mut s = Screen::new(120, 30);
    s.feed(dialog.as_bytes());
    let d = s.detect(AgentKind::Codex).expect("a card");
    // v13 N13-S3-4: a question card whose first two options the window sends, as the digit alone.
    assert_eq!(d.kind, Kind::Question);
    let got: Vec<_> = d
        .choices
        .iter()
        .map(|c| (c.label.as_str(), c.changes_settings, c.keys.join(" ")))
        .collect();
    assert_eq!(
        got,
        [
            ("Switch to gpt-6-luna", false, "1".into()),
            ("Keep current model", false, "2".into()),
            ("Keep current model (never show again)", true, "3".into())
        ]
    );
    s.reset();
    s.feed(plain.as_bytes());
    assert!(s.detect(AgentKind::Codex).is_none());
}

#[test]
fn detect_in_matches_detect() {
    let mut s = Screen::new(120, 20);
    for (screen, kind) in [
        (
            " Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n",
            AgentKind::Claude,
        ),
        (
            " Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n",
            AgentKind::Shell,
        ),
        ("just prose\r\n", AgentKind::Codex),
    ] {
        s.reset();
        s.feed(screen.as_bytes());
        let a = s
            .detect_in(kind, &s.text())
            .map(|d| (d.kind, d.text, d.choices.len()));
        let b = s.detect(kind).map(|d| (d.kind, d.text, d.choices.len()));
        assert_eq!(a, b);
        assert_eq!(
            a.is_none(),
            kind == AgentKind::Shell || screen == "just prose\r\n"
        );
    }
}

#[test]
fn detect_in_does_not_copy_text() {
    // Source check, not an allocation counter: `detect_in` must not copy the borrowed text up front.
    let src = include_str!("../screen.rs");
    let start = src.find("pub fn detect_in").unwrap();
    let body = &src[start..];
    let body = &body[..body[1..].find("fn choices").unwrap()];
    for copy in [
        "text.to_string()",
        "text.to_owned()",
        "text.clone()",
        "String::from(text)",
    ] {
        assert!(!body.contains(copy), "detect_in copies text: {copy}");
    }
    let mut s = Screen::new(120, 20);
    for screen in [
        " Do you trust this folder?\r\n \u{276f} 1. Yes, I trust this folder\r\n   2. No, exit\r\n",
        " Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No\r\n",
        " Question 1/2\r\n \u{276f} 1. Red\r\n   2. Blue\r\n Enter to select\r\n",
        " 1 shell still running\r\n",
        " Pick one\r\n \u{276f} 1. A\r\n   2. B\r\n Enter to confirm\r\n",
        "just prose\r\n",
    ] {
        s.reset();
        s.feed(screen.as_bytes());
        let a = s
            .detect_in(AgentKind::Claude, &s.text())
            .map(|d| (d.kind, d.text, d.choices.len()));
        let b = s
            .detect(AgentKind::Claude)
            .map(|d| (d.kind, d.text, d.choices.len()));
        assert_eq!(a, b);
        assert_eq!(a.is_none(), screen == "just prose\r\n");
    }
}

fn fed(text: &str) -> Screen {
    let mut s = Screen::new(200, 60);
    s.feed(text.replace('\n', "\r\n").as_bytes());
    s
}

/// Start dialogs other than folder trust, as real agents drew them on a Mac with empty config folders (Claude
/// 2.1.332's theme picker and security notes, Codex 0.162.1's sign-in screen): each waits for the user before the
/// session starts, so each is a dialog card. Codex's own trust question was a card already and stays one.
#[test]
fn start_dialogs_of_real_agents_are_cards() {
    for (kind, text) in [
        (
            AgentKind::Claude,
            include_str!("../../../tests/fixtures/start-screens/claude-2.1.332-theme.txt"),
        ),
        (
            AgentKind::Claude,
            include_str!("../../../tests/fixtures/start-screens/claude-2.1.332-security-notes.txt"),
        ),
        (
            AgentKind::Codex,
            include_str!("../../../tests/fixtures/start-screens/codex-0.162.1-sign-in.txt"),
        ),
        (
            AgentKind::Codex,
            include_str!("../../../tests/fixtures/start-screens/codex-0.162.1-trust.txt"),
        ),
    ] {
        let d = fed(text)
            .detect(kind)
            .unwrap_or_else(|| panic!("no card for: {text}"));
        assert_eq!(d.kind, Kind::Dialog, "{text}");
    }
    // Claude's sign-in question, as Claude Code draws it with no account (not drawn on this Mac: Claude found its
    // sign-in with an empty config folder too).
    let login = " Claude Code can be used with your Claude subscription or billed based on API usage through your Console\n account.\n\n Select login method:\n\n \u{276f} 1. Claude account with subscription \u{b7} Pro, Max, Team, or Enterprise\n\n   2. Anthropic Console account \u{b7} API usage billing\n\n   3. 3rd-party platform \u{b7} Amazon Bedrock, Microsoft Foundry, or Vertex AI\n";
    let d = fed(login).detect(AgentKind::Claude).expect("login");
    assert_eq!((d.kind, d.choices.len()), (Kind::Dialog, 3));
    // Codex's update screen, which Nunchiro keeps off (sessions/spawn.rs): a card if it ever shows.
    let update = "\u{2728} Update available! 0.161.0 -> 0.170.0\n\n\u{203a} 1. Update now\n  2. Skip\n  3. Skip until next version\n\n  Press enter to continue\n";
    let d = fed(update).detect(AgentKind::Codex).expect("update");
    assert_eq!((d.kind, d.choices.len()), (Kind::Dialog, 3));
}

/// Codex animates its logo above the sign-in screen for about ten seconds: the card's text starts at its welcome
/// line, so each frame keeps the same card (a changed text would make a new card every frame).
#[test]
fn codex_sign_in_card_leaves_out_the_animated_logo() {
    let text = include_str!("../../../tests/fixtures/start-screens/codex-0.162.1-sign-in.txt");
    let logo = text
        .lines()
        .find(|l| l.contains('\u{28ff}'))
        .expect("logo row");
    let other = text.replace(logo, &logo.replace('\u{28ff}', "\u{2800}"));
    let a = fed(text).detect(AgentKind::Codex).expect("card");
    let b = fed(&other).detect(AgentKind::Codex).expect("card");
    assert_eq!(a.text, b.text);
    assert!(
        a.text.trim_start().starts_with("Welcome to Codex"),
        "{}",
        a.text
    );
}

/// The same words in an agent's own output, with its input box on the screen, are no card: a start dialog is drawn
/// before the box.
#[test]
fn start_dialog_words_in_normal_output_are_no_card() {
    let rule = "\u{2500}".repeat(40);
    for (kind, text) in [
        (AgentKind::Claude, format!("\u{23fa} The onboarding says \"Choose the text style that looks best with your terminal\", then Security notes: and Press Enter to continue.\n Select login method: is next.\n{rule}\n\u{276f} \n{rule}\n")),
        (AgentKind::Codex, "\u{2022} Codex printed: Welcome to Codex. Sign in with ChatGPT, Provide your own API key, Press enter to continue.\n\n\u{203a} Ask Codex to do anything\n".to_string()),
    ] {
        assert!(fed(&text).detect(kind).is_none(), "{text}");
    }
    // A permission prompt whose preview holds those words (an edit to the fixtures above) stays a permission.
    let create = " Create file\n claude-2.1.332-security-notes.txt\n\n Security notes:\n\n Press Enter to continue\n\n Do you want to create claude-2.1.332-security-notes.txt?\n \u{276f} 1. Yes\n   2. No\n\n Esc to cancel\n";
    let d = fed(create).detect(AgentKind::Claude).expect("permission");
    assert_eq!(d.kind, Kind::Permission);
    // Words inside a row (a diff, a line of code) are no start dialog.
    let diff = "  12 +        || has(&[\"security notes:\", \"press enter to continue\"])\n  13 +  Welcome to Codex, Sign in with ChatGPT, Press enter to continue\n";
    assert!(fed(diff).detect(AgentKind::Codex).is_none());
}

const CLAUDE_NOTES: &str =
    include_str!("../../../tests/fixtures/start-screens/claude-2.1.332-security-notes.txt");
const CODEX_SIGN_IN: &str =
    include_str!("../../../tests/fixtures/start-screens/codex-0.162.1-sign-in.txt");

/// A start dialog's rows on the screen (an agent showing one of the files above) never change what another prompt
/// reads as: a question, a plan approval, Codex's rate-limit question and the shells notice keep their kind, so
/// their cards can still be answered.
#[test]
fn start_dialog_rows_never_change_another_prompt() {
    let rule = "\u{2500}".repeat(40);
    for (kind, quoted, tail) in [
        (AgentKind::Claude, CLAUDE_NOTES, format!("{rule}\n \u{2610} Colour\n\nWhich colour?\n\n\u{276f} 1. red\n  2. blue\n{rule}\n\nEnter to select \u{b7} Esc to cancel\n")),
        (AgentKind::Claude, CLAUDE_NOTES, format!("{rule}\n Ready to code?\n\n Claude has written up a plan and is ready to execute. Would you like to proceed?\n\n \u{276f} 1. Yes, and auto-accept edits\n   2. Yes, and manually approve edits\n   3. No, keep planning\n")),
        (AgentKind::Claude, CLAUDE_NOTES, " Background shells still running\n \u{276f} 1. Kill and exit\n   2. Keep waiting\n".to_string()),
        (AgentKind::Codex, CODEX_SIGN_IN, "  Approaching rate limits\n  Switch to a smaller model?\n\n\u{203a} 1. Switch\n  2. Keep current model\n\n  Press enter to confirm or esc to go back\n".to_string()),
    ] {
        let alone = fed(&tail).detect(kind).map(|d| d.kind);
        let with = fed(&format!("{quoted}{tail}")).detect(kind).map(|d| d.kind);
        assert!(alone.is_some(), "{tail}");
        assert_eq!(with, alone, "{tail}");
    }
}

/// Once the agent's input box has shown, the session is past its start: a redraw that shows a start dialog's rows
/// with no box (a transcript view, a frame read between the transcript and the box) is no card.
#[test]
fn start_dialog_rows_after_the_input_box_are_no_card() {
    let rule = "\u{2500}".repeat(40);
    for (kind, quoted, the_box) in [
        (
            AgentKind::Claude,
            CLAUDE_NOTES,
            format!("{rule}\n\u{276f} \n{rule}\n"),
        ),
        (
            AgentKind::Codex,
            CODEX_SIGN_IN,
            "\n\u{203a} Ask Codex to do anything\n".to_string(),
        ),
    ] {
        assert!(
            fed(quoted).detect(kind).is_some(),
            "a start screen before the box is a card"
        );
        let mut s = fed(&the_box);
        assert!(s.detect(kind).is_none());
        if kind == AgentKind::Codex {
            s.mark_started(); // Codex's start ends with its first hook, not its composer
        }
        s.feed(format!("\x1b[2J\x1b[H{}", quoted.replace('\n', "\r\n")).as_bytes());
        assert!(s.detect(kind).is_none(), "{quoted}");
    }
    // Heading rows alone, without the dialog's own options, are no start dialog either.
    let rows = " Select login method:\n\n Choose the text style that looks best with your terminal\n\n Security notes:\n\n Press Enter to continue\n";
    assert!(fed(rows).detect(AgentKind::Claude).is_none());
    let rows = "  Welcome to Codex, OpenAI's command-line coding agent\n\n  \u{2728} Update available! 0.161.0 -> 0.170.0\n\n  Press enter to continue\n";
    assert!(fed(rows).detect(AgentKind::Codex).is_none());
}

/// Codex 0.162.1 started by the core draws its composer ("› Ask Codex to do anything") for a moment before its
/// sign-in screen: that composer does not end Codex's start, so the sign-in screen after it is still a card.
/// Codex's start ends with its first hook after SessionStart (`mark_started`).
#[test]
fn codex_composer_before_its_sign_in_screen_does_not_end_the_start() {
    let mut s = fed("\n\u{203a} Ask Codex to do anything\n");
    assert!(s.detect(AgentKind::Codex).is_none());
    s.feed(format!("\x1b[2J\x1b[H{}", CODEX_SIGN_IN.replace('\n', "\r\n")).as_bytes());
    assert_eq!(
        s.detect(AgentKind::Codex).map(|d| d.kind),
        Some(Kind::Dialog)
    );
    s.mark_started();
    assert!(s.detect(AgentKind::Codex).is_none());
}

/// A Codex that runs none of Nunchiro's general hooks (its own hooks file keeps them out) ends its start too: by
/// a running turn on its screen, or by its composer once a start dialog was read (it was answered, or it never was
/// one). After that a start dialog's rows with no composer (its transcript view, a redraw read before its
/// composer) are no card.
#[test]
fn codex_start_ends_without_a_hook() {
    let redraw = |s: &mut Screen, text: &str| {
        s.feed(format!("\x1b[2J\x1b[H{}", text.replace('\n', "\r\n")).as_bytes());
    };
    let composer = "\n\u{203a} Ask Codex to do anything\n\n  gpt-5-codex medium \u{b7} /tmp/x\n";
    let view = format!(
        "{CODEX_SIGN_IN}\n  \u{2191}/\u{2193} to scroll   pgup/pgdn to page   home/end to jump\n  q to quit   esc to edit prev\n"
    );
    // A turn ran, then its transcript view shows a start dialog's rows.
    let mut s = fed(composer);
    assert!(s.detect(AgentKind::Codex).is_none());
    redraw(
        &mut s,
        &format!("\u{2022} Working (1s \u{2022} esc to interrupt)\n{composer}"),
    );
    assert!(s.detect(AgentKind::Codex).is_none());
    redraw(&mut s, &view);
    assert!(s.detect(AgentKind::Codex).is_none(), "after a turn");
    // A resumed session's rows read before its composer is drawn under them: a card for that read, as for a real
    // sign-in screen, and none once the composer showed.
    let mut s = fed(CODEX_SIGN_IN);
    assert_eq!(
        s.detect(AgentKind::Codex).map(|d| d.kind),
        Some(Kind::Dialog)
    );
    redraw(&mut s, &format!("{CODEX_SIGN_IN}{composer}"));
    assert!(s.detect(AgentKind::Codex).is_none());
    redraw(&mut s, CODEX_SIGN_IN);
    assert!(s.detect(AgentKind::Codex).is_none(), "after the composer");
}

/// Before the start is over too, another prompt's card is that prompt: Codex's edit approval under a start
/// dialog's rows (the agent showed one of the files above) keeps its own text.
#[test]
fn a_prompt_under_start_dialog_rows_keeps_its_own_text() {
    let edit = "  Would you like to make the following edits?\n\n  crates/x.rs (+1 -0)\n    1 +fn a() {}\n\n\u{203a} 1. Yes, proceed (y)\n  2. Yes, and don't ask again for these files (a)\n  3. No, and tell Codex what to do differently (esc)\n\n  Press enter to confirm or esc to cancel\n";
    let d = fed(&format!("{CODEX_SIGN_IN}\n{edit}"))
        .detect(AgentKind::Codex)
        .expect("card");
    assert_eq!(d.kind, Kind::Dialog);
    assert!(
        d.text
            .trim_start()
            .starts_with("Would you like to make the following edits?"),
        "{}",
        d.text
    );
}

/// Claude draws its start screens in pieces (rows arrive in more than one read). From the first read that shows
/// the dialog, its card text stays the same while the rest arrives, so the card keeps one id.
#[test]
fn a_start_dialog_drawn_in_pieces_keeps_one_card_text() {
    let login = " Select login method:\n\n \u{276f} 1. Claude account with subscription \u{b7} Pro, Max, Team, or Enterprise\n\n   2. Anthropic Console account \u{b7} API usage billing\n\n   3. 3rd-party platform \u{b7} Amazon Bedrock, Microsoft Foundry, or Vertex AI\n";
    let update = "\u{2728} Update available! 0.161.0 -> 0.170.0\n\n\u{203a} 1. Update now\n  2. Skip\n  3. Skip until next version\n\n  Press enter to continue\n";
    for (kind, text) in [
        (
            AgentKind::Claude,
            include_str!("../../../tests/fixtures/start-screens/claude-2.1.332-theme.txt"),
        ),
        (AgentKind::Claude, CLAUDE_NOTES),
        (AgentKind::Claude, login),
        (AgentKind::Codex, CODEX_SIGN_IN),
        (AgentKind::Codex, update),
    ] {
        let mut s = Screen::new(200, 60);
        let mut texts = vec![];
        for row in text.lines() {
            s.feed(format!("{row}\r\n").as_bytes());
            if let Some(d) = s.detect(kind) {
                texts.push(d.text);
            }
        }
        texts.dedup();
        assert_eq!(texts.len(), 1, "{texts:#?}");
    }
}
