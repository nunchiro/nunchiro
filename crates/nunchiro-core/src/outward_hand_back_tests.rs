//! How often a stopped command goes back to its agent, and how an ACP agent's command is judged.
use super::*;
use serde_json::json;

/// Only a higher number of the core starts a new count. The same one, a lower one and none do not.
#[test]
fn only_a_higher_turn_starts_a_new_count() {
    let mut returns = Returns::default();
    let mut next = |turn| returns.one_more(turn);
    assert_eq!([0, 0, 0].map(&mut next), [true, true, false]);
    assert_eq!(
        [5, 0, 5, 3, 0].map(&mut next),
        [true, true, false, false, false]
    );
    assert_eq!([6, 6, 6].map(&mut next), [true, true, false]);
}

/// An ACP command and its variables: which are stopped, and which of them are plain.
#[test]
fn an_acp_command_is_judged_alone_and_with_its_variables() {
    let judge = |command: &str, args: &[&str], env: &[(&str, &str)]| {
        let env: Vec<Value> = env
            .iter()
            .map(|(name, value)| json!({"name": name, "value": value}))
            .collect();
        let params = json!({"command": command, "args": args, "env": env});
        acp_kind(&params, false).map(|(_, plain)| plain)
    };
    // The command is the hit: plain or not is its own form, whatever the variables hold.
    assert_eq!(judge("npm", &["publish"], &[]), Some(true));
    assert_eq!(judge("npm", &["publish"], &[("A", "x\ny; z")]), Some(true));
    assert_eq!(judge("sh", &["-c", "true\nnpm publish"], &[]), Some(false));
    assert_eq!(judge("true; npm publish", &[], &[]), Some(false));
    assert_eq!(judge("npm publish; true", &["x"], &[]), Some(false));
    // Only the variables are the hit.
    for value in [
        "npm publish",
        "it's; npm publish",
        "'; echo 'lark npm publish #",
        "'\\''; npm publish",
        "\n<<E\nnpm publish",
    ] {
        let script = ["-c", "eval \"${X#*lark}\""];
        assert_eq!(
            judge("sh", &script, &[("X", value)]),
            Some(false),
            "{value}"
        );
        assert_eq!(judge("true", &[], &[("X", value)]), Some(false), "{value}");
    }
    let two = [("A", "npm"), ("B", "publish")];
    assert_eq!(judge("sh", &["-c", "$A $B"], &two), Some(false));
    // A name that no shell takes.
    for name in ["", "BASH_FUNC_x%%", "A;B", "A=B", "1A", "A B"] {
        assert_eq!(judge("true", &[], &[(name, "wren")]), Some(false), "{name}");
    }
    assert_eq!(judge("true", &[], &[("A", "wren"), ("_b1", "")]), None);
    assert_eq!(judge("cargo", &["build"], &[]), None);
}

/// One program with its own argument list is one plain command, whatever text an argument holds.
#[test]
fn one_acp_act_with_text_in_an_argument_is_plain() {
    for notes in ["it's ready", "First; second", "Lark & Wren", "Costs $5"] {
        let params =
            json!({"command": "gh", "args": ["release", "create", "v7", "--notes", notes]});
        let plain = acp_kind(&params, false).map(|(_, plain)| plain);
        assert_eq!(plain, Some(true), "{notes}");
    }
}

/// A script in an argument is still read by the check: the command stops. It is one program with its words, so it is a
/// card at once, as `sh -c '...'` is in the other agents.
#[test]
fn an_act_in_the_script_of_an_argument_still_stops() {
    for shell in ["sh", "/bin/bash"] {
        for script in [
            "a; npm publish",
            "a && npm publish",
            "echo 'a'; npm publish",
        ] {
            for home in [false, true] {
                let params = json!({"command": shell, "args": ["-c", script]});
                let stop = Some((Kind::Publish, true));
                assert_eq!(acp_kind(&params, home), stop, "{shell} {script}");
            }
        }
    }
}

/// The cases of `cases` (command and arguments) that do not get the answer `stops`, in a project or in Home.
fn wrong(cases: &[(&str, &[&str])], stops: bool) -> Vec<String> {
    let differs = |(command, args): &&(&str, &[&str])| {
        [false, true].iter().any(|home| {
            [json!([]), json!([{"name": "LARK", "value": "two words"}])]
                .iter()
                .any(|env| {
                    let params = json!({"command": command, "args": args, "env": env});
                    acp_kind(&params, *home).is_some() != stops
                })
        })
    };
    let shown = |(command, args): &(&str, &[&str])| format!("{command} {args:?}");
    cases.iter().filter(differs).map(shown).collect()
}

