//! Program text for an interpreter marks a shell command; a script file, a module or a search for a name does not.
use super::super::memory::Source;
use super::{outside_of, outside_of_argv, program_text};

thread_local! {
    /// The work of the program text scan on this thread: characters and words that it took.
    pub(super) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const TEXT: &[&str] = &[
    "python3 -c 'x'",
    "python3 -cx",
    "perl -pi -e 's/a/b/' f",
    "node -p 1",
    "python3 - <<'PY'\nprint(1)\nPY",
    "cat x | python3",
    "cat x | sudo -Hu bob python3",
    "find . -exec python3 -c 'x' {} \\;",
    "ls | xargs -I{} python3 -W ignore -c 'x' {} 2>&1",
    "ssh h python3 - <<'PY'\nx\nPY",
    "V=\"$(cat a | python3 -c 'x')\"",
    "PYTHONPATH=$(pwd)/src python3 -c 'x'",
    "bash -euo pipefail -c \"python3 -c 'x'\"",
    "uv run python - <<'PY'\nx\nPY",
    "cat x.py | python3 2>&1",
    "cat x.py | python3 > out",
    "python3 2>/dev/null <<'PY'\nx\nPY",
    "node -r dotenv/config -e 'x'",
    "node --import ./a.mjs -e 'x'",
    "ruby -I ./lib -e 'x'",
    "python3 \\\n -c 'x'",
    "cat x |\n python3",
    "cat x | FOO=1 python3",
    "cat x | uv run python",
    "cat x | docker exec -i c python3",
    "python3 -Ximporttime -c 'x'",
    "python3 -Wmodule -c 'x'",
    "<<'PY' python3\nx\nPY",
    "cmd |& python3",
    "grep -f <(python3 -c 'x') f",
    "ls | xargs perl -pi -e 's/a/b/'",
    "find . -exec python3 - {} +",
    "node --import 'data:text/javascript,x' a.js",
    "node --max-old-space-size=4096 -e 'x'",
    "python3 <<< 'print(1)'",
    "sudo -E python3 -c x",
    "(cd a && python3 -c 'x')",
    "/usr/bin/env python3 -c x",
    "osascript -l JavaScript -e 'x'",
    "python3.12 -Bc 'x'",
    "V=`python3 -c x`",
    "cat x.py|python3",
];

const NO_TEXT: &[&str] = &[
    "python3 x.py -c conf",
    "python3 -W ignore x.py",
    "python3 -m pytest -c x.ini",
    "python3 \"$FILE\"",
    "python3 \"file.py\" > out",
    "ruby -I lib a.rb",
    "python3 -V",
    "node --version || true",
    "node --test | tail -5",
    "ps aux | grep python3",
    "which python3",
    "grep -e node -e deno a.txt",
    "rg -e node -e deno | head",
    "cd d && rg -e node -e deno",
    "git ls-files | xargs grep -l python3",
    "find ~/.nvm -name node -type f",
    "find / -name python3 -exec ls {} \\;",
    "git log -S node -p",
    "git log --grep=node -p",
    "docker run --name node -p 3000:3000 img",
    "python3 -Wignore::DeprecationWarning app.py",
    "perl -Mfeature script.pl",
    "ruby -I./spec app.rb",
    "ps aux | grep -E \"node|python\"",
    "grep -rnE \"python3|node\" --include='*.sh' .",
    "grep -rn \"python3 -c\" docs | head",
    "pip install python-dotenv -c c.txt",
    "python3 x.py < in.txt",
    "cat a | python3 x.py",
    "node --enable-source-maps app.js | head",
    "python3 -um pytest",
    "git commit -m 'use python3 -c here'",
    "git log --grep \"a|node\"",
    // As a shell reads them: only 0 to 9 name a descriptor, and a control character does not split words.
    "cat x | python3 ²> out",
    "cat x |\u{1f}python3",
];

fn mark(command: &str) -> Option<Source> {
    outside_of("Bash", &serde_json::json!({ "command": command }))
}

#[test]
fn program_text_for_an_interpreter_marks_and_other_calls_do_not() {
    let wrong = |commands: &[&'static str], want: Option<Source>| -> Vec<&'static str> {
        let wrong = commands.iter().copied().filter(|c| mark(c) != want);
        wrong.collect()
    };
    let missed = wrong(TEXT, Some(Source::Web));
    let marked = wrong(NO_TEXT, None);
    assert!(
        missed.is_empty() && marked.is_empty(),
        "{} of {} not marked: {missed:#?}\n{} of {} marked: {marked:#?}",
        missed.len(),
        TEXT.len(),
        marked.len(),
        NO_TEXT.len()
    );
}

/// An argument list has no shell quoting; the scan reads it joined with spaces.
#[test]
fn program_text_in_an_argument_list_marks() {
    let mark = |argv: &[&str]| {
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        outside_of_argv(&argv, false)
    };
    assert_eq!(mark(&["python3", "-c", "print(1)"]), Some(Source::Web));
    assert_eq!(mark(&["python3", "x.py", "-c", "conf"]), None);
}

/// Each character and each word is taken once, so the work grows with the length only.
#[test]
fn the_program_text_scan_does_linear_work_on_long_input() {
    for piece in [
        "a ",
        "node ",
        "node -r ",
        "python3 x.py; ",
        "python3 -Wa ",
        "grep node | ",
        "|\n",
        "a|",
        "> ",
        "$(",
        "=",
    ] {
        let command = piece.repeat(200_000 / piece.len());
        STEPS.set(0);
        assert!(!program_text::marks(&command), "{piece:?}");
        let steps = STEPS.get();
        assert!(
            (command.len()..=2 * command.len()).contains(&steps),
            "{piece:?}: {steps} steps for {} characters",
            command.len()
        );
    }
}

/// The byte limit of the other scans does not cut this one.
#[test]
fn program_text_behind_a_long_command_marks() {
    let command = format!("echo {}; python3 -c x", "a".repeat(100_000));
    assert_eq!(mark(&command), Some(Source::Web));
}
