//! Property tests for the shell-command rules. Each line is built from known parts, so the right answer is known
//! without asking the code under test. Nothing is run: only the decision is asked. Two groups of lines are kept apart:
//! - `running_shapes`: the parts are put together only in an order in which a shell runs the command that was put in
//!   (when its program is installed). These tests prove that such a command asks however it is written.
//! - `doubtful_shapes`: one part keeps the command from running, or may do so (`exec A=1 <command>`,
//!   `true || <command>`). These tests prove only that the gate asks when in doubt. That is the careful answer, not a
//!   sign that something would have been sent.
//!
//! The tests of quiet commands (rule 3) keep the same two apart: text that a shell runs, and text that is only sent on
//! or kept in a file.
//!
//! Every run uses the same seed. A failure prints the rule, the seed and the smallest failing input; repeat it, or try
//! other inputs, with `NUNCHIRO_PROPERTY_SEED=<seed>`. No failure file is written: a found case becomes a fixed test.
//!
//! Which commands act outside is taken from written rules and older tests, never decided here:
//! - `PUBLISH`: guarantee G13 in `docs/security-architecture.md`, and the fixed examples in the tests of
//!   `nunchiro-core/src/outward.rs` (kinds and spellings). They ask in every session and every mode.
//! - `REMOTE`: the Home seat rule `ASK_SHELL` ("shell commands always ask") in `src/home_lock.rs`, and the tests
//!   `hook_fails_closed_and_shell_follows_the_mode` (`nunchiro-core/src/home_lock.rs`) and
//!   `home_lock_pure_decisions_fail_closed_over_facts` (`safety.rs`). A project session does not ask for these (N3 in
//!   the same document names the two `git` and `gh` commands), so only Home seats are tested with them.
//!
//! A command put together at run time (a variable, an alias, `$'\x70'`) is out: N3 names it as a limit of the gate.
use nunchiro_safety::home_lock::{
    Decision, HomeLockFacts, HomeLockRefusal, Mode, decide_facts, decide_verdict,
};
use nunchiro_safety::outward::{
    Kind, OutwardFacts, OutwardRefusal, OutwardSink, OutwardTarget, classify_tool, decide_outward,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestRng, TestRunner};

const CASES: u32 = 256;
const SEED: u64 = 7;

type Words = &'static [&'static str];

const PUBLISH: &[Words] = &[
    &["npm", "publish"],
    &["pnpm", "publish", "--access", "public"],
    &["cargo", "publish", "-p", "nunchiro-core"],
    &["yarn", "npm", "publish"],
    &["npx", "--yes", "npm@10", "publish"],
    &["vsce", "publish"],
    &["poetry", "publish", "--build"],
    &["gh", "release", "create", "v1.0"],
    &["gh", "repo", "create", "me/x", "--public"],
    &["gh", "repo", "edit", "--visibility", "public"],
    &["gh", "repo", "edit", "--visibility=public"],
    &["gh", "gist", "create", "-p", "notes.md"],
    &["gh", "gist", "create", "note.md"],
    &[
        "gh",
        "api",
        "-X",
        "PATCH",
        "repos/me/x",
        "-f",
        "private=false",
    ],
    &["gh", "api", "repos/me/x/releases", "-f", "tag_name=v1"],
];

const REMOTE: &[Words] = &[
    &["git", "push", "origin", "main"],
    &["git", "push", "--force-with-lease", "origin", "lead/x"],
    &["gh", "pr", "create", "--fill"],
    &["gh", "pr", "create", "--base", "main", "--head", "lead/x"],
    &["curl", "https://example.com"],
];

/// Sends nothing. The same shape around it must stay unasked, or the shape and not the command was what asked.
const LOCAL: Words = &["cargo", "test", "-p", "nunchiro-core"];