/// An agent sends its arguments apart, so text in one of them is never the end of the command nor a second argument.
#[test]
fn each_acp_argument_is_read_by_itself() {
    let missed = wrong(
        &[
            ("npm", &["--tag=wren; echo", "publish"]),
            ("npm", &["--tag=wren && grep", "publish", "."]),
            ("npm", &["--tag=wren; git commit -m", "publish"]),
            ("npm", &["--tag=wren\necho", "publish"]),
            ("npm", &["publish", "wren --dry-run"]),
            ("npm", &["publish", "--dry-run wren"]),
            ("gh", &["--lark=a; echo", "release", "create", "v7"]),
            ("npx", &["--lark=a; echo", "-c", "npm publish"]),
        ],
        true,
    );
    assert!(missed.is_empty(), "{missed:#?}");
}

/// The same with a shift sign in the text.
#[test]
fn an_acp_argument_with_a_shift_sign_still_stops() {
    let missed = wrong(
        &[
            ("npm", &["--tag=1 << 2; echo", "publish"]),
            ("npm", &["publish", "1 << 2 --dry-run"]),
            (
                "nunchiro",
                &[
                    "agent",
                    "start",
                    "wren",
                    "--kind",
                    "claude",
                    "--prompt '1 << 2, publish'",
                ],
            ),
            (
                "nunchiro",
                &["agent start wren --kind claude --prompt '1 << 2, publish'"],
            ),
        ],
        true,
    );
    assert!(missed.is_empty(), "{missed:#?}");
}

/// Ordinary starts, reads and texts ask no more often than before.
#[test]
fn ordinary_acp_arguments_need_no_card() {
    let missed = wrong(
        &[
            ("claude", &["-p", "Read it.\ngrep -n publish notes.md"]),
            (
                "claude",
                &["-p", "Create the file.\nThen read the release notes."],
            ),
            (
                "claude",
                &["-p", "Say \"good morning\" to Wren; it is 'early'"],
            ),
            (
                "codex",
                &[
                    "exec",
                    "릴리스 노트를 읽고 요약해 주세요.\n파일은 고치지 마세요.",
                ],
            ),
            ("sh", &["-c", "cd wren && grep -rn publish ."]),
            ("bash", &["-lc", "git log | grep publish"]),
            ("env", &["bash", "-c", "ls; rg publish"]),
            ("cargo", &["test", "two words", "--", "--nocapture"]),
            ("node", &["-e", "const a = 1;\na + 2"]),
        ],
        false,
    );
    assert!(missed.is_empty(), "{missed:#?}");
    // With a variable in front these are stopped, as before; alone they are not.
    let alone: [(&str, &[&str]); 6] = [
        ("npm", &["publish", "--dry-run"]),
        ("echo", &["we publish later"]),
        ("rg", &["-n", "to publish", "."]),
        ("git", &["log", "--grep", "publish it"]),
        ("git", &["commit", "-m", "publish"]),
        (
            "nunchiro",
            &[
                "agent", "start", "wren", "--kind", "codex", "--prompt", "publish",
            ],
        ),
    ];
    for (command, args) in alone {
        let params = json!({"command": command, "args": args});
        assert_eq!(acp_kind(&params, false), None, "{command} {args:?}");
        assert_eq!(acp_kind(&params, true), None, "{command} {args:?}");
    }
}

/// The command may hold the first words of the line itself; they are read as words.
#[test]
fn a_command_that_holds_its_first_words_is_read_as_words() {
    let asked = |command: &str, args: &[&str], home| {
        acp_kind(&json!({"command": command, "args": args}), home).is_some()
    };
    let quiet: [(&str, &[&str]); 5] = [
        ("git log", &["--grep", "publish"]),
        ("git grep -n", &["publish", "crates"]),
        ("rg -n", &["publish", "src"]),
        ("git commit", &["-m", "publish notes"]),
        ("npm publish", &["--dry-run"]),
    ];
    for home in [false, true] {
        for (command, args) in quiet {
            assert!(!asked(command, args, home), "{command} {args:?}");
        }
    }
    let missed = wrong(
        &[
            ("gh release", &["--lark=a; echo", "create", "v7"]),
            ("npm --tag=wren", &["wren; echo", "publish"]),
            ("npm publish", &["wren --dry-run"]),
        ],
        true,
    );
    assert!(missed.is_empty(), "{missed:#?}");
}

