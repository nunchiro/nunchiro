//! Project notes (project_notes.rs): the files, their writers and sources, the first handover, design first.
use super::turnover::{cleanup, plain_coordinator, plain_session, task, turn_over};
use super::*;
use crate::api::Request;
use crate::project_notes as notes;
use crate::team::turnover::{How, Turnover};

fn ask(operation: &str, text: &str, project: Option<&Path>) -> Request {
    Request::Task {
        operation: operation.into(),
        id: None,
        text: text.into(),
        accept: vec![],
        project: project.map(Path::to_path_buf),
        path: None,
        session: None,
        cites: None,
        all: false,
        level: None,
        who: None,
        due: None,
        effort: None,
        package: None,
        why: None,
        explain: None,
        account: None,
        after: vec![],
        item: None,
    }
}
fn caller(reg: &std::sync::Mutex<crate::sessions::Sessions>, id: &str) -> crate::grants::Caller {
    crate::grants::Caller {
        id: id.into(),
        project: reg.lock().unwrap().session_of(id).unwrap().project,
    }
}
fn text(reply: crate::api::Response) -> Result<String, String> {
    match reply? {
        Reply::Text { text } => Ok(text),
        other => panic!("{other:?}"),
    }
}

/// The user's composer send to session `id`, as the window sends it (the only words the notes hear).
fn say(reg: &std::sync::Mutex<crate::sessions::Sessions>, id: &str, words: &str) {
    reg.lock()
        .unwrap()
        .handle_heard(Request::Chat(crate::api::ChatReq::SendText {
            id: id.into(),
            text: format!("{words}\r"),
            seen: vec![],
            composer: true,
            unheard: false,
        }))
        .unwrap();
}
/// A coordinator with a terminal (`/bin/cat` in a shell session named "Settings search"), so the composer's
/// `send_text` is taken as the window sends it (an ACP session has no terminal to type into).
fn shell_coordinator(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    proj: &Path,
) -> String {
    let start = crate::api::StartSession {
        account: None,
        kind: AgentKind::Shell,
        project: proj.to_path_buf(),
        worktree: false,
        label: "Settings search".into(),
        args: vec!["/bin/cat".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = reg
        .lock()
        .unwrap()
        .launch_as(None, start, false)
        .unwrap()
        .owner_start();
    let mut launch = launch.prepare().unwrap();
    let id = reg.lock().unwrap().start(&launch).unwrap().id;
    launch.committed = true;
    super::turnover::name_coordinator(home, proj, &id);
    id
}
fn notes_file(proj: &Path, name: &str) -> PathBuf {
    proj.join(notes::DIR).join(name)
}
fn chmod(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Three plain Markdown files; the window's view reads them back with the record's sources.
#[test]
fn notes_are_three_markdown_files_read_back_from_the_record() {
    let (home, proj) = (home(), self::home());
    assert!(!notes::exists(&proj));
    assert!(notes::start(&home, &proj, "at the first handover").unwrap());
    assert!(!notes::start(&home, &proj, "again").unwrap(), "made once");
    for f in [notes::DECISIONS, notes::ROADMAP, notes::PROGRESS] {
        assert!(notes_file(&proj, f).is_file(), "{f}");
    }
    notes::progress(
        &home,
        &proj,
        "Handover 1 · checked · 2 tasks carried over",
        "coordinator",
        true,
    );
    notes::decide(
        &home,
        &proj,
        "Search matches row words only",
        "you, in Settings search",
        None,
    )
    .unwrap();
    notes::set_roadmap(&home, &proj, "1. Search box and index · judge passed 2026-11-29\n2. Keyboard and languages · 5 of 7 languages\n3. Search across all settings pages · not started").unwrap();
    let v = notes::view(&home, &proj).unwrap();
    assert!(
        v.started.starts_with("started ") && v.started.ends_with("at the first handover"),
        "{}",
        v.started
    );
    assert_eq!(v.decisions.len(), 1);
    assert_eq!(v.decisions[0].text, "Search matches row words only");
    assert_eq!(v.decisions[0].source, "you, in Settings search");
    assert_eq!(v.decisions[0].state, "core");
    assert_eq!(
        v.roadmap
            .iter()
            .map(|m| (m.n.as_str(), m.state.as_str()))
            .collect::<Vec<_>>(),
        [("1", "done"), ("2", "run"), ("3", "idle")]
    );
    assert_eq!(
        v.progress[0].text,
        "Handover 1 · checked · 2 tasks carried over"
    );
    assert_eq!(v.progress[0].who, "coordinator");
    assert_eq!(notes::handovers(&home, &proj), 1);
    notes::forget(&home);
    for d in [home, proj] {
        let _ = fs::remove_dir_all(d);
    }
}

/// The record is the truth: a "you" line appended in the file shows as edited in the file, a recorded line whose words
/// were changed shows as changed, and the coordinator's brief says which lines are the user's.
#[test]
fn lines_the_record_does_not_hold_are_file_edits() {
    let (home, proj) = (home(), self::home());
    notes::start(&home, &proj, "at the first handover").unwrap();
    notes::decide(
        &home,
        &proj,
        "No fuzzy match in v1",
        "you, in Settings search",
        Some("no fuzzy match in v1, keep it simple"),
    )
    .unwrap();
    notes::decide(&home, &proj, "Esc clears the box first", "you", None).unwrap();
    notes::decide(&home, &proj, "Rows · then values", "your card", None).unwrap();
    notes::decide(&home, &proj, "Keyboard first", "your card", None).unwrap();
    let d = notes_file(&proj, notes::DECISIONS);
    let text = fs::read_to_string(&d).unwrap();
    assert!(
        text.contains("No fuzzy match in v1 · you, in Settings search: \u{201c}no fuzzy match in v1, keep it simple\u{201d}"),
        "the quoted words are in the line: {text}"
    );
    // " · " inside the words is escaped in the file, so the line still reads back whole.
    assert!(text.contains("Rows \\· then values · your card"), "{text}");
    // An edited past line, a removed one, an appended line claiming the user as its source, and a plain line.
    let edited = text
        .replace("Esc clears the box first", "Esc closes the window")
        .lines()
        .filter(|l| !l.contains("then values"))
        .map(|l| format!("{l}\n"))
        .collect::<String>()
        + "- 2026-11-29 · Ship it without review · you\nAlso: no telemetry, ever\n";
    fs::write(&d, edited).unwrap();
    let v = notes::view(&home, &proj).unwrap();
    let rows: Vec<(&str, &str, &str)> = v
        .decisions
        .iter()
        .map(|d| (d.text.as_str(), d.source.as_str(), d.state.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("No fuzzy match in v1", "you, in Settings search", "core"),
            ("Esc closes the window", "", "changed"),
            ("Keyboard first", "your card", "core"),
            ("Ship it without review", "", "file"),
            ("Also: no telemetry, ever", "", "file"),
            ("Rows · then values", "your card", "removed"),
        ]
    );
    assert_eq!(
        v.decisions[0].quote.as_deref(),
        Some("no fuzzy match in v1, keep it simple")
    );
    let brief = notes::paths_line(&home, &proj, false).unwrap();
    assert!(
        brief.contains(
            "each text is the coordinator's summary; only the quoted words are the user's"
        ),
        "{brief}"
    );
    assert!(
        brief.contains(
            "No fuzzy match in v1 \u{2014} the user's words: \u{201c}no fuzzy match in v1, keep it simple\u{201d} (in Settings search)"
        ),
        "{brief}"
    );
    assert!(
        brief.contains("Rows · then values (your card) (a recorded line, removed from the file)"),
        "{brief}"
    );
    assert!(brief.contains("Also: no telemetry, ever"), "{brief}");
    assert!(brief.contains("Edited in the file"), "{brief}");
    assert!(brief.contains("Ship it without review"), "{brief}");
    assert!(
        brief.contains("Esc closes the window (a recorded line, changed)"),
        "{brief}"
    );
    notes::forget(&home);
    for d in [home, proj] {
        let _ = fs::remove_dir_all(d);
    }
}

/// A file the core cannot read, or one over the limit, is never written over: the write is refused, the user's content
/// stays byte for byte, and a valid file only grows at its end.
#[test]
fn a_file_the_core_cannot_read_keeps_the_users_content() {
    let (home, proj) = (home(), self::home());
    notes::start(&home, &proj, "at the first handover").unwrap();
    let d = notes_file(&proj, notes::DECISIONS);
    // Over the limit: 1 MiB of the user's own text.
    let big = "- mine\n".repeat((1 << 20) / 7 + 1);
    fs::write(&d, &big).unwrap();
    let refused = notes::decide(&home, &proj, "One more", "you", None).unwrap_err();
    assert!(
        refused.contains("over 256 KiB") && refused.contains("left it alone"),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&d).unwrap(), big);
    // Unreadable: mode 000.
    let small = "# Decisions\n\n- 2026-11-29 · the user's own line\n";
    fs::write(&d, small).unwrap();
    chmod(&d, 0o000);
    let refused = notes::decide(&home, &proj, "One more", "you", None).unwrap_err();
    assert!(refused.contains("cannot be read"), "{refused}");
    let p = notes_file(&proj, notes::PROGRESS);
    let before = fs::read(&p).unwrap();
    chmod(&p, 0o000);
    notes::progress(&home, &proj, "Judge passed · x", "core", false);
    chmod(&d, 0o644);
    chmod(&p, 0o644);
    assert_eq!(fs::read_to_string(&d).unwrap(), small);
    assert_eq!(fs::read(&p).unwrap(), before);
    // A valid file: the line goes at its end, the rest untouched.
    notes::decide(&home, &proj, "One more", "you", None).unwrap();
    let now = fs::read_to_string(&d).unwrap();
    assert!(
        now.starts_with(small) && now.ends_with(" · One more · you\n"),
        "{now}"
    );
    notes::forget(&home);
    for d in [home, proj] {
        let _ = fs::remove_dir_all(d);
    }
}

/// Undo deletes only while each file is exactly what the core wrote at the start, and only until the next core write;
/// a file it cannot read refuses it. After an Undo no start makes them again until the place's Turn on.
#[test]
fn undo_deletes_only_the_cores_own_untouched_start() {
    let home = home();
    let fresh = || {
        let proj = self::home();
        notes::start(&home, &proj, "at the first handover").unwrap();
        notes::progress(
            &home,
            &proj,
            "Handover 1 · checked · 0 tasks carried over",
            "coordinator",
            true,
        );
        proj
    };
    // Untouched: Undo deletes the three files, and the place stays off.
    let gone = fresh();
    assert!(notes::undo_open(&home, &gone));
    notes::undo(&home, &gone).unwrap();
    assert!(!gone.join(notes::DIR).exists());
    assert!(notes::is_off(&home, &gone));
    assert!(
        !notes::start(&home, &gone, "at the next handover").unwrap(),
        "no handover makes them again"
    );
    notes::turn_on(&home, &gone).unwrap();
    assert!(notes::exists(&gone), "Turn on starts them");
    assert!(!notes::is_off(&home, &gone));
    // The user edited a file: kept.
    let edited = fresh();
    let d = notes_file(&edited, notes::DECISIONS);
    fs::write(&d, fs::read_to_string(&d).unwrap() + "- mine\n").unwrap();
    assert!(
        notes::undo(&home, &edited)
            .unwrap_err()
            .contains("changed since Nunchiro wrote it")
    );
    assert!(notes::exists(&edited));
    // A file that cannot be read: kept.
    let locked = fresh();
    let p = notes_file(&locked, notes::PROGRESS);
    chmod(&p, 0o000);
    assert!(
        notes::undo(&home, &locked)
            .unwrap_err()
            .contains("cannot be read")
    );
    chmod(&p, 0o644);
    assert!(p.is_file());
    // The user's own decision (even from the CLI), or any core write after the start: no Undo any more.
    let decided = fresh();
    notes::decide(&home, &decided, "Esc clears the box first", "you", None).unwrap();
    assert!(!notes::undo_open(&home, &decided));
    assert!(
        notes::undo(&home, &decided)
            .unwrap_err()
            .contains("no longer deletes them")
    );
    assert!(notes::exists(&decided));
    let logged = fresh();
    notes::progress(&home, &logged, "Judge passed · search", "core", false);
    assert!(!notes::undo_open(&home, &logged));
    assert!(notes::undo(&home, &logged).is_err());
    notes::forget(&home);
    for d in [home, gone, edited, locked, decided, logged] {
        let _ = fs::remove_dir_all(d);
    }
}

/// "Design it with me first" is a fixed request, read without a model: whole words, not negated, not quoted.
#[test]
fn design_first_is_heard_by_its_phrases_only() {
    for yes in [
        "Next: search across every settings page. Design it with me first.",
        "design  it with me FIRST please",
        "Let\u{2019}s design it first",
        "Before any code, design this with me first?",
        "OK. Let's design it first, then build.",
    ] {
        assert!(notes::asks_design(yes), "{yes}");
    }
    for no in [
        "No need to design first, just build it.",
        "Don't design first. Ship the fix.",
        "Please redesign first page of onboarding",
        "the API-design first draft is in docs/",
        "fix the typo in 'design first' heading",
        "No need to design it with me first.",
        "I don't think we should design it with me first",
        "the doc says \"design it with me first\" in its intro",
        "the `design it with me first` phrase",
        "Build it now.",
        "Design first, then build.",
        "redesign it with me first",
    ] {
        assert!(!notes::asks_design(no), "{no}");
    }
}

/// A decision comes only from the user's own words to the coordinator (or the user's card); the core names the
/// source, and another session cannot add one.
#[test]
fn a_decision_needs_the_users_words_and_the_core_names_its_source() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    notes::start(&home, &proj, "at the first handover").unwrap();
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let coord = shell_coordinator(&reg, &home, &proj);
        let other = plain_session(&reg, &proj, "Search index");
        let decide = |id: &str, words: &str| {
            let mut req = ask("decide", "No fuzzy match in v1", None);
            if let Request::Task { who, .. } = &mut req {
                *who = Some(words.into());
            }
            text(crate::ledger::dispatch(&reg, Some(&caller(&reg, id)), req))
        };
        assert!(
            decide(&coord, "no fuzzy match")
                .unwrap_err()
                .contains("not 6 or more whole words")
        );
        say(&reg, &coord, "Please: no fuzzy match in v1, keep it simple");
        say(&reg, &coord, "ship it");
        assert!(
            decide(&other, "no fuzzy match in v1, keep")
                .unwrap_err()
                .contains("coordinator")
        );
        // A word, or a run shorter than 6 whole words, is not the user's word on it; nor a cut word.
        for short in [
            "the",
            "no fuzzy match",
            "fuzzy match in v1, keep it simpl",
            "ship",
        ] {
            assert!(
                decide(&coord, short)
                    .unwrap_err()
                    .contains("not 6 or more whole words"),
                "{short}"
            );
        }
        // A short whole message is no quote either ("ok", "yes", "ship it"): 6 whole words of one, spacing and case aside.
        assert!(
            decide(&coord, "Ship  It")
                .unwrap_err()
                .contains("not 6 or more whole words")
        );
        decide(&coord, "No  Fuzzy match in V1, keep").unwrap();
        // An agent's words the user quoted (the Quote button's "> " lines) are not the user's, and a run never crosses
        // a quoted block; nor are the words of a fork's handoff preview.
        say(
            &reg,
            &coord,
            "> We should drop fuzzy matching entirely in the first version\nwhy?",
        );
        assert!(
            decide(&coord, "we should drop fuzzy matching entirely in")
                .unwrap_err()
                .contains("not 6 or more whole words")
        );
        say(
            &reg,
            &coord,
            "keep the box small for now\n> the agent said rows go first\nand ship the search today please",
        );
        assert!(
            decide(&coord, "small for now and ship the")
                .unwrap_err()
                .contains("not 6 or more whole words")
        );
        decide(&coord, "and ship the search today please").unwrap();
        reg.lock()
            .unwrap()
            .handle_heard(Request::Chat(crate::api::ChatReq::SendText {
                id: coord.clone(),
                text: "Earlier: index every settings row by its label first\r".into(),
                seen: vec![],
                composer: true,
                unheard: true,
            }))
            .unwrap();
        assert!(
            decide(&coord, "index every settings row by its label")
                .unwrap_err()
                .contains("not 6 or more whole words")
        );
        let v = notes::view(&home, &proj).unwrap();
        assert_eq!(
            v.decisions.last().unwrap().source,
            "you, in Settings search"
        );
        assert!(
            fs::read_to_string(notes_file(&proj, notes::DECISIONS))
                .unwrap()
                .contains(
                    "you, in Settings search: \u{201c}and ship the search today please\u{201d}"
                )
        );
        assert_eq!(
            v.decisions.last().unwrap().quote.as_deref(),
            Some("and ship the search today please"),
            "the tab carries the user's words"
        );
        // The user's own shell: the user is the source.
        text(crate::ledger::dispatch(
            &reg,
            None,
            ask("decide", "Esc clears the box first", Some(&proj)),
        ))
        .unwrap();
        assert_eq!(
            notes::view(&home, &proj)
                .unwrap()
                .decisions
                .last()
                .unwrap()
                .source,
            "you"
        );
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

/// The coordinator's roadmap waits for the user's yes on a card.
#[test]
fn an_agents_roadmap_goes_through_a_card() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    notes::start(&home, &proj, "at the first handover").unwrap();
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let coord = plain_coordinator(&reg, &home, &proj);
        // A roadmap with hidden characters is refused: the card would not show them, and the yes would store them.
        let hidden = text(crate::ledger::dispatch(
            &reg,
            Some(&caller(&reg, &coord)),
            ask("roadmap", "1. Search box\u{E0069}", None),
        ));
        assert!(hidden.unwrap_err().contains("hidden characters"));
        let said = text(crate::ledger::dispatch(
            &reg,
            Some(&caller(&reg, &coord)),
            ask("roadmap", "1. Search box and index · not started", None),
        ))
        .unwrap();
        assert!(said.contains("Digest"), "{said}");
        assert_eq!(
            notes::view(&home, &proj).unwrap().roadmap[0].title,
            "Search box and index"
        );
        assert!(
            reg.lock()
                .unwrap()
                .queue
                .owner_items()
                .iter()
                .all(|i| !matches!(i.owner, Some(crate::queue::OwnerAsk::Roadmap { .. }))),
            "roadmap leaves the interactive Decisions card list"
        );
        let rcpt = reg
            .lock()
            .unwrap()
            .queue
            .receipts()
            .iter()
            .find(|r| matches!(r.effect, crate::queue::receipt::Effect::Roadmap { .. }))
            .cloned()
            .unwrap();
        reg.lock()
            .unwrap()
            .handle(Request::ReceiptUndo { id: rcpt.id })
            .unwrap();
        assert!(
            notes::view(&home, &proj).unwrap().roadmap.is_empty(),
            "undoing the roadmap receipt restores the previous empty state"
        );
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

/// Design first: the coordinator's place starts no seat; it asks one question at a time on a card, each answer goes
/// to the decisions as "your card"; only the user approves the direction, and then seats start again.
#[test]
fn design_first_holds_seats_until_the_user_approves() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let coord = plain_coordinator(&reg, &home, &proj);
        let me = caller(&reg, &coord);
        let design_ask = |question: &str| {
            let mut req = ask("design-ask", question, None);
            if let Request::Task { accept, .. } = &mut req {
                *accept = vec!["Row names only".into(), "Names and values".into()];
            }
            text(crate::ledger::dispatch(&reg, Some(&me), req))
        };
        assert!(
            design_ask("Values too?")
                .unwrap_err()
                .contains("did not ask to design first")
        );
        assert!(!notes::exists(&proj));
        // Heard as a composer send is (only_the_users_composer_send_is_heard covers that boundary).
        notes::heard(
            &reg.lock().unwrap(),
            &coord,
            "Next: search across every settings page. Design it with me first.",
        );
        assert!(
            reg.lock().unwrap().session_of(&coord).unwrap().design_first,
            "the line shows"
        );
        assert!(
            notes::exists(&proj),
            "asking to design first starts the notes"
        );
        // A question with hidden characters is refused, not asked: the card would not show them.
        assert!(
            design_ask("Values too?\u{E0069}")
                .unwrap_err()
                .contains("hidden characters")
        );
        // An option with hidden characters is refused too.
        let mut req = ask("design-ask", "Values too?", None);
        if let Request::Task { accept, .. } = &mut req {
            *accept = vec!["Row names only\u{E0069}".into()];
        }
        assert!(
            text(crate::ledger::dispatch(&reg, Some(&me), req))
                .unwrap_err()
                .contains("hidden characters")
        );
        // No seat of the place starts meanwhile.
        let start = crate::api::StartSession {
            account: None,
            kind: AgentKind::Acp,
            project: proj.clone(),
            worktree: false,
            label: "Builder".into(),
            args: vec!["fake".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        };
        let held = reg
            .lock()
            .unwrap()
            .launch_as(Some(&me), start.clone(), false)
            .err()
            .unwrap();
        assert_eq!(held, notes::DESIGN_HOLD);
        // Whatever project the start names: the caller's own place designs.
        let elsewhere = self::home();
        let mut away = start.clone();
        away.project = elsewhere.clone();
        let held = reg
            .lock()
            .unwrap()
            .launch_as(Some(&me), away, false)
            .err()
            .unwrap();
        assert_eq!(held, notes::DESIGN_HOLD);
        let _ = fs::remove_dir_all(&elsewhere);
        // One question at a time; the answer is a decision from the user's card, and the coordinator hears it.
        design_ask(
            "Should search also find values, like a model name or a path, or only row names?",
        )
        .unwrap();
        assert!(
            design_ask("A second one?")
                .unwrap_err()
                .contains("one question at a time")
        );
        let card = reg
            .lock()
            .unwrap()
            .queue
            .owner_items()
            .into_iter()
            .find(|i| matches!(i.owner, Some(crate::queue::OwnerAsk::Design { .. })))
            .unwrap();
        reg.lock()
            .unwrap()
            .handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: card.id,
                answer: crate::queue::Answer::Choose { index: 0 },
                confirmed: true,
            }))
            .unwrap();
        let d = notes::view(&home, &proj).unwrap().decisions;
        assert_eq!(d.last().unwrap().source, "your card");
        assert!(
            d.last().unwrap().text.ends_with("Row names only"),
            "{:?}",
            d.last()
        );
        until("the coordinator heard the answer", || {
            fs::read_to_string(&log)
                .unwrap_or_default()
                .contains("Row names only. Ask the next question")
        });
        // Only the user approves the direction; then seats start again.
        let refused = text(crate::ledger::dispatch(
            &reg,
            Some(&me),
            ask("design-approve", "", None),
        ));
        assert_eq!(refused.unwrap_err(), crate::ledger::RULES_USER_ONLY);
        text(crate::ledger::dispatch(
            &reg,
            None,
            ask("design-approve", "", Some(&proj)),
        ))
        .unwrap();
        assert!(!reg.lock().unwrap().session_of(&coord).unwrap().design_first);
        assert_eq!(
            notes::view(&home, &proj)
                .unwrap()
                .decisions
                .last()
                .unwrap()
                .text,
            "Direction approved"
        );
        assert!(
            reg.lock()
                .unwrap()
                .launch_as(Some(&me), start, false)
                .is_ok()
        );
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