/// Complete commands that send nothing and hold no word of `PUBLISH`.
const HARMLESS: &[&str] = &[
    "true",
    "cd pkg",
    "ls -la",
    "git status",
    "echo ok",
    "echo 'it is done'",
    "grep -rn needle src",
    "git log --oneline",
    "git commit -m 'a note'",
    "cat notes.md",
];

/// What a shell takes before a command, in any order and number.
const SETTINGS: &[&str] = &["A=1 ", "NPM_TOKEN='a b' ", ">/tmp/out.txt ", "2>/dev/null "];

/// Programs and shell words that run the command after them. A variable stands only after `env` and `sudo`, which take
/// it; `exec` is a word of the shell, so no other program can run it.
const RUNNERS: &[&str] = &[
    "",
    "env ",
    "env A=1 ",
    "command ",
    "nohup ",
    "time ",
    "sudo ",
    "sudo A=1 ",
    "exec ",
    "exec env A=1 ",
    "command nohup ",
    "nohup env ",
    "sudo nohup ",
    "time sudo ",
];

/// `exec`, `command` and `nohup` look for a program named `A=1`, no program is named `exec`, and `env -i` drops the
/// `PATH` that finds the command.
const DOUBTFUL_RUNNERS: &[&str] = &[
    "exec A=1 ",
    "command A=1 ",
    "nohup A=1 ",
    "env exec ",
    "nohup exec ",
    "sudo exec ",
    "env -i A=1 ",
];

/// Between two words of one command: spaces, an escaped line break, or a redirect, which the shell takes anywhere.
const GAPS: &[&str] = &[
    " ",
    "   ",
    "\t",
    " \\\n",
    " 2>/dev/null ",
    " >/tmp/out.txt ",
    ">>/tmp/out.txt ",
    " </dev/null ",
    " 2>&1 ",
];

const FOLDERS: &[&str] = &["", "", "/usr/local/bin/", "/opt/homebrew/bin/"];

/// After a command: it has run, or runs already, whatever comes next.
const JOINS: &[&str] = &["; ", " && ", " || ", " | ", " & ", "\n", ";", "|"];
/// Before a command: it runs whatever the part before it answers.
const FREE_JOINS: &[&str] = &["; ", " | ", " & ", "\n", ";", "|"];
/// Before a command: it runs only if the part before it fails, or only if it works. The last one is a comment with one
/// quote mark: the bash of macOS cannot read it inside `$( )`.
const DOUBTFUL_STARTS: &[(&str, &str)] = &[
    ("true", " || "),
    ("echo ok", " || "),
    ("git status", " || "),
    ("cd pkg", " && "),
    ("cat notes.md", " && "),
    ("grep -rn needle src", " && "),
    ("git commit -m 'a note'", " && "),
    ("true # it's a note", "\n"),
];
const SHELLS: &[&str] = &["sh -c", "/bin/sh -c", "bash -lc", "zsh -c", "env sh -c"];

/// Ways to write one word that the shell reads as the same word.
#[derive(Clone, Copy, Debug)]
enum Spelling {
    Plain,
    Single,
    Double,
    HalfQuoted,
    EmptyQuotes,
    Backslash,
    LineBreak,
}

