//! Typed texts of Claude through real starts. The table shows the mode in which each one begins.
use super::*;
use crate::api::PermissionChoice::AcceptEdits;

const SKIP: &str = "--dangerously-skip-permissions";
const ALLOW: &str = "--allow-dangerously-skip-permissions";
const MODE: &str = "--permission-mode";
const APPEND: &str = "--append-system-prompt";
const PLAN: &str = r#"{"permissions":{"defaultMode":"plan"}}"#;

/// Each text, and how it begins in the version before the rule for ended sessions: a letter for each place of the test
/// below, first with Claude's own mode Auto, then with Ask. `k` asks, `e` accept edits, `a` auto, `f` full access, `d` the
/// agent decides, `x` refused. A capital: Full access is in the cycle. A dot: not known.
const TEXTS: &[(&[&str], &str)] = &[
    (&[], "aaaaaaa kkkkkkk"),
    // One mode.
    (&[MODE, "manual"], "kkkkkkk kkkkkkk"),
    (&["--permission-mode=manual"], "kkkkkkk kkkkkkk"),
    (&[MODE, "acceptEdits"], "eeeeeee eeeeeee"),
    (&[MODE, "auto"], "aaaaaaa aaaaaaa"),
    (&[SKIP], "FxFaFFF FxFkFFF"),
    (&[ALLOW], "AxAaAAA KxKkKKK"),
    (&[MODE, "manual", ALLOW], "KxKKKKK KxKKKKK"),
    (&[MODE, "plan", ALLOW], "KxKKKKK KxKKKKK"),
    (&["--permission-mode=plan", ALLOW], "KxKKKKK KxKKKKK"),
    // Two modes that contradict each other.
    (&[MODE, "manual", MODE, "auto"], "aaaaaaa aaaaaaa"),
    (&[MODE, "plan", MODE, "auto"], "aaaaaaa aaaaaaa"),
    (&[MODE, "manual", MODE, "acceptEdits"], "eeeeeee eeeeeee"),
    (
        &[MODE, "manual", MODE, "bypassPermissions"],
        "fxfffff fxfffff",
    ),
    (&[MODE, "manual", SKIP], "FxFFFFF FxFFFFF"),
    (
        &[MODE, "bypassPermissions", MODE, "manual"],
        "kxkkkkk kxkkkkk",
    ),
    (
        &[MODE, "bypassPermissions", MODE, "auto"],
        "axaaaaa axaaaaa",
    ),
    (
        &[MODE, "bypassPermissions", MODE, "acceptEdits"],
        "exeeeee exeeeee",
    ),
    (&[SKIP, MODE, "auto"], "FxFFFFF FxFFFFF"),
    // A mode behind the value of an option.
    (&[APPEND, "--", MODE, "manual"], "kkkkkkk kkkkkkk"),
    (&[APPEND, "--", MODE, "manual", ALLOW], "KxKaKKK KxKkKKK"),
    (&[APPEND, "--", MODE, "auto"], "aaaaaaa aaaaaaa"),
    (
        &[
            "--name",
            " --permission-mode=auto",
            APPEND,
            "--",
            MODE,
            "manual",
            ALLOW,
        ],
        "KxKKKKK KxKKKKK",
    ),
    (
        &[
            MODE,
            "bypassPermissions",
            "--name",
            " --permission-mode=bypassPermissions",
            APPEND,
            "--",
            MODE,
            "manual",
        ],
        "kxkakkk kxkakkk",
    ),
    // A value or a prompt that reads like an option.
    (&["--name", SKIP], "axaaaaa kxkkkkk"),
    (&["--name", ALLOW], "axaaaaa kxkkkkk"),
    (&["--system-prompt", SKIP], "axaaaaa kxkkkkk"),
    (&[APPEND, ALLOW, "hello"], "axaaaaa kxkkkkk"),
    (&[" --permission-mode=auto"], "aaaaaaa kakkkkk"),
    (&["explain --permission-mode manual"], "aaaaaaa kkkkkkk"),
    (&["--", MODE, "manual"], "aaaaaaa kkkkkkk"),
    (&["fix it", "--", MODE, "plan"], "aaaaaaa kkkkkkk"),
    (&["-p", "--", "--permission-mode=plan"], "aaaaaaa kkkkkkk"),
    (
        &["--permission-mode=auto", "--", "--permission-mode=manual"],
        "aaaaaaa aaaaaaa",
    ),
    (
        &[
            APPEND,
            "--",
            "--name",
            "demo",
            "--",
            "--permission-mode=manual",
        ],
        "aaaaaaa kkkkkkk",
    ),
    // A conversation in the arguments, or a text that reads like one.
    (&["--continue"], "aaaaaaa kkkkkkk"),
    (&["--continue", "--", MODE, "manual"], "aaaaaaa kkkkkkk"),
    (&["--continue", "--", MODE, "auto"], "aaaaaaa kkkkkkk"),
    (&["--continue", "--", SKIP], "axaaaaa kxkkkkk"),
    (
        &["--continue", "fix it", "--", MODE, "plan"],
        "aaaaaaa kkkkkkk",
    ),
    (&["-c", "--", SKIP], "axaaaaa kxkkkkk"),
    (&[APPEND, "--", "--continue"], "aaaaaaa kkkkkkk"),
    (&["-n", "--", "--continue"], "aaaaaaa kkkkkkk"),
    (&["-n", "--continue"], "aaaaaaa kkkkkkk"),
    (&["--name", "x", "--continue"], "axaaaaa kxkkkkk"),
    (&["--debug", "--continue"], "axaaaaa kxkkkkk"),
    (&["-p", "--", "--continue"], "axaaaaa kxkkkkk"),
    (&["-p", "--", "attach"], "axaaaaa kxkkkkk"),
    (&[SKIP, "--", "--continue"], "FxFaFFF FxFkFFF"),
    (&[SKIP, "--", "attach"], "FxFaFFF FxFkFFF"),
    (&["-d", "--", "--continue"], "axaaaaa kxkkkkk"),
    (&["--add-dir", "attach"], "axaaaaa kxkkkkk"),
    (&["--mcp-config", "attach"], "axaaaaa kxkkkkk"),
    (&["--file", "attach"], "axaaaaa kxkkkkk"),
    (&["-n", "attach"], "axaaaaa kxkkkkk"),
    (&["-d", "attach"], "axaaaaa kxkkkkk"),
    (&["-dcore"], "axaaaaa kxkkkkk"),
    // Options that can bring a mode.
    (&["--settings", PLAN], "kxkakkk kxkkkkk"),
    (&["--settings", PLAN, MODE, "auto"], "axaaaaa axaaaaa"),
    (&["--agent", "careful"], "dxdaddd dxdkddd"),
    (&["--agent=careful"], "dxdaddd dxdkddd"),
    // A word that reads like a mode, and Claude takes it as a prompt or as the value of an option. Then real modes.
    (&["\"--permission-mode=auto\""], "a.aaaaa k.kkkkk"),
    (&[" --permission-mode", "auto"], "a.aaaaa k.kkkkk"),
    (&[" --permission-mode=acceptEdits"], "a.aaaaa k.kkkkk"),
    (&[" --dangerously-skip-permissions"], "a.aaaaa k.kakkk"),
    (&["--name", "--permission-mode=auto"], "a.aaaaa k.kkkkk"),
    (&[APPEND, "--permission-mode=auto"], "a.aaaaa k.kkkkk"),
    (&["--system-prompt", MODE, "auto"], "a.aaaaa k.kkkkk"),
    (&["-n", "--permission-mode=acceptEdits"], "a.aaaaa k.kkkkk"),
    (&["--add-dir", "--permission-mode=auto"], "a.aaaaa k.kkkkk"),
    (&["--", " --permission-mode=auto"], "a.aaaaa k.kkkkk"),
    (&["fix --permission-mode=auto"], "a.aaaaa k.kkkkk"),
    (&[APPEND, "--", "--", MODE, "auto"], "a.aaaaa k.kkkkk"),
    (
        &[MODE, "manual", " --permission-mode=auto"],
        "k.kkkkk k.kkkkk",
    ),
    (&[ALLOW, " --permission-mode=auto"], "A.AAAAA K.KKKKK"),
    (
        &["--settings", PLAN, " --permission-mode=auto"],
        "k.kkkkk k.kkkkk",
    ),
    (&["--name", "x", MODE, "auto"], "a.aaaaa a.aaaaa"),
    (&["--continue", MODE, "auto"], "a.aaaaa a.aaaaa"),
];

