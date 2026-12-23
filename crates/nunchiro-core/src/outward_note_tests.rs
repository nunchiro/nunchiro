//! A text that a command only writes into a local file is not a "Publish", in three exact forms; all near forms ask.
use super::{Kind, kind};

fn bash(command: &str) -> Option<Kind> {
    kind("Bash", &serde_json::json!({ "command": command }))
}

/// `sh -c` with `script` in single quotes, as an agent writes it, then `args` as they stand.
fn shell_c(shell: &str, script: &str, args: &str) -> String {
    format!("{shell} -c '{}'{args}", script.replace('\'', r"'\''"))
}

#[test]
fn a_note_written_through_shell_c_or_after_noclobber_is_not_a_publish() {
    let note = "cat >> \"$0\" <<'LEADEOF'\n\n- **Note:** the guard asked for a yes to \"Publish\". It didn't run.\nLEADEOF\n";
    let notes = [
        shell_c("sh", note, " '/work/notes/decisions.md'"),
        shell_c("bash", note, " /work/notes/decisions.md"),
        shell_c("zsh", "cat <<'EOF' > \"$0\"\nnpm publish\nEOF", " notes.md"),
        "set -C\ncat > /work/notes/page.md <<'END_BOX_DESIGN'\n# A page that holds the words publish, visibility and release create\nEND_BOX_DESIGN".into(),
        "set -o noclobber\nset -C\ncat > notes.md <<'EOF'\nnpm publish\nEOF\n".into(),
    ];
    let asked: Vec<_> = notes.iter().filter(|c| bash(c).is_some()).collect();
    assert!(
        asked.is_empty(),
        "false positives on local notes: {asked:#?}"
    );
}

#[test]
fn a_command_near_the_shell_c_and_noclobber_note_forms_still_asks() {
    let note = "cat > \"$0\" <<'EOF'\nnpm publish\nEOF";
    let mut bad: Vec<String> = [
        // A second command before, after, inside or behind the cat.
        "npm publish; cat > \"$0\" <<'EOF'\nx\nEOF",
        "npm publish\ncat > \"$0\" <<'EOF'\nx\nEOF",
        "cat > \"$0\" <<'EOF'; npm publish\nx\nEOF",
        "cat > \"$0\" <<'EOF' && gh release create v1\nx\nEOF",
        "cat > \"$0\" <<'EOF' | sh\nnpm publish\nEOF",
        "cat > \"$0\" <<'EOF' & npm publish\nx\nEOF",
        "cat > \"$0\" <<'EOF'\nx\nEOF\nnpm publish",
        "cat > \"$0\" <<'EOF'\nx\nEOF\ngh release create v1\n",
        "cat > \"$0\" <<'EOF' <<'B'\nx\nEOF\nnpm publish\nB",
        "cat > \"$0\" <<'EOF'\nx\nEOF\nsh <<'B'\nnpm publish\nB",
        // A closing word that comes early, or that is not one.
        "cat > \"$0\" <<'EOF'\nx\nEOF\nnpm publish\nEOF",
        "cat > \"$0\" <<'EOF'\nnpm publish\nEOF ",
        "cat > \"$0\" <<'EOF'\nnpm publish\n EOF",
        "cat > \"$0\" <<'EOF'\nx\nEOF\r\nnpm publish\nEOF",
        "cat > \"$0\" <<'EOF'\r\nnpm publish\r\nEOF\r\n",
        "cat > \"$0\" <<'EOF'\nnpm publish",
        // Another target than exactly "$0", or another place for it.
        "cat > \"$1\" <<'EOF'\nnpm publish\nEOF",
        "cat > $0 <<'EOF'\nnpm publish\nEOF",
        "cat > \"$0\".sh <<'EOF'\nnpm publish\nEOF",
        "cat > x\"$0\" <<'EOF'\nnpm publish\nEOF",
        "cat > /work/a.md <<'EOF'\nnpm publish\nEOF",
        "cat > \"$0\" <<'\"$0\"'\nnpm publish\nnotes.md",
        "\"$0\" > a.md <<'EOF'\nnpm publish\nEOF",
        "cat \"$0\" > a.md\nnpm publish\nEOF",
        // An unquoted heredoc, or another program that reads it.
        "cat > \"$0\" <<EOF\n$(npm publish)\nEOF",
        "cat > \"$0\" <<-'EOF'\nx\n\tEOF\nnpm publish\nEOF",
        "tee \"$0\" <<'EOF'\nnpm publish\nEOF",
        "sh <<'EOF'\nnpm publish\nEOF",
        "python3 - <<'EOF'\nnpm publish\nEOF",
        "set -C\ncat > \"$0\" <<'EOF'\nnpm publish\nEOF",
    ]
    .iter()
    .map(|script| shell_c("sh", script, " notes.md"))
    .collect();
    bad.push(shell_c(
        "sh",
        &shell_c("sh", note, " notes.md"),
        " notes.md",
    ));
    bad.push(shell_c(
        "sh",
        "cat \"$0\" > a.md\nnpm publish\nEOF",
        " <<'EOF'",
    ));
    bad.push(shell_c(
        "sh",
        "\"$0\" <<'EOF' > a.md\nnpm publish\nEOF",
        " cat",
    ));
    for args in [
        "",
        " ",
        " a.md b.md",
        " 'a.md' 'b.md'",
        " 'a.md'b",
        " 'my notes.md'",
        " \"a.md\"",
        " $HOME/a.md",
        " a.md; npm publish",
        " a.md && npm publish",
        " a.md | sh",
        " a.md\nnpm publish",
        " a.md > b.md",
        " -x",
        " '-x'",
        " /dev/stdout",
        " '/dev/fd/1'",
        " .git/hooks/pre-commit",
        " '/work/x/../.git/hooks/pre-push'",
    ] {
        bad.push(shell_c("sh", note, args));
    }
    for shell in [
        "sh -i", "sh -l", "sh -e", "env sh", "sudo sh", "A=b sh", "/bin/sh", "fish", "sh  ",
    ] {
        bad.push(shell_c(shell, note, " notes.md"));
    }
    let quoted = shell_c("sh", note, " notes.md");
    bad.push(quoted.replacen("-c", "-ic", 1));
    bad.push(quoted.replacen("-c", "-lc", 1));
    bad.push(format!("set -C\n{quoted}"));
    bad.push(format!("npm publish; {quoted}"));
    bad.push("sh -c \"cat > '$0' <<'EOF'\nnpm publish\nEOF\" notes.md".into());
    for before in [
        "set -C; npm publish\n",
        "set -C\nnpm publish\n",
        "set -C && npm publish\n",
        "set -C \\\n",
        "set -C; ",
        "set -x\n",
        "set -- a b\n",
        "set +C\n",
        "set -Cx\n",
        " set -C\n",
        "set -C\r\n",
        "set -o noclobber -x\n",
        "set -o allexport\n",
        "A=b\n",
    ] {
        bad.push(format!("{before}cat > notes.md <<'EOF'\nnpm publish\nEOF"));
    }
    bad.push("set -C\ncat > notes.md <<'EOF'\nx\nEOF\nnpm publish".into());
    bad.push("set -C\nsh <<'EOF'\nnpm publish\nEOF".into());
    for cmd in bad {
        assert_eq!(bash(&cmd), Some(Kind::Publish), "must still ask: {cmd}");
    }
}