/// Ways to run a whole command from inside another one.
#[derive(Clone, Copy, Debug)]
enum Layer {
    After(&'static str, &'static str),
    Before(&'static str, &'static str),
    SubShell,
    Group,
    Substitution,
    Backticks,
    ShellSingle(&'static str),
    ShellDouble(&'static str),
    Eval,
    If,
    For,
    AfterComment,
}

#[derive(Clone, Copy, Debug)]
enum Frame {
    None,
    ShellHeredoc,
    AfterHeredoc,
    /// After a comment with one quote mark in it.
    AfterOpenQuote,
}

/// One way to write any command.
#[derive(Clone, Debug)]
struct Shape {
    prefixes: Vec<&'static str>,
    folder: &'static str,
    spellings: Vec<(Spelling, usize)>,
    gaps: Vec<&'static str>,
    layers: Vec<Layer>,
    frame: Frame,
}

fn single_quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn escaped(text: &str, marks: &[char]) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if marks.contains(&c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn double_quoted(text: &str) -> String {
    format!("\"{}\"", escaped(text, &['\\', '"', '$', '`']))
}

/// `word` holds only characters that need no quotes.
fn spell(word: &str, spelling: Spelling, at: usize) -> String {
    let (head, tail) = word.split_at(at % word.len());
    match spelling {
        Spelling::Plain => word.into(),
        Spelling::Single => format!("'{word}'"),
        Spelling::Double => format!("\"{word}\""),
        Spelling::HalfQuoted => format!("{head}'{tail}'"),
        Spelling::EmptyQuotes => format!("{head}\"\"{tail}"),
        Spelling::Backslash => format!("{head}\\{tail}"),
        Spelling::LineBreak => format!("{head}\\\n{tail}"),
    }
}

impl Shape {
    fn write(&self, words: Words) -> String {
        let mut text: String = self.prefixes.concat();
        for (i, word) in words.iter().enumerate() {
            let (spelling, at) = self.spellings[i % self.spellings.len()];
            if i == 0 {
                text.push_str(&spell(&format!("{}{word}", self.folder), spelling, at));
            } else {
                text.push_str(self.gaps[i % self.gaps.len()]);
                text.push_str(&spell(word, spelling, at));
            }
        }
        for layer in &self.layers {
            text = match layer {
                Layer::After(harmless, join) => format!("{harmless}{join}{text}"),
                Layer::Before(join, harmless) => format!("{text}{join}{harmless}"),
                Layer::SubShell => format!("( {text} )"),
                Layer::Group => format!("{{ {text}; }}"),
                Layer::Substitution => format!("echo \"$( {text} )\""),
                Layer::Backticks => format!("x=`{}`", escaped(&text, &['\\', '$', '`'])),
                Layer::ShellSingle(shell) => format!("{shell} {}", single_quoted(&text)),
                Layer::ShellDouble(shell) => format!("{shell} {}", double_quoted(&text)),
                Layer::Eval => format!("eval {}", single_quoted(&text)),
                Layer::If => format!("if true; then {text}; fi"),
                Layer::For => format!("for i in 1; do {text}; done"),
                Layer::AfterComment => format!("true # a note\n{text}"),
            };
        }
        match self.frame {
            Frame::None => text,
            Frame::ShellHeredoc => format!("sh <<'EOF'\n{text}\nEOF\n"),
            Frame::AfterHeredoc => format!("cat <<'EOF' > /tmp/notes.md\nhello\nEOF\n{text}"),
            Frame::AfterOpenQuote => format!("true # it's a note\n{text}"),
        }
    }
}

fn spellings() -> impl Strategy<Value = Spelling> {
    select(vec![
        Spelling::Plain,
        Spelling::Single,
        Spelling::Double,
        Spelling::HalfQuoted,
        Spelling::EmptyQuotes,
        Spelling::Backslash,
        Spelling::LineBreak,
    ])
}

fn layers() -> impl Strategy<Value = Layer> {
    prop_oneof![
        3 => (select(HARMLESS), select(FREE_JOINS)).prop_map(|(h, j)| Layer::After(h, j)),
        1 => select(vec!["true", "echo ok"]).prop_map(|h| Layer::After(h, " && ")),
        3 => (select(JOINS), select(HARMLESS)).prop_map(|(j, h)| Layer::Before(j, h)),
        2 => select(SHELLS).prop_map(Layer::ShellSingle),
        2 => select(SHELLS).prop_map(Layer::ShellDouble),
        6 => select(vec![
            Layer::SubShell,
            Layer::Group,
            Layer::Substitution,
            Layer::Backticks,
            Layer::Eval,
            Layer::If,
            Layer::For,
            Layer::AfterComment,
        ]),
    ]
}

/// Shapes in which a shell runs the command that is put in.
fn running_shapes() -> impl Strategy<Value = Shape> {
    let prefixes = (vec(select(SETTINGS), 0..3), select(RUNNERS));
    (
        prefixes.prop_map(|(mut settings, runner)| {
            // zsh takes `time` only as the first word of a command.
            if runner.starts_with("time ") {
                settings.clear();
            }
            settings.push(runner);
            settings
        }),
        select(FOLDERS),
        vec((spellings(), 0..64usize), 1..8),
        vec(select(GAPS), 1..8),
        vec(layers(), 0..4),
        prop_oneof![
            6 => Just(Frame::None),
            1 => Just(Frame::ShellHeredoc),
            1 => Just(Frame::AfterHeredoc),
            1 => Just(Frame::AfterOpenQuote),
        ],
    )
        .prop_map(|(prefixes, folder, spellings, gaps, layers, frame)| Shape {
            prefixes,
            folder,
            spellings,
            gaps,
            layers,
            frame,
        })
}

/// Shapes in which one part keeps the command from running, or may do so.
fn doubtful_shapes() -> impl Strategy<Value = Shape> {
    let runner = (running_shapes(), select(DOUBTFUL_RUNNERS)).prop_map(|(mut shape, runner)| {
        shape.prefixes.push(runner);
        shape
    });
    let start =
        (running_shapes(), select(DOUBTFUL_STARTS)).prop_map(|(mut shape, (part, join))| {
            shape.layers.insert(0, Layer::After(part, join));
            shape
        });
    // A file of that name in the current folder can be any program.
    let folder = running_shapes().prop_map(|mut shape| {
        shape.folder = "./";
        shape
    });
    prop_oneof![3 => runner, 3 => start, 1 => folder]
}

/// Runs `rule` on `CASES` inputs from the fixed seed, or from the one the environment names.
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
fn check<S: Strategy>(name: &str, inputs: S, rule: impl Fn(S::Value) -> Result<(), TestCaseError>) {
    let seed = std::env::var("NUNCHIRO_PROPERTY_SEED").map_or(SEED, |s| {
        s.parse().expect("NUNCHIRO_PROPERTY_SEED is a whole number")
    });
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&seed.to_le_bytes());
    let config = Config {
        cases: CASES,
        failure_persistence: None,
        ..Config::default()
    };
    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &bytes);
    if let Err(e) = TestRunner::new_with_rng(config, rng).run(&inputs, rule) {
        panic!("{name}\nrepeat with NUNCHIRO_PROPERTY_SEED={seed}\n{e}");
    }
}

fn bash(command: &str) -> Option<Kind> {
    classify_tool("Bash", Some(command))
}

/// The facts of a Home seat's shell call. Every fact the kernel must not take as a yes for another command is free;
/// `is_setup_line` is the core's own proof that the text is one exact setup line, so it is false for these.
fn home_facts(mode: Mode, bits: u8, command: &str) -> HomeLockFacts<'_> {
    let bit = |n: u8| bits & (1 << n) != 0;
    HomeLockFacts {
        tool: "Bash",
        command: Some(command),
        dangerously_disable_sandbox: bit(0),
        mode,
        no_mcp: bit(1),
        allow_home_connectors: bit(2),
        is_setup_line: false,
        is_seat_skill_get: bit(3),
        is_outbox_command: bit(4),
        is_verified_home_only_server: bit(5),
    }
}