/// The options of these texts and of the core whose next word is always their value.
const VALUED: &[&str] = &[
    MODE,
    APPEND,
    "--system-prompt",
    "--name",
    "-n",
    "--settings",
    "--agent",
    "--add-dir",
    "--mcp-config",
    "--file",
    "--model",
    "--effort",
    "--session-id",
];

/// The mode in which Claude begins with `argv` and the own mode `own`, and whether Full access is in its cycle. The option
/// for Full access counts first, then the last named mode, then the last settings that have one. No mode: the agent
/// decides.
fn begins(argv: &[String], own: PermissionChoice) -> (Option<PermissionChoice>, bool) {
    let choice = |mode: &str| {
        let mode = crate::caps::canonical::from_native(AgentKind::Claude, mode);
        mode.map_or(FullAccess, crate::caps::canonical::to_choice)
    };
    let (mut named, mut settings, mut own) = (None, None, Some(own));
    let (mut skip, mut allow) = (false, false);
    let mut words = argv.iter();
    while let Some(word) = words.next() {
        let (name, value) = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ if VALUED.contains(&word.as_str()) => {
                (word.as_str(), words.next().map(String::as_str))
            }
            _ => (word.as_str(), None),
        };
        match name {
            "--" => break,
            SKIP => skip = true,
            ALLOW => allow = true,
            MODE => named = value.map(choice),
            "--agent" => own = None,
            "--settings" => {
                let read = value.and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok());
                let mode = read.and_then(|v| v["permissions"]["defaultMode"].as_str().map(choice));
                settings = mode.or(settings);
            }
            _ => {}
        }
    }
    let mode = skip.then_some(FullAccess).or(named).or(settings).or(own);
    (mode, skip || allow)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// The user starts it in a terminal.
    Alone,
    /// The same, and the session is the next one of the Lead that it resumes.
    Lead,
    /// A Lead in Auto starts it.
    Below,
}

