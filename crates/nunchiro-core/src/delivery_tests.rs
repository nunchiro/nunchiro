use super::*;

fn send_row(content: &str, submit: bool) -> Send {
    Send {
        id: "s1".into(),
        sender: "s-lead".into(),
        at: 1,
        completion_seq: 0,
        last_activity: 0,
        content: content.into(),
        keys: vec![],
        submit,
        status: "attempting".into(),
        settle: None,
        remote: None,
        replaced: None,
    }
}

fn prepare_restricted(screen: &str, content: &str, bracketed_paste: bool) -> Result<Input, String> {
    Input::default().prepare(screen, &send_row(content, true), true, bracketed_paste)
}

#[test]
fn paste_inner_double_slash_line_is_delivered() {
    prepare_restricted("❯ ", "hello\n// crates/foo.rs", true).unwrap();
    prepare_restricted("❯ ", "hello\n  // indented comment", true).unwrap();
    prepare_restricted("❯ ", "hello\n//\nworld", true).unwrap();
    prepare_restricted("❯ ", "hello\n\n// after blank line", true).unwrap();
    // Emoji variation selector after the first word is fine.
    prepare_restricted("❯ ", "hello\n// \u{26a0}\u{fe0f} warning", true).unwrap();
}

#[test]
fn paste_inner_absolute_path_line_is_delivered() {
    prepare_restricted("❯ ", "check\n/tmp/foo/bar.txt", true).unwrap();
    prepare_restricted("❯ ", "check\n/etc/hosts", true).unwrap();
    prepare_restricted("❯ ", "check\n/opt/tool/bin --flag", true).unwrap();
    // macOS NFD combining accent in a path segment stays allowed.
    prepare_restricted("❯ ", "check\n/tmp/cafe\u{0301}/file.txt", true).unwrap();
}