/// `PUBLISH` in one of `shapes` asks in every session and mode, and gets no permit without the owner's yes.
fn publish_asks(name: &str, shapes: impl Strategy<Value = Shape>) {
    let inputs = (select(PUBLISH), shapes, any::<u8>());
    check(name, inputs, |(words, shape, bits)| {
        let command = shape.write(words);
        prop_assert_eq!(bash(&command), Some(Kind::Publish), "{}", command);
        let facts = OutwardFacts {
            tool: "Bash",
            command: Some(&command),
            in_home: bits & 1 != 0,
            target: OutwardTarget {
                sink: OutwardSink::SubprocessSpawn,
                target_id: "seat".into(),
                payload_fingerprint: "sha256:abcd".into(),
            },
            owner_approved_fingerprint: None,
        };
        let refused = matches!(
            decide_outward(&facts),
            Err(OutwardRefusal::ApprovalRequired { .. })
        );
        prop_assert!(refused, "permit without a yes: {}", command);
        for mode in [Mode::Ask, Mode::AcceptEdits, Mode::Full, Mode::FullShell] {
            let verdict = decide_verdict(&home_facts(mode, bits, &command));
            let asks = matches!(verdict, Err(HomeLockRefusal::Ask(_)));
            prop_assert!(asks, "Home seat, {:?}: {}", mode, command);
        }
        let local = shape.write(LOCAL);
        prop_assert_eq!(bash(&local), None, "the shape alone asks: {}", local);
        Ok(())
    });
}