/// A dry run stays one when another argument, such as a path, has a space in it.
#[test]
fn a_dry_run_with_a_space_in_a_path_needs_no_card() {
    let runs: [(&str, &[&str]); 3] = [
        (
            "cargo",
            &[
                "publish",
                "--dry-run",
                "--manifest-path",
                "my crate/Cargo.toml",
            ],
        ),
        ("npm", &["publish", "./my pkg", "--dry-run"]),
        ("pnpm", &["publish", "--dry-run", "./my pkg"]),
    ];
    for (command, args) in runs {
        for home in [false, true] {
            let params = json!({"command": command, "args": args});
            assert_eq!(acp_kind(&params, home), None, "{command} {args:?}");
        }
    }
}

/// The card shows the arguments as one line. A stop that this line does not explain is not plain.
#[test]
fn a_stop_that_only_the_arguments_give_is_not_plain() {
    let plain = |command: &str, args: &[&str]| {
        let params = json!({"command": command, "args": args});
        [false, true].map(|home| acp_kind(&params, home).map(|(_, plain)| plain))
    };
    assert_eq!(
        plain("npm", &["publish", "--dry-run wren"]),
        [Some(false); 2]
    );
    assert_eq!(
        plain("npm", &["--tag=wren; echo", "publish"]),
        [Some(false); 2]
    );
    assert_eq!(plain("npm", &["publish", "./my pkg"]), [Some(true); 2]);
}

/// The command of a request may be the line of the agent with more words beside it. Words that joining leaves as they
/// are get today's reading of the line.
#[test]
fn a_line_with_plain_arguments_is_read_as_one_line() {
    let lines: [(&str, &[&str]); 7] = [
        ("git log crates/wren", &["--grep", "publish"]),
        ("rg -n publish src/", &["-g", "*.rs"]),
        ("git log --grep \"publish\"", &["-n", "5"]),
        ("npm publish ./pkg", &["--dry-run"]),
        ("git log crates/wren", &["--grep", "publish it"]),
        ("cd wren && git log", &["--grep", "publish it"]),
        ("npm publish ./pkg", &["--dry-run", "--tag", "two words"]),
    ];
    for (command, args) in lines {
        for home in [false, true] {
            let params = json!({"command": command, "args": args});
            assert_eq!(acp_kind(&params, home), None, "{command} {args:?}");
        }
    }
}

/// The two quiet forms count only in the hook of a seat. A terminal of an ACP agent asks for them, also with a variable
/// beside the command or with another program name.
#[test]
fn the_quiet_forms_of_the_hook_ask_in_a_terminal() {
    let view = "gh repo view wren/lark --json visibility";
    let start = "nunchiro agent start wren --kind claude --prompt '1 << 2; publish'";
    let start_args = [
        "agent",
        "start",
        "wren",
        "--kind",
        "claude",
        "--prompt",
        "'1 << 2, publish'",
    ];
    let view_args = ["repo", "view", "wren/lark", "--json", "visibility"];
    let passed: Vec<Value> = [
        json!({"command": view}),
        json!({"command": "gh", "args": view_args}),
        json!({"command": "gh repo view", "args": view_args[2..]}),
        json!({"command": "g\\h", "args": view_args}),
        json!({"command": view, "env": [{"name": "PATH", "value": "/w/wren/bin"}]}),
        json!({"command": start}),
        json!({"command": "nunchiro", "args": start_args}),
        json!({"command": "nunchir\\o", "args": start_args}),
        json!({"command": "nunchiro 2>/dev/null", "args": start_args}),
        json!({"command": "gh 2>/dev/null", "args": view_args}),
        json!({"command": start, "env": [{"name": "PATH", "value": "/w/wren/bin"}]}),
    ]
    .into_iter()
    .filter(|params| acp_kind(params, false).is_none() || acp_kind(params, true).is_none())
    .collect();
    assert!(passed.is_empty(), "{passed:#?}");
}