#[test]
fn the_new_note_forms_pass_exactly_what_the_plain_cat_passes() {
    let bodies = [
        "npm publish\nEOF",
        "npm publish\nEOF\n\n",
        "it's a 'gh release create' \\ \"$0\" $(npm publish)\nEOF",
        "'\\'' npm publish '\nEOF",
        "x\nEOF\nnpm publish",
        "x\nEOF\nnpm publish\nEOF",
        "npm publish\nEOF ",
        "npm publish\n\tEOF",
        "npm publish\r\nEOF\r\n",
        "x\nEOF\r\nnpm publish\nEOF",
        "npm publish",
        "",
    ];
    let targets = [
        "notes.md",
        "/work/notes/a-b_c@1+2.md",
        "../notes.md",
        "cat",
        "EOF",
        "-x",
        "/dev/stdout",
        "/DEV/fd/1",
        ".git/hooks/pre-commit",
        "/work/x/../.GIT/hooks/pre-push",
        "my notes.md",
        "~/notes.md",
        "$HOME/notes.md",
        "a;b",
        "a*",
        ">",
        "<<EOF",
        "",
    ];
    let (mut passed, mut asked) = (0, 0);
    for body in bodies {
        for target in targets {
            // The last line keeps a publisher word in every command, so a refused form is seen as an ask.
            let word = if body.contains("publish") {
                ""
            } else {
                "\nnpm publish"
            };
            let plain = format!("cat > {target} <<'EOF'\n{body}{word}");
            let script = format!("cat > \"$0\" <<'EOF'\n{body}{word}");
            let want = bash(&plain);
            for new in [
                shell_c("sh", &script, &format!(" {target}")),
                shell_c("sh", &script, &format!(" '{target}'")),
                format!("set -C\n{plain}"),
            ] {
                assert_eq!(bash(&new), want, "plain: {plain}\nnew: {new}");
            }
            if want.is_none() {
                passed += 1;
            } else {
                asked += 1;
            }
        }
    }
    assert!(passed > 0 && asked > 0, "passed {passed}, asked {asked}");
}