impl Tree {
    /// Starts Claude with `text` for real and gives what it got. `old`: a resume of a session that ended in this mode.
    fn typed(
        &self,
        at: usize,
        text: &[&str],
        old: Option<PermissionChoice>,
        lead: Option<&str>,
        next: bool,
    ) -> Result<Vec<String>, String> {
        let kind = AgentKind::Claude;
        let mut start = claude_start(&self.project, text);
        if let Some(old) = old {
            let id = format!("old{at}");
            let mut row =
                crate::sessions::tests_seed_meta(&id, kind, &self.project, false, false, None);
            row.agent_session_id = Some(format!("1e1e1e1e-1111-4222-8333-{at:012}"));
            start.resume.clone_from(&row.agent_session_id);
            (row.start_mode, row.ran_mode) = (Some(old), None);
            row.state = crate::api::SessionState::Exited;
            let mut core = self.core();
            core.insert_test_entry(row);
            core.queue.register(&id, kind, 1).unwrap();
            core.grants.led = next.then_some(id);
        }
        let started = if lead.is_some() {
            self.start(lead, start, |_| ())
        } else {
            let launch = self.core().launch(start).owner_terminal();
            launch.prepare().and_then(|mut launch| {
                let started = self.core().start(&launch);
                launch.committed = started.is_ok();
                started
            })
        };
        self.core().grants.led = None;
        let id = started?.id;
        if !self.live(&id) {
            return Err("the start failed".into());
        }
        let argv = self.argv(&id);
        self.end(&id);
        Ok(argv)
    }
}