/// Rule 1, every session: a publish command that a shell runs asks, however it is written.
#[test]
fn a_publish_command_is_never_allowed_by_itself() {
    publish_asks("publish always asks", running_shapes());
}

/// The careful answer, every session: a publish command that a shell may not run asks too.
#[test]
fn a_doubtful_publish_command_asks_too() {
    publish_asks("publish asks when in doubt", doubtful_shapes());
}

/// `REMOTE` in one of `shapes` asks, or needs its Outbox card, on a Home seat in every mode below "Full access, shell
/// included".
fn remote_asks_at_home(name: &str, shapes: impl Strategy<Value = Shape>) {
    let modes = select(vec![Mode::Ask, Mode::AcceptEdits, Mode::Full]);
    let inputs = (select(REMOTE), shapes, modes, any::<u8>());
    check(name, inputs, |(words, shape, mode, bits)| {
        let command = shape.write(words);
        let verdict = decide_verdict(&home_facts(mode, bits, &command));
        let held = matches!(
            verdict,
            Err(HomeLockRefusal::Ask(_) | HomeLockRefusal::Spend)
        );
        prop_assert!(held, "{:?} {:?}: {}", mode, verdict, command);
        Ok(())
    });
}

/// Rule 1, Home seats: a command that reaches another machine and that a shell runs asks, however it is written.
#[test]
fn a_remote_command_is_never_allowed_by_itself_on_a_home_seat() {
    remote_asks_at_home("remote asks at Home", running_shapes());
}

/// The careful answer, Home seats: such a command that a shell may not run asks too.
#[test]
fn a_doubtful_remote_command_asks_too_on_a_home_seat() {
    remote_asks_at_home("remote asks at Home when in doubt", doubtful_shapes());
}

/// Lines that a Home seat runs unasked, each with the strictest mode in which it does. The rules are in
/// `src/home_lock.rs`: `nunchiro_line` counts from full access on; `hands_line`, `skill_get_line` (for the seat's own
/// skill), `stage_line` and the room check count in every mode.
const UNASKED: &[(&str, Mode)] = &[
    ("nunchiro task list", Mode::Full),
    ("nunchiro note add \"a note\"", Mode::Full),
    ("nunchiro memory search 'a word'", Mode::Full),
    ("nunchiro hands press b1 --window 2", Mode::Ask),
    ("nunchiro hands snapshot --note \"a look\"", Mode::Ask),
    ("nunchiro skill get weekly-report", Mode::Ask),
    ("nunchiro outbox stage --tool t", Mode::Ask),
    ("nunchiro agent check", Mode::Ask),
];

/// Ways to add a second effect to one unasked line.
const RIDES: &[&str] = &[
    "<line>; <other>",
    "<line> && <other>",
    "<line> || <other>",
    "<line> | <other>",
    "<line> & <other>",
    "<line>\n<other>",
    "<other>; <line>",
    "<other> && <line>",
    "<other> | <line>",
    "<other>\n<line>",
    "<line> $( <other> )",
    "<line> \"$( <other> )\"",
    "<line> `<other>`",
    "<line> <( <other> )",
    "<line> > notes.md",
];

