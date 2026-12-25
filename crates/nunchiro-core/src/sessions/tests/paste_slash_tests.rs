//! Bracketed-paste inner slash-line delivery: only inner lines of a bracketed paste after a visible earlier line whose
//! first word holds at least two `/` (e.g. `// ...`, `/tmp/foo/bar.txt`) pass the restricted Claude slash guard.
use super::*;

fn claude_box(paste: bool) -> String {
    let mode = if paste { "\x1b[?2004h" } else { "" };
    format!(
        "{mode}\x1b[2J\x1b[H{RULE}{RULE}{RULE}\r\n\u{276f} \r\n{RULE}{RULE}{RULE}\r\n  footer\r\n"
    )
}

fn claude_seat(name: &str, paste: bool) -> Flood {
    let mut f = unobserved(name, claude_box(paste).as_bytes());
    let id = f.id.clone();
    let entry = f.core.entries.get_mut(&id).unwrap();
    entry.meta.kind = AgentKind::Claude;
    entry.meta.label = "Ada".into();
    f.core.tick().unwrap();
    f
}

fn write_restricted(f: &mut Flood, content: &str, submit: bool) -> Result<bool, String> {
    let id = f.id.clone();
    let row = f
        .core
        .begin_send(&id, &id, content.into(), vec![], submit, "attempting")
        .unwrap();
    let row = role_skills::headed(&mut f.core, &id, row).unwrap();
    f.core.write_send(&id, &row)
}

fn assert_slash_refused(res: Result<bool, String>, label: &str) {
    let err = res.expect_err(&format!("expected slash refusal for {label}"));
    assert!(
        err.contains("slash command refused"),
        "{label}: unexpected error: {err}"
    );
}

#[test]
fn paste_inner_double_slash_line_is_delivered() {
    let mut f = claude_seat("paste-double-slash", true);
    let text = "hello\n// crates/foo.rs";
    assert_eq!(write_restricted(&mut f, text, true), Ok(true));
    enter_1085(&mut f);
    assert_eq!(got(&f), [paste_1085(text), b"\r".to_vec()].concat());
}

#[test]
fn paste_inner_absolute_path_line_is_delivered() {
    let mut f = claude_seat("paste-abs-path", true);
    let text = "check\n/tmp/foo/bar.txt";
    assert_eq!(write_restricted(&mut f, text, true), Ok(true));
    enter_1085(&mut f);
    assert_eq!(got(&f), [paste_1085(text), b"\r".to_vec()].concat());
}

#[test]
fn paste_inner_indented_comment_and_middle_line_are_delivered() {
    let mut f = claude_seat("paste-middle-slash", true);
    let text = "check this snippet:\n  // /opt/tool/bin\n/etc/hosts\nthanks";
    assert_eq!(write_restricted(&mut f, text, true), Ok(true));
    enter_1085(&mut f);
    assert_eq!(got(&f), [paste_1085(text), b"\r".to_vec()].concat());
}

#[test]
fn paste_slash_adversarial_refusal_guards() {
    let mut f = claude_seat("paste-adv-on", true);
    let refused_cases = [
        ("done_model_opus", "done\n/model opus"),
        ("line1_double_slash", "//model opus"),
        ("blank_line1_double_slash", "\n//model"),
        ("spaces_line1_double_slash", "   \n//model"),
        ("zwsp_line1_double_slash", "\u{200b}\n//model"),
        ("bom_line1_double_slash", "\u{feff}\n//model"),
        ("zwnj_line1_double_slash", "\u{200c}\n//model"),
        ("zwj_line1_double_slash", "\u{200d}\n//model"),
        ("wj_line1_double_slash", "\u{2060}\n//model"),
        ("braille_blank_line1", "\u{2800}\n//model"),
        ("combining_mark_line1", "\u{0301}\n//model"),
        ("third_line_single_slash", "done\n//x\n/model opus"),
        ("zwsp_before_single_slash", "done\n\u{200b}/model"),
        ("zwsp_before_double_slash", "done\n\u{200b}//x"),
        ("space_zwsp_before_double_slash", "done\n \u{200b}//x"),
        ("bom_before_double_slash", "done\n\u{feff}//x"),
        ("zwsp_between_slashes", "done\n/\u{200b}/x"),
        ("zwsp_inside_path_word", "done\n/model\u{200b}/x"),
        ("line_sep_before_double_slash", "done\n\u{2028}//x"),
        ("line_sep_after_double_slash", "done\n//x\u{2028}/model"),
        ("single_slash_word", "done\n/foo"),
        ("single_slash_followed_by_path", "done\n/model /tmp/a/b"),
        ("braille_blank_separator_slash", "done\n/model\u{2800}/a/b"),
    ];
    for (label, text) in refused_cases {
        assert_slash_refused(write_restricted(&mut f, text, true), label);
    }
    assert_eq!(got(&f), b"", "no bytes written on any refused paste");

    // Non-submit send (`submit = false`) does not use bracketed paste -> must refuse inner `// x`.
    assert_slash_refused(
        write_restricted(&mut f, "done\n// x\n", false),
        "non_submit_no_paste",
    );
    assert_eq!(got(&f), b"", "no bytes written on non-submit refusal");

    // Bracketed paste OFF -> must refuse `done\n// x` even on submit.
    let mut no_paste = claude_seat("paste-adv-off", false);
    assert_slash_refused(
        write_restricted(&mut no_paste, "done\n// x", true),
        "bracketed_paste_off",
    );
    assert_eq!(got(&no_paste), b"", "no bytes written when paste is off");
}