#[test]
fn paste_inner_slash_refuses_all_adversarial_inputs() {
    let refused = [
        ("done_model_opus", "done\n/model opus"),
        ("line1_double_slash", "//model opus"),
        ("line1_abs_path", "/tmp/foo/bar.txt"),
        ("blank_line1", "\n//model"),
        ("spaces_line1", "   \n//model"),
        ("nbsp_line1", "\u{00a0}\n//model"),
        ("zwsp_line1", "\u{200b}\n//model"),
        ("bom_line1", "\u{feff}\n//model"),
        ("zwnj_line1", "\u{200c}\n//model"),
        ("zwj_line1", "\u{200d}\n//model"),
        ("wj_line1", "\u{2060}\n//model"),
        ("braille_blank_line1", "\u{2800}\n//model"),
        ("hangul_filler_line1", "\u{3164}\n//model"),
        ("combining_mark_line1", "\u{0301}\n//model"),
        ("variation_selector_line1", "\u{fe0f}\n//model"),
        ("third_line_single_slash", "done\n//x\n/model opus"),
        ("zwsp_before_single_slash", "done\n\u{200b}/model"),
        ("zwsp_before_double_slash", "done\n\u{200b}//x"),
        ("space_then_zwsp_before_double_slash", "done\n \u{200b}//x"),
        ("bom_before_double_slash", "done\n\u{feff}//x"),
        ("zwnj_before_double_slash", "done\n\u{200c}//x"),
        ("zwj_before_double_slash", "done\n\u{200d}//x"),
        ("wj_before_double_slash", "done\n\u{2060}//x"),
        ("tag_before_double_slash", "done\n\u{e0001}//x"),
        (
            "variation_selector_before_double_slash",
            "done\n\u{fe0f}//x",
        ),
        ("hangul_filler_before_double_slash", "done\n\u{3164}//x"),
        ("braille_blank_before_double_slash", "done\n\u{2800}//x"),
        ("zwsp_between_slashes", "done\n/\u{200b}/x"),
        ("zwsp_in_first_word", "done\n/model\u{200b}/x"),
        ("bidi_override_in_first_word", "done\n/model\u{202e}/x"),
        ("braille_blank_in_first_word", "done\n/model\u{2800}/a/b"),
        ("single_slash_word", "done\n/foo"),
        ("bare_slash", "done\n/"),
        ("single_slash_then_path", "done\n/model /tmp/a/b"),
        ("nbsp_after_single_slash", "done\n/model\u{00a0}/tmp/a/b"),
        ("fullwidth_second_slash", "done\n/\u{ff0f}x"),
        ("cr_on_line", "done\n//x\r/model"),
        ("cr_before_double_slash", "done\n\r//x"),
        ("cr_trailing_in_paste", "done\n//x\r"),
        ("nel_on_line", "done\n//x\u{0085}/model"),
        ("line_sep_before_double_slash", "done\n\u{2028}//x"),
        ("line_sep_after_double_slash", "done\n//x\u{2028}/model"),
        ("para_sep_after_double_slash", "done\n//x\u{2029}/model"),
        ("esc_in_line", "done\n//x\x1b[201~/model"),
        ("c1_csi_in_line", "done\n//x\u{009b}201~/model"),
    ];
    for (name, text) in refused {
        let err = prepare_restricted("❯ ", text, true)
            .err()
            .unwrap_or_else(|| panic!("expected refusal for {name} ({text:?})"));
        assert!(
            err.contains("slash command refused"),
            "{name}: unexpected error: {err}"
        );
    }

    // Bracketed paste off must refuse even valid inner `// x` and `/tmp/a/b`.
    for text in ["done\n// x", "done\n/tmp/a/b"] {
        let err = prepare_restricted("❯ ", text, false)
            .err()
            .unwrap_or_else(|| panic!("expected refusal with paste off for {text:?}"));
        assert!(err.contains("slash command refused"), "{err}");
    }

    // Existing non-faint composer text on screen does not count as an earlier visible line of this send.
    let err = prepare_restricted("❯ already typed", "\n//x", true)
        .err()
        .expect("screen text must not satisfy earlier-line condition");
    assert!(err.contains("slash command refused"), "{err}");

    // Existing slash command on screen must still be refused on line 1 even in a multi-line paste.
    let err = prepare_restricted("❯ /model", " opus\n//x", true)
        .err()
        .expect("existing composer slash command must be refused");
    assert!(err.contains("slash command refused"), "{err}");

    // Keys-only enter submit never gets paste inner-line relaxation.
    let prior = Input {
        line: Some("//x".into()),
        typed: "//x".into(),
        uncertain: false,
    };
    let enter = Send {
        content: String::new(),
        keys: vec!["enter".into()],
        submit: false,
        ..send_row("", false)
    };
    let err = prior
        .prepare("❯ ", &enter, true, true)
        .err()
        .expect("enter key submit must remain fail-closed");
    assert!(err.contains("slash command refused"), "{err}");
}

#[test]
fn vim_prompt_ready_before_first_turn() {
    for mode in ["INSERT", "NORMAL"] {
        let screen = vim_screen(mode);
        assert!(screen.lines().any(composer_mark));
        assert!(ready(
            AgentKind::Claude,
            &queue::Attention::default(),
            &[],
            &screen
        ));
    }
    assert!(!composer_mark("> 1. Yes"));
}

pub(crate) fn vim_screen(mode: &str) -> String {
    let rule = "─".repeat(73);
    format!(
        "{rule}\n> Try \"create a util logging.py that...\"\n{rule}\n  🤖Ready [🔥] | 📁example-repo 🌿main*\n  📊ctx ○ 0%/1M | 🟢7d 18% ⏳d7h\n  -- {mode} -- ⏵⏵ bypass permissions on (shift+tab to cycle)"
    )
}

#[test]
fn restricted_vim_submit_checks_the_live_composer() {
    let screen = "❯ old\n──\n> /permissions\n──\n  -- INSERT --";
    let enter = Send {
        keys: vec!["enter".into()],
        ..send_row("", false)
    };
    for send in [enter, send_row(" extra", true)] {
        let result = Input::default().prepare(screen, &send, true, false);
        assert!(result.is_err_and(|e| e.contains("slash command refused")));
    }
    assert!(prepare_restricted("❯ ok\n> /permissions", "", false).is_ok());
}