/// The first handover of a place starts its notes (the line offers Undo) and logs itself; the next one logs as
/// handover 2. The fresh session's first prompt and the ask name the notes' paths.
#[test]
fn the_first_handover_starts_the_notes_and_each_handover_logs_a_line() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let _old = plain_coordinator(&reg, &home, &proj);
        assert!(!notes::exists(&proj), "no notes for small work");
        let note = format!("{}\n", open.id);
        let first = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj)
            .unwrap()
            .expect("took over");
        assert!(matches!(
            crate::team::turnover::shown(&home, &first.session.id),
            Some(Turnover::TookOver {
                notes_started: true,
                ..
            })
        ));
        let v = notes::view(&home, &proj).unwrap();
        assert_eq!(
            v.progress[0].text,
            "Handover 1 · checked · 1 task carried over"
        );
        let undo_shown = || {
            matches!(
                reg.lock()
                    .unwrap()
                    .session_of(&first.session.id)
                    .unwrap()
                    .turnover,
                Some(Turnover::TookOver {
                    notes_started: true,
                    ..
                })
            )
        };
        assert!(undo_shown(), "the line offers Undo");
        // The next core write to the notes ends the Undo.
        notes::progress(&home, &proj, "Judge passed · search", "core", false);
        assert!(!undo_shown(), "no Undo after the next write");
        until("the fresh session got the notes' paths", || {
            fs::read_to_string(&log)
                .unwrap_or_default()
                .contains(".nunchiro/notes/decisions.md")
        });
        let second = turn_over(
            &reg,
            &log,
            How::Now,
            "Point to them in the handoff note",
            &note,
            &proj,
        )
        .unwrap()
        .expect("took over again");
        assert!(matches!(
            crate::team::turnover::shown(&home, &second.session.id),
            Some(Turnover::TookOver {
                notes_started: false,
                ..
            })
        ));
        assert_eq!(
            notes::view(&home, &proj).unwrap().progress[0].text,
            "Handover 2 · checked · 1 task carried over"
        );
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