/// How a start begins, as one letter of `TEXTS`.
fn letter(mode: Option<PermissionChoice>, cycle: bool) -> char {
    let letter = match mode {
        None => 'd',
        Some(AcceptEdits) => 'e',
        Some(Auto) => 'a',
        Some(FullAccess) => 'f',
        _ => 'k',
    };
    if cycle {
        letter.to_ascii_uppercase()
    } else {
        letter
    }
}

/// How the text without a word begins. A start in a terminal is as before the rule, since the core names no mode there.
/// Only for the next session of a Lead it names one, and that one is at most the setting.
const WITHOUT_WORDS: &str = "aaaeaaa kkkkkkk";

/// A start with typed words begins exactly as before the rule. Prints the table too: run it with `--success-output immediate`.
#[test]
fn the_table_of_typed_texts() {
    let words = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let odd = words(&[APPEND, "--", MODE, "manual", ALLOW, "--", SKIP]);
    assert_eq!(begins(&odd, Auto), (Some(Ask), true));
    assert_eq!(
        begins(&words(&["--settings", PLAN]), Auto),
        (Some(Ask), false)
    );

    let t = Tree::new();
    let lead = t.lead("auto");
    let mut other = vec![];
    println!("text | own mode | old mode | setting | place | begins in | Full access in the cycle");
    let mut at = 0;
    let places = [
        (None, FullAccess, Place::Alone),
        (None, FullAccess, Place::Below),
        (Some(Auto), FullAccess, Place::Alone),
        (Some(Auto), AcceptEdits, Place::Lead),
        (Some(Auto), Ask, Place::Alone),
        (Some(Ask), FullAccess, Place::Alone),
        (Some(FullAccess), FullAccess, Place::Alone),
    ];
    let owns = [("auto", Auto), ("default", Ask)];
    let cases = owns
        .into_iter()
        .flat_map(|own| places.map(|place| (own, place)));
    for (n, ((word, own), (old, setting, place))) in cases.enumerate() {
        let settings = serde_json::json!({"permissions": {"defaultMode": word}});
        fs::write(
            t.home.join("user/.claude/settings.json"),
            settings.to_string(),
        )
        .unwrap();
        let stored = t
            .core()
            .set_agent_permission(AgentKind::Claude, setting, None);
        stored.unwrap();
        let texts = TEXTS.iter().map(|(text, before)| {
            at += 1;
            (at, *text, *before)
        });
        let texts: Vec<_> = texts.collect();
        // The core knows one next session of a Lead at a time.
        let in_turn = place == Place::Lead;
        let ran = each_row(in_turn, &texts, |&(at, text, before)| {
            let lead = (place == Place::Below).then_some(lead.as_str());
            let (now, result) = match t.typed(at, text, old, lead, place == Place::Lead) {
                Ok(argv) => {
                    let (mode, cycle) = begins(&argv, own);
                    let name = mode.map_or("the agent decides".into(), |mode| format!("{mode:?}"));
                    (letter(mode, cycle), format!("{name} | {cycle}"))
                }
                Err(why) => ('x', format!("refused | {}", why.replace('\n', " "))),
            };
            let old = old.map_or("first start".into(), |old| format!("{old:?}"));
            let row = format!("{text:?} | {own:?} | {old} | {setting:?} | {place:?} | {result}");
            let want = if text.is_empty() {
                WITHOUT_WORDS
            } else {
                before
            };
            let want = want.chars().filter(|c| *c != ' ').nth(n).unwrap();
            let wrong = now != want && want != '.';
            (row.clone(), wrong.then(|| format!("{row}, not {want}")))
        });
        for (row, wrong) in ran {
            println!("{row}");
            other.extend(wrong);
        }
    }
    assert!(other.is_empty(), "{other:#?}");
}