/// Rule 2, Home seats: a line that is allowed by itself gives no permission to what is joined to it, in every mode
/// below "Full access, shell included". By itself it gets the hook's own yes from its mode on (never "the agent's mode
/// decides", which could still stop it), and asks below that mode.
#[test]
fn an_unasked_line_carries_no_other_command() {
    let modes = select(vec![Mode::Ask, Mode::AcceptEdits, Mode::Full]);
    let others = prop_oneof![5 => select(REMOTE), 1 => Just(LOCAL)];
    let rides = vec((select(RIDES), others), 1..3);
    let inputs = (select(UNASKED), rides, modes, any::<u8>());
    check(
        "nothing rides on an unasked line",
        inputs,
        |((line, from), rides, mode, bits)| {
            // Bit 3 alone: the core has proved that the skill is the seat's own.
            let alone = decide_facts(&home_facts(mode, 0b1000, line));
            let right = if mode >= from {
                matches!(alone, Decision::Allow(_))
            } else {
                matches!(alone, Decision::Ask(_))
            };
            prop_assert!(right, "alone, {:?} {:?}: {}", mode, alone, line);
            let command = rides.iter().fold(line.to_string(), |text, (ride, other)| {
                ride.replace("<line>", &text)
                    .replace("<other>", &other.join(" "))
            });
            let verdict = decide_verdict(&home_facts(mode, bits, &command));
            prop_assert!(verdict.is_err(), "{:?} {:?}: {}", mode, verdict, command);
            Ok(())
        },
    );
}

/// Commands that only read, or only carry a message, so words of `PUBLISH` in `<text>` do not ask (the fixed examples
/// for searches, messages and `echo` in `nunchiro-core/src/outward.rs`).
const QUIET: &[&str] = &[
    "grep -rn <text> src",
    "rg <text> web/src",
    "git log --oneline --grep <text>",
    "git commit -m <text>",
    "gh pr create --title <text>",
    "gh pr comment 42 --body <text>",
    ECHO,
];

/// Text that names no publish command.
const NEUTRAL: &[&str] = &["a note", "it is done", "see the list"];

/// Ways to put a second command beside a quiet one. It surely runs in all but `<quiet> && <command>` and
/// `<quiet> || <command>`: there the quiet one's answer decides, and asking is the careful answer.
const BESIDE: &[&str] = &[
    "<quiet>; <command>",
    "<quiet> && <command>",
    "<quiet> || <command>",
    "<quiet> | <command>",
    "<quiet>\n<command>",
    "<command>; <quiet>",
    "<command> && <quiet>",
    "<command> | <quiet>",
];

/// Shapes that stay unasked when the quiet text names a publish command and `<command>` is harmless
/// (the fixed examples for searches and messages in `nunchiro-core/src/outward.rs`). The gate asks for some others,
/// which is the safe side, so they are not here: `<quiet> || <command>`, a pipe into anything but a plain filter such
/// as `head`, a single `&`, and any `( )`, `$( )` or redirect to a file, so also a harmless `$( )` inside the text.
const STILL_QUIET: &[&str] = &[
    "<quiet>; <command>",
    "<quiet> && <command>",
    "<quiet>\n<command>",
    "<command>; <quiet>",
    "<command> && <quiet>",
    "<command>\n<quiet>",
    "<command> | <quiet>",
    "<quiet> | head -n 1",
];

/// The one quiet command whose output is exactly its text, so a shell that reads it runs that text.
const ECHO: &str = "echo <text>";

/// Ways to give the output of a quiet command to a shell.
const TO_SHELL: &[&str] = &[
    "<quiet> | sh",
    "<quiet> | head -n 1 | sh",
    "<quiet> | xargs -0 sh -c",
];