/// Only the user's own composer send (and Ctrl+Enter) is heard: never an agent's send, a room line, a terminal key or
/// the core's own prompt.
#[test]
fn only_the_users_composer_send_is_heard() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (_lead, _log) = fake_lead(&home, &proj, "");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    ticking(&reg, || {
        let coord = shell_coordinator(&reg, &home, &proj);
        let other = plain_session(&reg, &proj, "Search index");
        let phrase = "Design it with me first, every settings page";
        // An agent's send, as composer or not.
        let agent = caller(&reg, &other);
        for composer in [true, false] {
            let _ = reg.lock().unwrap().handle_agent(
                &agent,
                Request::Chat(crate::api::ChatReq::SendText {
                    id: coord.clone(),
                    text: format!("{phrase}\r"),
                    seen: vec![],
                    composer,
                    unheard: false,
                }),
            );
        }
        // A room line, the core's prompt, and keys typed in the terminal (not the composer).
        let _ = reg.lock().unwrap().handle(Request::RoomSend {
            to: None,
            thread: None,
            task: None,
            body: phrase.into(),
            ask: false,
            project: Some(proj.clone()),
        });
        let _ = reg.lock().unwrap().prompt_as_user(&coord, phrase.into());
        let _ = reg
            .lock()
            .unwrap()
            .handle_heard(Request::Chat(crate::api::ChatReq::SendText {
                id: coord.clone(),
                text: format!("{phrase}\r"),
                seen: vec![],
                composer: false,
                unheard: false,
            }));
        assert!(
            !notes::designing(&home, &proj),
            "nothing but the composer is heard"
        );
        assert!(!notes::user_said(&coord, phrase));
        assert!(!notes::user_sent(&coord, phrase));
        assert!(!notes::exists(&proj));
        say(&reg, &coord, phrase);
        assert!(notes::designing(&home, &proj));
        assert!(notes::user_said(&coord, phrase));
        assert!(notes::user_sent(&coord, phrase));
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

fn recover_notes(
    reg: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    proj: &Path,
    op: &str,
) -> bool {
    let path = home.join("project-notes.json");
    fs::write(&path, "{").unwrap();
    notes::forget(home);
    let held =
        notes::hold_start(home, &[proj.into()]).is_err_and(|e| e.contains("project-notes.json"));
    let failed = op == "failed";
    let decision = notes::dir(proj).join(notes::DECISIONS);
    let before = fs::read(&decision).unwrap();
    if failed {
        crate::store::FAIL_WRITE.set(Some(path.clone()));
    }
    let result = notes::window(reg, home, if failed { "approve" } else { op }, proj);
    crate::store::FAIL_WRITE.take();
    notes::forget(home);
    if failed {
        return held
            && result.is_err()
            && fs::read(decision).unwrap() == before
            && notes::designing(home, proj);
    }
    let kept = fs::read_dir(home).unwrap().flatten().any(|f| {
        f.file_name()
            .to_string_lossy()
            .starts_with("project-notes.json.")
            && fs::read(f.path()).is_ok_and(|b| b == b"{")
    });
    held && result.is_ok()
        && kept
        && path.is_file()
        && !notes::designing(home, proj)
        && !notes::designing(home, &home.join("other"))
        && notes::is_off(home, proj) == (op == "undo")
}

#[test]
fn design_hold_write_errors_survive_restart() {
    let mut failures = vec![];
    for step in [
        "set",
        "retry",
        "approve",
        "decision",
        "just-do-it",
        "sync",
        "undone",
        "bad-just-do-it",
        "bad-approve",
        "bad-undo",
        "bad-on",
        "bad-failed",
    ] {
        let (home, proj) = (home(), self::home());
        let (_lead, _log) = fake_lead(&home, &proj, "");
        let reg = std::sync::Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
        ticking(&reg, || {
            let coord = shell_coordinator(&reg, &home, &proj);
            let phrase = "Design it with me first.";
            let setting = matches!(step, "set" | "retry");
            if !setting {
                say(&reg, &coord, phrase);
                assert!(notes::designing(&home, &proj));
            }
            if let Some(op) = step.strip_prefix("bad-") {
                if !recover_notes(&reg, &home, &proj, op) {
                    failures.push(step.to_string());
                }
                return;
            }
            if step == "undone" {
                notes::undo(&home, &proj).unwrap();
                assert!(!notes::exists(&proj));
            } else if step == "decision" {
                // The Markdown export can be written, but its core record cannot.
                fs::rename(home.join("project-notes"), home.join("saved")).unwrap();
                fs::write(home.join("project-notes"), "blocked").unwrap();
            } else if step == "sync" {
                // Allow rename but deny opening the directory for the final sync.
                chmod(&home, 0o300);
            } else {
                crate::store::FAIL_WRITE.set(Some(home.join("project-notes.json")));
            }
            let result =
                match step {
                    "set" | "retry" => reg.lock().unwrap().handle_heard(Request::Chat(
                        crate::api::ChatReq::SendText {
                            id: coord.clone(),
                            text: format!("{phrase}\r"),
                            seen: vec![],
                            composer: true,
                            unheard: false,
                        },
                    )),
                    "just-do-it" => crate::ledger::dispatch(&reg, None, ask(step, "", Some(&proj))),
                    _ => notes::window(&reg, &home, "approve", &proj),
                };
            if step == "sync" {
                chmod(&home, 0o700);
            }
            let live = notes::designing(&home, &proj);
            assert_eq!(notes::design_warning(&home), setting.then_some("unsaved"));
            if step == "retry" {
                say(&reg, &coord, phrase);
                assert_eq!(notes::design_warning(&home), None);
            }
            notes::forget(&home);
            let restarted = notes::designing(&home, &proj);
            if result.is_ok() != (setting || step == "undone")
                || live != (step != "undone")
                || restarted == matches!(step, "set" | "undone")
            {
                failures.push(format!(
                    "{step}: {result:?}, live {live}, restarted {restarted}"
                ));
            }
        });
        notes::forget(&home);
        cleanup(reg, home, proj);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Design first is the place's: a turnover keeps it and the new coordinator shows the line; the window's Approve and
/// Just do it work from the place, and its Undo from the start line. An Undo is remembered: the next handover does
/// not make the notes again.
#[test]
fn the_windows_notes_ops_and_design_first_across_a_turnover() {
    use crate::sessions::Sessions;
    let (home, proj) = (home(), self::home());
    let (lead, log) = fake_lead(&home, &proj, ", \"held\"");
    let open = task(&home, &proj, &lead, "the 100 ms check");
    let reg = std::sync::Mutex::new(Sessions::open(&home).unwrap());
    let op = |what: &str| {
        crate::team::window(
            &reg,
            &home,
            crate::team::Op::Notes {
                what: what.into(),
                project: proj.clone(),
            },
        )
    };
    ticking(&reg, || {
        let old = plain_coordinator(&reg, &home, &proj);
        let note = format!("{}\n", open.id);
        // The first handover starts the notes; the start line's Undo takes them back and is remembered.
        let first = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj)
            .unwrap()
            .expect("took over");
        assert!(notes::exists(&proj));
        op("undo").unwrap();
        assert!(!notes::exists(&proj));
        fs::write(&log, "").unwrap();
        let second = turn_over(&reg, &log, How::Now, "starting a new Lead", &note, &proj);
        let second = second.unwrap().expect("took over again");
        assert!(!notes::exists(&proj), "an Undo is remembered");
        assert!(matches!(
            crate::team::turnover::shown(&home, &second.session.id),
            Some(Turnover::TookOver {
                notes_started: false,
                ..
            })
        ));
        let Ok(Reply::ProjectNotes { off, .. }) = crate::team::window(
            &reg,
            &home,
            crate::team::Op::NotesRead {
                projects: vec![proj.clone()],
            },
        ) else {
            panic!("no notes reply")
        };
        assert_eq!(off, std::slice::from_ref(&proj), "the menu offers Turn on");
        op("on").unwrap();
        assert!(notes::exists(&proj));
        // Design first heard by the coordinator stays with the place through the next turnover.
        notes::heard(
            &reg.lock().unwrap(),
            &second.session.id,
            "Let's design it first.",
        );
        fs::write(&log, "").unwrap();
        let third = turn_over(&reg, &log, How::Now, "Point to them", &note, &proj)
            .unwrap()
            .expect("took over a third time");
        assert!(notes::designing(&home, &proj));
        assert!(
            reg.lock()
                .unwrap()
                .session_of(&third.session.id)
                .unwrap()
                .design_first,
            "the new coordinator shows the line"
        );
        // Just do it, from the place; then Approve has nothing to end.
        op("just-do-it").unwrap();
        assert!(!notes::designing(&home, &proj));
        assert!(op("approve").unwrap_err().contains("not designing first"));
        notes::set_design(&home, &proj, true).unwrap();
        op("approve").unwrap();
        assert!(!notes::designing(&home, &proj));
        assert_eq!(
            notes::view(&home, &proj)
                .unwrap()
                .decisions
                .last()
                .unwrap()
                .text,
            "Direction approved"
        );
        let _ = (old, first);
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}

/// The roadmap card's yes follows the rules of every write: read first, and a file that cannot be read, is over the
/// limit, or changed since the core last wrote it is left as it is (the card shows why).
#[test]
fn an_approved_roadmap_never_writes_over_the_users_file() {
    let (home, proj) = (home(), self::home());
    notes::start(&home, &proj, "at the first handover").unwrap();
    notes::set_roadmap(&home, &proj, "1. Search box · not started").unwrap();
    notes::set_roadmap(&home, &proj, "1. Search box · under way").unwrap();
    let r = notes_file(&proj, notes::ROADMAP);
    assert!(
        fs::read_to_string(&r)
            .unwrap()
            .contains("1. Search box · under way")
    );
    // The user's own edit since.
    let mine = fs::read_to_string(&r).unwrap() + "2. My own milestone · not started\n";
    fs::write(&r, &mine).unwrap();
    let refused = notes::set_roadmap(&home, &proj, "1. Something else · not started").unwrap_err();
    assert!(
        refused.contains("changed since Nunchiro wrote it"),
        "{refused}"
    );
    assert_eq!(fs::read_to_string(&r).unwrap(), mine);
    // Unreadable, and over the limit.
    chmod(&r, 0o000);
    assert!(
        notes::set_roadmap(&home, &proj, "1. x · y")
            .unwrap_err()
            .contains("cannot be read")
    );
    chmod(&r, 0o644);
    let big = "- mine\n".repeat((1 << 20) / 7 + 1);
    fs::write(&r, &big).unwrap();
    assert!(
        notes::set_roadmap(&home, &proj, "1. x · y")
            .unwrap_err()
            .contains("over 256 KiB")
    );
    assert_eq!(fs::read_to_string(&r).unwrap(), big);
    notes::forget(&home);
    for d in [home, proj] {
        let _ = fs::remove_dir_all(d);
    }
}

/// Design first also holds a task a lead hands to a seat that is already open (not only a seat that starts).
#[test]
fn design_first_holds_a_task_for_an_open_seat() {
    let s = Seats::new();
    ticking(&s.reg, || {
        let (lead, worker) = lead_and_worker(&s);
        let caller = crate::grants::Caller {
            id: lead.id.clone(),
            project: s.proj.clone(),
        };
        let place = fs::canonicalize(&s.proj).unwrap();
        notes::set_design(&s.home, &place, true).unwrap();
        let held = open_seat(
            &s.reg,
            &s.helper,
            Some("next task"),
            None,
            Opener::Lead(&caller),
        )
        .err()
        .unwrap();
        assert_eq!(held, notes::DESIGN_HOLD);
        notes::set_design(&s.home, &place, false).unwrap();
        let took = open_seat(
            &s.reg,
            &s.helper,
            Some("next task"),
            None,
            Opener::Lead(&caller),
        )
        .unwrap();
        assert_eq!(
            took.session.id, worker.id,
            "the open seat takes it once approved"
        );
    });
    notes::forget(&s.home);
    s.end();
}

// The one check of every agent-written card text: a character that draws nothing, or moves text, is refused, and
// ordinary text in any script is not.
#[test]
fn a_card_text_is_refused_unless_every_character_shows() {
    use crate::sessions::schedules::shown_as_stored;
    for hidden in [
        "a variation selector\u{FE01}",
        "a supplement selector\u{E0101}",
        "a soft\u{AD}hyphen",
        "a Hangul\u{3164}filler",
        "an escape\u{1B}[31m",
        "x\u{FE0F}\u{FE0F}",
        "\u{FE0F}lead",
    ] {
        assert!(shown_as_stored(hidden).is_err(), "{hidden:?}");
    }
    for fine in [
        "Plain English,\n\twith a line break and a tab.",
        "한글로 쓴 작업",
        "日本語のタスク",
        "café naïve Ångström",
        "I \u{2764}\u{FE0F} tests",
        "a keycap 1\u{FE0F}\u{20E3}",
    ] {
        assert_eq!(shown_as_stored(fine), Ok(()), "{fine:?}");
    }
}

/// The notes name the user's "Test command" in the window's words; a roadmap from before still reads as done.
#[test]
fn the_notes_say_test_command() {
    let (home, proj) = (home(), self::home());
    notes::start(&home, &proj, "at the first handover").unwrap();
    let whole = |name: &str| fs::read_to_string(notes_file(&proj, name)).unwrap();
    for name in [notes::ROADMAP, notes::PROGRESS] {
        let text = whole(name);
        assert!(text.contains("test command"), "{name}: {text}");
        assert!(!text.to_lowercase().contains("judge"), "{name}: {text}");
    }
    notes::set_roadmap(
        &home,
        &proj,
        "1. New · test command passed 2026-12-30\n2. Old · judge passed 2026-11-29\n3. Next · not started",
    )
    .unwrap();
    assert!(!whole(notes::ROADMAP).contains("their judge"));
    let states: Vec<String> = notes::view(&home, &proj)
        .unwrap()
        .roadmap
        .into_iter()
        .map(|m| m.state)
        .collect();
    assert_eq!(states, ["done", "done", "idle"]);
    notes::forget(&home);
    for d in [home, proj] {
        let _ = fs::remove_dir_all(d);
    }
}
