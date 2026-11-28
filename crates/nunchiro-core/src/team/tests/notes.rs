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
        account: None,
        after: vec![],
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

/// Three plain Markdown files; the window's view reads them back; Undo deletes only what the core wrote.
#[test]
fn notes_are_three_markdown_files_and_undo_keeps_the_users_edits() {
    let (home, proj) = (home(), self::home());
    assert!(!notes::exists(&proj));
    assert!(notes::start(&home, &proj, "at the first handover").unwrap());
    assert!(!notes::start(&home, &proj, "again").unwrap(), "made once");
    for f in [notes::DECISIONS, notes::ROADMAP, notes::PROGRESS] {
        assert!(proj.join(notes::DIR).join(f).is_file(), "{f}");
    }
    notes::progress(
        &home,
        &proj,
        "Handover 1 · checked · 2 tasks carried over",
        "coordinator",
    );
    notes::decide(
        &home,
        &proj,
        "Search matches row words only",
        "you, in Settings search",
    )
    .unwrap();
    notes::set_roadmap(&home, &proj, "1. Search box and index · judge passed 2026-11-29\n2. Keyboard and languages · 5 of 7 languages\n3. Search across all settings pages · not started").unwrap();
    let v = notes::view(&proj).unwrap();
    assert!(
        v.started.starts_with("started ") && v.started.ends_with("at the first handover"),
        "{}",
        v.started
    );
    assert_eq!(v.decisions.len(), 1);
    assert_eq!(v.decisions[0].text, "Search matches row words only");
    assert_eq!(v.decisions[0].source, "you, in Settings search");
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
    assert_eq!(notes::handovers(&proj), 1);
    // The user edits a file: Undo keeps everything.
    let d = proj.join(notes::DIR).join(notes::DECISIONS);
    fs::write(&d, fs::read_to_string(&d).unwrap() + "- mine\n").unwrap();
    assert!(
        notes::undo(&home, &proj)
            .unwrap_err()
            .contains("changed since Nunchiro wrote it")
    );
    assert!(notes::exists(&proj));
    // A fresh start the user did not touch: Undo deletes the three files.
    let other = self::home();
    notes::start(&home, &other, "at the first handover").unwrap();
    notes::progress(
        &home,
        &other,
        "Handover 1 · checked · 0 tasks carried over",
        "coordinator",
    );
    notes::undo(&home, &other).unwrap();
    assert!(!other.join(notes::DIR).exists());
    notes::forget(&home);
    for d in [home, proj, other] {
        let _ = fs::remove_dir_all(d);
    }
}

/// "Design it with me first" is a fixed phrase, read without a model.
#[test]
fn design_first_is_heard_by_its_phrases_only() {
    for yes in [
        "Next: search across every settings page. Design it with me first.",
        "design  it with me FIRST please",
        "Let\u{2019}s design it first",
        "Design first, then build.",
    ] {
        assert!(notes::asks_design(yes), "{yes}");
    }
    for no in [
        "Build it now.",
        "I designed first versions",
        "design it",
        "first design review",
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
        let coord = plain_coordinator(&reg, &home, &proj);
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
                .contains("not in a message the user sent you")
        );
        notes::heard(
            &reg.lock().unwrap(),
            &coord,
            "Please: no fuzzy match in v1, keep it simple",
        );
        assert!(
            decide(&other, "no fuzzy match")
                .unwrap_err()
                .contains("coordinator")
        );
        decide(&coord, "No  Fuzzy match").unwrap();
        let v = notes::view(&proj).unwrap();
        assert_eq!(
            v.decisions.last().unwrap().source,
            "you, in Settings search"
        );
        // The user's own shell: the user is the source.
        text(crate::ledger::dispatch(
            &reg,
            None,
            ask("decide", "Esc clears the box first", Some(&proj)),
        ))
        .unwrap();
        assert_eq!(
            notes::view(&proj).unwrap().decisions.last().unwrap().source,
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
        let said = text(crate::ledger::dispatch(
            &reg,
            Some(&caller(&reg, &coord)),
            ask("roadmap", "1. Search box and index · not started", None),
        ))
        .unwrap();
        assert!(said.contains("card"), "{said}");
        assert!(
            notes::view(&proj).unwrap().roadmap.is_empty(),
            "nothing before the yes"
        );
        let card = reg
            .lock()
            .unwrap()
            .queue
            .owner_items()
            .into_iter()
            .find(|i| matches!(i.owner, Some(crate::queue::OwnerAsk::Roadmap { .. })))
            .unwrap();
        reg.lock()
            .unwrap()
            .handle(Request::Answer {
                item: card.id,
                answer: crate::queue::Answer::AllowOnce,
                confirmed: true,
            })
            .unwrap();
        assert_eq!(
            notes::view(&proj).unwrap().roadmap[0].title,
            "Search box and index"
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
    notes::start(&home, &proj, "at the first handover").unwrap();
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
        notes::heard(
            &reg.lock().unwrap(),
            &coord,
            "Next: search across every settings page. Design it with me first.",
        );
        assert!(
            reg.lock().unwrap().session_of(&coord).unwrap().design_first,
            "the line shows"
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
        };
        let held = reg
            .lock()
            .unwrap()
            .launch_as(Some(&me), start.clone(), false)
            .err()
            .unwrap();
        assert_eq!(held, notes::DESIGN_HOLD);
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
            .handle(Request::Answer {
                item: card.id,
                answer: crate::queue::Answer::Choose { index: 0 },
                confirmed: true,
            })
            .unwrap();
        let d = notes::view(&proj).unwrap().decisions;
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
            ask("direction", "", None),
        ));
        assert_eq!(refused.unwrap_err(), crate::ledger::RULES_USER_ONLY);
        text(crate::ledger::dispatch(
            &reg,
            None,
            ask("direction", "", Some(&proj)),
        ))
        .unwrap();
        assert!(!reg.lock().unwrap().session_of(&coord).unwrap().design_first);
        assert_eq!(
            notes::view(&proj).unwrap().decisions.last().unwrap().text,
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
        let first = turn_over(
            &reg,
            &log,
            How::Now,
            "turn budget as coordinator",
            &note,
            &proj,
        )
        .unwrap()
        .expect("took over");
        assert!(matches!(
            crate::team::turnover::shown(&home, &first.session.id),
            Some(Turnover::TookOver {
                notes_started: true,
                ..
            })
        ));
        let v = notes::view(&proj).unwrap();
        assert_eq!(
            v.progress[0].text,
            "Handover 1 · checked · 1 task carried over"
        );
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
            notes::view(&proj).unwrap().progress[0].text,
            "Handover 2 · checked · 1 task carried over"
        );
    });
    notes::forget(&home);
    cleanup(reg, home, proj);
}
