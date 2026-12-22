use super::*;
use crate::api::AgentKind;

/// Claude Code 2.1.337 renamed the `--add-dir` No option from "No, exit" to "No, start without it" (with footer
/// "Enter to confirm · Esc to exit"). Both standalone and below an answered workspace-trust prompt ("No, exit"),
/// `add_dir_question`, `live_start`, `start_rows`, `start_question_left`, and `past_start` must recognize it.
#[test]
fn claude_2_1_337_add_dir_no_start_without_it() {
    let folder = std::path::Path::new(
        "/private/tmp/diag-w-jjp3lmbo/artifacts/846e69d8-fce5-4643-827a-fc8456132193",
    );
    let standalone = format!(
        " Adding a new directory:\n\n {}\n\n This session hasn't worked here before. Is this a directory you created or one you trust?\n\n Security guide\n\n \u{276f} No, start without it\n   Yes, add it\n\n Enter to confirm \u{b7} Esc to exit\n",
        folder.display()
    );
    assert_eq!(add_dir_question(&standalone, folder), Some(false));
    assert!(live_start(&standalone));
    assert!(start_rows(&standalone));
    assert!(start_question_left(&standalone));
    assert!(!past_start(&standalone));

    let on_yes = standalone.replace(
        "\u{276f} No, start without it\n   Yes, add it",
        "  No, start without it\n \u{276f} Yes, add it",
    );
    assert_eq!(add_dir_question(&on_yes, folder), Some(true));
    assert!(live_start(&on_yes));

    let below_trust = format!(
        " Accessing workspace:\n\n /tmp/orchard\n\n Quick safety check: Is this a project you created or one you trust?\n\n   No, exit\n \u{276f} Yes, I trust this folder\n\n{standalone}"
    );
    assert_eq!(add_dir_question(&below_trust, folder), Some(false));
    let below_trust_yes = below_trust.replace(
        "\u{276f} No, start without it\n   Yes, add it",
        "  No, start without it\n \u{276f} Yes, add it",
    );
    assert_eq!(add_dir_question(&below_trust_yes, folder), Some(true));
}

#[test]
fn claude_2_1_337_add_dir_cut_off_and_diff_boundaries() {
    let cutoff = " Adding a new directory:\n /tmp/orchard\n \u{2193} No, start without it\n Esc to exit \u{b7} To add it, first make the window taller\n";
    assert!(cut_off(cutoff));
    assert!(live_start(cutoff));
    assert!(start_question_left(cutoff));
    let mut s = Screen::new(80, 24);
    s.feed(cutoff.replace('\n', "\r\n").as_bytes());
    let text = s.text();
    assert!(
        s.detect_in(AgentKind::Claude, &text).is_some(),
        "cut-off 2.1.337 add-dir prompt must raise a card"
    );

    let diff = " \u{23fa} Update(crates/x/screen_tests.rs)\n  \u{23bf}  Updated crates/x/screen_tests.rs with 6 additions\n      12 +   Adding a new directory:\n      13 +   /tmp/p\n      14 +   This session hasn't worked here before. Is this a directory you created or one you trust?\n      15 +   \u{276f} No, start without it\n      16 +     Yes, add it\n      17 +   Enter to confirm \u{b7} Esc to exit\n";
    let mut s2 = Screen::new(120, 40);
    s2.feed(diff.replace('\n', "\r\n").as_bytes());
    let text2 = s2.text();
    assert!(
        s2.detect_in(AgentKind::Claude, &text2).is_none(),
        "2.1.337 add-dir prompt inside an Edit diff must not raise a card"
    );
}

/// Claude Code 2.1.337 asks "Allow external CLAUDE.md file imports?" unnumbered at start. It must read as a live start
/// question (wide, narrow, cursor on either row) and must not end the start.
#[test]
fn claude_external_imports_dialog_is_a_live_start_question() {
    let wide = " Allow external CLAUDE.md file imports?\n\n External imports: /tmp/orchard/AGENTS.md\n\n \u{276f} No, disable external imports\n   Yes, allow external imports\n\n Enter to confirm \u{b7} Esc to disable\n";
    let on_yes = wide.replace(
        "\u{276f} No, disable external imports\n   Yes, allow external imports",
        "  No, disable external imports\n \u{276f} Yes, allow external imports",
    );
    let narrow = wide.replace(
        "Enter to confirm \u{b7} Esc",
        "Enter to confirm \u{b7}\n Esc",
    );
    for text in [wide.to_string(), on_yes, narrow] {
        assert!(live_start(&text), "{text}");
        assert!(start_rows(&text), "{text}");
        assert!(start_question_left(&text), "{text}");
        assert!(!past_start(&text), "{text}");
        let mut s = Screen::new(120, 40);
        s.feed(text.replace('\n', "\r\n").as_bytes());
        let shown = s.text();
        let d = s.detect_in(AgentKind::Claude, &shown).expect("a card");
        assert_eq!(d.kind, Kind::Dialog);
        assert!(
            d.choices.is_empty(),
            "terminal-only: Yes loads external files"
        );
        assert!(!s.started(), "{text}");
    }
}