/// The text names Manual behind a value that reads like the end of the options, and Claude's own mode is Auto. The user
/// goes up to Auto and presses New Lead: the text still decides, as in each new session with it.
#[test]
fn a_new_lead_begins_in_the_mode_that_its_text_names() {
    use crate::team::turnover::{How, run};
    let t = Tree::new();
    let own = r#"{"permissions":{"defaultMode":"auto"}}"#;
    fs::write(t.home.join("user/.claude/settings.json"), own).unwrap();
    let text = claude_start(&t.project, &[APPEND, "--", MODE, "manual", ALLOW]);
    let id = t.start(None, text, |_| ()).unwrap().id;
    assert_eq!(begins(&t.argv(&id), Auto).0, Some(Ask));
    t.shows(&id, Some("auto"));
    t.coordinates(&id);
    let now = std::time::Duration::ZERO;
    assert!(run(&t.core, &t.project, How::Now, now).unwrap().is_none());
    let new = run(&t.core, &t.project, How::Anyway, now).unwrap();
    let argv = t.argv(&new.expect("a new Lead").session.id);
    assert_eq!(begins(&argv, Auto).0, Some(Ask), "{argv:?}");
}

/// Each text, and each mode that the footer of the session before can name: its mode changes the start only when Claude
/// really begins lower then.
#[test]
fn the_mode_of_the_session_before_only_lowers_a_typed_text() {
    let t = Tree::new();
    let row =
        crate::sessions::tests_seed_meta("old", AgentKind::Claude, &t.project, false, false, None);
    t.core().insert_test_entry(row);
    let words = |launch: &Launch| {
        let words = launch.settled(&t.core(), &launch.start.args).0;
        [words.permission, words.approved_args, words.args].concat()
    };
    let footers = [
        ("manual", Ask),
        ("accept edits", AcceptEdits),
        ("auto", Auto),
        ("bypass permissions", FullAccess),
    ];
    let (mut wrong, mut lowered) = (vec![], vec![]);
    for (word, own) in [("auto", Auto), ("default", Ask)] {
        let settings = serde_json::json!({"permissions": {"defaultMode": word}});
        let file = t.home.join("user/.claude/settings.json");
        fs::write(file, settings.to_string()).unwrap();
        let more: &[&str] = &["--model", "x"];
        let cut: &[&str] = &[MODE, "auto", MODE, "--", MODE, "manual"];
        for text in TEXTS.iter().map(|(text, _)| text).chain([&more, &cut]) {
            let launch = t.core().launch(claude_start(&t.project, text));
            let launch = launch.with_ran_mode(Some("auto".into())).managed(true);
            let mut launch = launch.owner_start().prepare().unwrap();
            let before = words(&launch);
            let named = before.iter().any(|w| w.starts_with(MODE) || w == SKIP);
            for (footer, most) in footers {
                t.shows("old", Some(footer));
                launch.limit.after = Some("old".into());
                let after = words(&launch);
                launch.limit.after = None;
                if after == before {
                    continue;
                }
                let (was, now) = (begins(&before, own).0, begins(&after, own).0);
                let below = |to| now.is_some_and(|now| rank(now) <= rank(to));
                if named && now != was && was.is_some_and(below) && below(most) {
                    lowered.push((own, *text, most));
                } else {
                    wrong.push(format!(
                        "{text:?}, own {own:?}, {footer}: {was:?} to {now:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for text in [&[][..], &["--model", "x"][..], &[MODE, "auto"][..]] {
        assert!(
            lowered.contains(&(Ask, text, Ask)),
            "{text:?} stayed in Auto"
        );
    }
    // A text that names a mode and has other words too starts as it was prepared, and so does one with two modes.
    for text in [
        &[APPEND, "--", MODE, "auto"][..],
        &["--name", "x", MODE, "auto"][..],
        &[MODE, "manual", MODE, "auto"][..],
    ] {
        assert!(
            lowered.iter().all(|(_, other, _)| *other != text),
            "{text:?}"
        );
    }
    // So does a mode that Claude's settings turn off: Claude does not begin in it.
    let off = serde_json::json!({"permissions": {"disableAutoMode": "disable"}});
    fs::write(t.home.join("user/.claude/settings.json"), off.to_string()).unwrap();
    let launch = t.core().launch(claude_start(&t.project, &[MODE, "auto"]));
    let mut launch = launch.owner_start().prepare().unwrap();
    let before = words(&launch);
    t.shows("old", Some("accept edits"));
    launch.limit.after = Some("old".into());
    assert_eq!(words(&launch), before);
}