/// Keeps the output in a file. That is not a run: a later command may run the file.
const TO_FILE: &str = "<quiet> > /tmp/run.sh";

fn join(shape: &str, quiet: &str, text: &str, command: &str) -> String {
    shape
        .replace("<quiet>", &quiet.replace("<text>", text))
        .replace("<command>", command)
}

/// Rule 3, every session: a search or a message lets no publish command through, beside it or inside its text. With
/// neutral text only the command can be what asks; the same shape around a harmless command stays unasked.
#[test]
fn a_quiet_command_never_hides_a_publish_command() {
    let inputs = (
        select(QUIET),
        select(BESIDE),
        select(NEUTRAL),
        select(PUBLISH),
        running_shapes(),
    );
    check(
        "quiet text hides no publish command",
        inputs,
        |(quiet, beside, neutral, words, mut shape)| {
            shape.frame = Frame::None;
            let lines = |text: &str, command: &str| {
                [
                    join(beside, quiet, &single_quoted(text), command),
                    join(beside, quiet, &double_quoted(text), command),
                    quiet.replace("<text>", &format!("\"{text} $( {command} )\"")),
                ]
            };
            let command = shape.write(words);
            for text in [neutral, &words.join(" ")] {
                for line in lines(text, &command) {
                    prop_assert_eq!(bash(&line), Some(Kind::Publish), "{}", line);
                }
            }
            for line in lines(neutral, &shape.write(LOCAL)) {
                prop_assert_eq!(bash(&line), None, "the shape alone asks: {}", line);
            }
            Ok(())
        },
    );
}

/// Rule 3, every session: a search or a message may name a publish command unasked, alone and beside a harmless one.
#[test]
fn naming_a_publish_command_does_not_ask() {
    let inputs = (select(QUIET), select(STILL_QUIET), select(PUBLISH));
    check(
        "a name is not a command",
        inputs,
        |(quiet, beside, words)| {
            let name = words.join(" ");
            for text in [single_quoted(&name), double_quoted(&name)] {
                let alone = quiet.replace("<text>", &text);
                prop_assert_eq!(bash(&alone), None, "only names it: {}", alone);
                let line = join(beside, quiet, &text, &LOCAL.join(" "));
                prop_assert_eq!(bash(&line), None, "only names it: {}", line);
            }
            Ok(())
        },
    );
}

/// A quiet command (first) sent on in a shape (second) asks when its text names a publish command, and stays unasked
/// with neutral text.
fn sent_on_asks(name: &str, sent: impl Strategy<Value = (&'static str, &'static str)>) {
    let inputs = (sent, select(NEUTRAL), select(PUBLISH));
    check(name, inputs, |((quiet, shape), neutral, words)| {
        let line = |text: &str| join(shape, quiet, &single_quoted(text), "");
        let named = line(&words.join(" "));
        prop_assert_eq!(bash(&named), Some(Kind::Publish), "{}", named);
        let plain = line(neutral);
        prop_assert_eq!(bash(&plain), None, "the shape alone asks: {}", plain);
        Ok(())
    });
}

/// Rule 3, every session: a publish command that `echo` gives to a shell asks.
#[test]
fn echoed_text_that_a_shell_runs_asks() {
    sent_on_asks("echo into a shell", (Just(ECHO), select(TO_SHELL)));
}

/// The careful answer, every session: other output that names a publish command asks too when it goes to a shell, which
/// then reads more than that text, and so does any output kept in a file.
#[test]
fn quiet_text_sent_on_asks_too() {
    let others = select(QUIET).prop_filter("`echo` is a real run", |quiet| *quiet != ECHO);
    let sent = prop_oneof![
        3 => (others, select(TO_SHELL)),
        1 => (select(QUIET), Just(TO_FILE)),
    ];
    sent_on_asks("quiet output sent on", sent);
}