#[test]
fn claude_external_imports_cut_off_and_diff_boundaries() {
    let cutoff = " Allow external CLAUDE.md file imports?\n \u{2193} No, disable external imports\n Esc to disable \u{b7} To allow it, first make the window taller\n";
    assert!(cut_off(cutoff));
    assert!(live_start(cutoff));
    assert!(start_question_left(cutoff));
    let mut s = Screen::new(80, 24);
    s.feed(cutoff.replace('\n', "\r\n").as_bytes());
    let text = s.text();
    assert!(s.detect_in(AgentKind::Claude, &text).is_some());

    let diff = " \u{23fa} Update(crates/x/screen_tests.rs)\n  \u{23bf}  Updated crates/x/screen_tests.rs with 6 additions\n      12 +   Allow external CLAUDE.md file imports?\n      13 +   External imports: /tmp/p/AGENTS.md\n      14 +   \u{276f} No, disable external imports\n      15 +     Yes, allow external imports\n      16 +   Enter to confirm \u{b7} Esc to disable\n";
    let mut s2 = Screen::new(120, 40);
    s2.feed(diff.replace('\n', "\r\n").as_bytes());
    let text2 = s2.text();
    assert!(s2.detect_in(AgentKind::Claude, &text2).is_none());
}

#[test]
fn stale_vim_box_yields_to_a_live_prompt() {
    let text = "──\n> old\n  -- INSERT --\n──\n❯ live\n  footer";
    let kind = AgentKind::Claude;
    assert!(!vim_box(text));
    assert_eq!(under_box(kind, text), "  footer");
    assert!(Screen::new(80, 12).note_box(kind, text));
    assert!(crate::delivery::ready(kind, &Default::default(), &[], text));
}

#[test]
fn stale_vim_box_yields_to_dialog_choices() {
    let kind = AgentKind::Claude;
    for choice in ["❯ 1. Yes", "  2. No", " ● 1) Accept"] {
        let text = format!("──\n> old\n  -- INSERT --\n{choice}");
        assert!(!vim_box(&text), "{choice}");
        assert_eq!(under_box(kind, &text), text);
        assert!(!Screen::new(80, 12).note_box(kind, &text));
        assert!(!crate::delivery::ready(
            kind,
            &Default::default(),
            &[],
            &text
        ));
    }
}

#[test]
fn vim_start_requires_a_framed_prompt_and_mode() {
    let mut screen = Screen::new(80, 12);
    screen.feed("──\r\n> draft".as_bytes());
    assert_eq!(screen.composer_row(), None);
    assert!(!past_start(&screen.text()));
    screen.feed(b"\r\n  -- NORMAL --");
    assert_eq!(screen.composer_row(), Some(1));
    assert!(past_start(&screen.text()));
}

fn hint_box(row: &str) -> Screen {
    let mut screen = Screen::new(60, 6);
    screen.feed(format!("────\r\n\x1b[m❯\u{a0}{row}\x1b[m\x1b[K\r\n────\r\n").as_bytes());
    screen
}

#[test]
fn grey_hint_placeholder_and_korean_text() {
    for colour in ["38;2;95;95;95", "38;5;240"] {
        for text in ["Try \"fix typecheck errors\"", "유형 오류 수정하기"] {
            let screen = hint_box(&format!("\x1b[{colour}m{text}"));
            assert_eq!(
                screen.text().lines().nth(1),
                Some(format!("❯\u{a0}{text}").as_str())
            );
            assert!(screen.composer_faint(), "{colour}");
        }
    }
}

#[test]
fn grey_hint_requires_every_text_cell() {
    for row in [
        "c",
        "c\x1b[38;2;95;95;95mommit",
        "\x1b[38;2;95;95;96m/model",
        "\x1b[38;5;33m/help",
        "\x1b[38;5;59mtyped",
        "\x1b[38;5;241mtyped",
        "\x1b[48;2;95;95;95mtyped",
        "\x1b[58;5;240mtyped",
        "\x1b[38;2;95;95;95m ",
    ] {
        assert!(!hint_box(row).composer_faint(), "{row:?}");
    }
    for reset in ["", "0", "39", "31", "97", "38;5;2", "38;2;2;95;95"] {
        let row = format!("\x1b[38;2;95;95;95mfix\x1b[{reset}m!");
        assert!(!hint_box(&row).composer_faint(), "{reset}");
    }
    let mut codex = Screen::new(60, 6);
    codex.feed("› \x1b[38;2;95;95;95mdraft".as_bytes());
    assert!(!codex.composer_faint());
}

#[test]
fn grey_hint_survives_intensity_reset_but_not_erase_or_overwrite() {
    let mut screen = hint_box("\x1b[2;38;5;240;22mcommit");
    assert!(screen.composer_faint());
    screen.feed(b"\x1b[2;3Hc");
    assert!(!screen.composer_faint());
    screen.feed(b"\x1b[2;3H\x1b[K");
    assert!(!screen.composer_faint());
    screen.feed(b"draft");
    assert!(!screen.composer_faint());
    assert_eq!(screen.text().lines().nth(1), Some("❯\u{a0}draft"));
}

#[test]
fn grey_hint_colour_is_independent_of_fast_mode_faint() {
    for colour in ["38;2;95;95;95", "38;5;240"] {
        let mut screen = hint_box(&format!("\x1b[{colour}mtry this"));
        screen.feed(format!("\x1b[{colour}m↯").as_bytes());
        assert_eq!(screen.fast_mark(), Some(false));
        screen.feed(b"\r\x1b[2;39m\xe2\x86\xaf");
        assert_eq!(screen.fast_mark(), Some(true));
        assert!(screen.composer_faint(), "{colour}");
    }
}
