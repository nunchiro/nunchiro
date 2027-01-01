//! The work modes are gone. What an older version stored of them starts nothing, asks nothing and stays as it was; two
//! limits of it hold (`old_mode_tests.rs`), and the owner clears it with one word.
use super::*;
use crate::api::Reply;
use serde_json::{Value, json};

const GONE: &str =
    "Work modes are gone. The only word is interactive: it clears an old mode of this project.";

fn on_disk(home: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(home.join("ledger.json")).unwrap()).unwrap()
}
/// Changes the stored ledger as an older version may have left it, with words that this build has no type for.
fn store(home: &Path, change: impl FnOnce(&mut Value)) {
    let mut ledger = on_disk(home);
    change(&mut ledger);
    std::fs::write(home.join("ledger.json"), ledger.to_string()).unwrap();
}
fn store_mode(home: &Path, word: Option<&str>, rows: &Value) {
    store(home, |ledger| {
        let place = &mut ledger["places"][home.to_str().unwrap()];
        place["profile"] = json!(word);
        place["policy"] = rows.clone();
    });
}
fn stored_mode(home: &Path) -> (Value, Value) {
    let place = &on_disk(home)["places"][home.to_str().unwrap()];
    (place["profile"].clone(), place["policy"].clone())
}
/// A task request of the owner, or of the session `by`: its text, or what else came.
fn request(core: &Mutex<Sessions>, home: &Path, op: &str, text: &str, by: Option<&str>) -> String {
    let ask = json!({"op": "task", "operation": op, "text": text, "project": home});
    let caller = by.map(|id| crate::grants::Caller {
        id: id.into(),
        project: home.into(),
    });
    let ask = serde_json::from_value(ask).unwrap();
    match crate::ledger::dispatch(core, caller.as_ref(), ask) {
        Ok(Reply::Text { text }) => text,
        Err(why) => why,
        Ok(other) => format!("{other:?}"),
    }
}
fn watched(core: Sessions, home: &Path) -> Sessions {
    let registry = Mutex::new(core);
    let now = queue::now_ms();
    for pass in 0..2 {
        crate::liveness::live::watch_once(&registry, home, now + pass * 30_000);
    }
    registry.into_inner().unwrap()
}

/// An older version stopped a writer just before the update. Its mark stands for the two minutes in which that version
/// waited, counted from the stop, also over a start of the core. Then it goes, and one card says that nobody goes on.
#[test]
fn an_old_replacement_ends_with_one_card_after_its_two_minutes() {
    let stopped = queue::now_ms();
    let waits = json!({"old": "gone-session", "name": "Builder", "at": stopped});
    let mark = |task: &mut Value| task["replacing"] = waits.clone();
    let (home, mut core, _, _) = seated("interactive");
    store(&home, |ledger| mark(&mut ledger["tasks"][0]));
    let sessions = core.entries.len();
    for (after, ends) in [(119_999, false), (120_000, true), (150_000, true)] {
        if after == 120_000 {
            let _ = core.handle(crate::api::Request::Stop);
            drop(core);
            core = Sessions::open(&home).unwrap();
        }
        let registry = Mutex::new(core);
        // The refusals have a pass of their own, which can come first. The mark stands until the watch comes to it.
        let stood = on_disk(&home)["tasks"][0]["replacing"].clone();
        crate::policy::refuse_due(&registry, &home, stopped + after);
        assert_eq!(on_disk(&home)["tasks"][0]["replacing"], stood, "{after} ms");
        crate::liveness::live::watch_once(&registry, &home, stopped + after);
        core = registry.into_inner().unwrap();
        assert_eq!(core.entries.len(), sessions, "{after} ms: nothing starts");
        let task = on_disk(&home)["tasks"][0].clone();
        assert_eq!(task["replacing"].is_null(), ends, "{after} ms");
        let says = task["ask"]["text"].as_str().unwrap_or_default();
        assert_eq!(
            says.contains("Builder was stopped"),
            ends,
            "{after} ms: {says}"
        );
        assert_eq!(says.contains("no replacement started"), ends, "{says}");
        let cards = core.queue.owner_items().len();
        assert_eq!(cards, usize::from(ends), "{after} ms");
    }
    done(core, home);
}

/// The user works on the task, or it is closed: the mark goes, and nobody is asked. An open question stays as it is.
#[test]
fn an_old_replacement_asks_nothing_where_nobody_waits_for_it() {
    for case in ["held by the user", "closed", "asks already"] {
        let (home, core, _, task) = seated("interactive");
        let ledger = crate::ledger::Ledger::open(&home);
        let registry = Mutex::new(core);
        if case == "asks already" {
            let ask = crate::ledger::Ask::new("ask-1", "Which one?", vec![], "seat", 1);
            let ask = ask.unwrap();
            ledger
                .change_task_with_wakes(&task, |t, _| t.set_ask(ask.clone()).map(|()| true))
                .unwrap();
        }
        store(&home, |ledger| {
            let task = &mut ledger["tasks"][0];
            task["replacing"] =
                json!({"old": "gone-session", "name": "Builder", "at": queue::now_ms()});
            match case {
                "closed" => task["closed"] = json!({"how": "done", "at": 2}),
                "held by the user" => {
                    task["custody"] = json!({"holder": "owner", "since": 1, "by": "user"})
                }
                _ => {}
            }
        });
        let before = on_disk(&home)["tasks"][0]["ask"].clone();
        crate::policy::give_up(&registry, &home, queue::now_ms() + 120_000);
        let after = &on_disk(&home)["tasks"][0];
        assert_eq!(after["replacing"], Value::Null, "{case}");
        assert_eq!(after["ask"], before, "{case}");
        done(registry.into_inner().unwrap(), home);
    }
}

/// The user takes the task, or closes it, after the pass has read the list. Nobody asks them about it then.
#[test]
fn an_old_replacement_asks_nothing_about_a_task_that_the_user_took_meanwhile() {
    for closes in [false, true] {
        let (home, core, _, task) = seated("interactive");
        store(&home, |ledger| {
            ledger["tasks"][0]["replacing"] =
                json!({"old": "gone-session", "name": "Builder", "at": queue::now_ms()});
        });
        let ledger = crate::ledger::Ledger::open(&home);
        let listed = ledger.list().unwrap().remove(0);
        store(&home, |ledger| {
            let task = &mut ledger["tasks"][0];
            if closes {
                task["closed"] = json!({"how": "done", "at": 2});
            } else {
                task["custody"] = json!({"holder": "owner", "since": 2, "by": "user"});
            }
        });
        let registry = Mutex::new(core);
        crate::policy::give_up_on(&registry, &ledger, &listed, queue::now_ms() + 120_000).unwrap();
        let now = &on_disk(&home)["tasks"][0];
        assert_eq!(now["id"], task);
        assert_eq!(now["replacing"], Value::Null, "closes: {closes}");
        assert_eq!(now["ask"], Value::Null, "closes: {closes}");
        let core = registry.into_inner().unwrap();
        assert!(core.queue.owner_items().is_empty(), "closes: {closes}");
        done(core, home);
    }
}

/// The core goes down before the card is there: the question is stored with the end of the mark, in one write.
#[test]
fn an_old_replacement_ends_together_with_its_question() {
    let (home, core, _, _) = seated("interactive");
    let stopped = queue::now_ms();
    store(&home, |ledger| {
        ledger["tasks"][0]["replacing"] =
            json!({"old": "gone-session", "name": "Builder", "at": stopped});
    });
    let registry = Mutex::new(core);
    // Nothing that needs the sessions works any more.
    let broken = std::thread::scope(|s| {
        let held = s.spawn(|| {
            let held = registry.lock().unwrap();
            assert!(held.stopped(), "the core goes down");
        });
        held.join().is_err()
    });
    assert!(broken && registry.is_poisoned());
    crate::policy::give_up(&registry, &home, stopped + 120_000);
    let task = &on_disk(&home)["tasks"][0];
    assert_eq!(task["replacing"], Value::Null);
    let says = task["ask"]["text"].as_str().unwrap_or_default();
    assert!(says.contains("Builder was stopped"), "{says}");
    done(
        registry.into_inner().unwrap_or_else(|e| e.into_inner()),
        home,
    );
}

/// The work is settled, which set off a review or the close of a seat. The open breaker keeps a version that still acts
/// from starting an agent in this test: it counts its try on the task.
#[test]
fn a_stored_mode_or_row_starts_nothing() {
    let rows = json!([{"on": "settled", "act": "close_seat"}]);
    for (word, rows) in [
        (Some("classic"), json!([])),
        (Some("unattended"), json!([])),
        (None, rows),
    ] {
        let (home, core, id, task) = seated("interactive");
        crate::ledger::Ledger::open(&home)
            .change_task_with_wakes(&task, |t, _| {
                let done = crate::ledger::SignalOutcome::Done;
                t.set_signal(crate::ledger::Signal::new(&id, done, None, "done", 10));
                t.watch.breaker_open = true;
                Ok(true)
            })
            .unwrap();
        store_mode(&home, word, &rows);
        let sessions = core.entries.len();
        let core = watched(core, &home);
        assert_eq!(core.entries.len(), sessions, "{word:?}");
        assert!(core.seat_facts(&id).live, "{word:?}");
        let counts = &on_disk(&home)["tasks"][0]["policy"];
        assert_eq!(*counts, Value::Null, "{word:?} acted");
        done(core, home);
    }
}

#[test]
fn an_unknown_stored_row_does_not_break_the_ledger() {
    let (home, core, _, _) = seated("interactive");
    let rows = json!([{"on": "pr_opened", "act": "merge", "if": "night"}, "a word"]);
    let counts = json!([{"odd": true}]);
    store_mode(&home, Some("night"), &rows);
    store(&home, |ledger| {
        ledger["tasks"][0]["policy"] = counts.clone();
    });
    let ledger = crate::ledger::Ledger::open(&home);
    assert_eq!(ledger.list().map(|all| all.len()), Ok(1));
    ledger.make(&home, None, "New", &[], false, 9).unwrap();
    assert_eq!(stored_mode(&home), (json!("night"), rows));
    let task = &on_disk(&home)["tasks"][0];
    assert_eq!(task["policy"], counts);
    done(core, home);
}

/// A ledger from before the markers keeps its careful values, and no longer gets a mode.
#[test]
fn a_ledger_from_before_the_markers_gets_no_mode() {
    let (home, core, _, _) = seated("interactive");
    store(&home, |ledger| {
        let ledger = ledger.as_object_mut().unwrap();
        for gone in ["classic_migrated", "defaults_v3_migrated", "places"] {
            ledger.remove(gone);
        }
        ledger.insert(
            "places".into(),
            json!({"/q": {"way": "team", "seats": "ask"}}),
        );
    });
    let ledger = crate::ledger::Ledger::open(&home);
    for place in [home.as_path(), Path::new("/q")] {
        let rules = ledger.place(place);
        assert_eq!((rules.way.as_str(), rules.seats.as_str()), ("team", "ask"));
        assert_eq!(rules.profile, None, "{}", place.display());
    }
    done(core, home);
}

#[test]
fn only_interactive_is_accepted_and_clears_word_and_rows() {
    let (home, core, id, _) = seated("interactive");
    let core = Mutex::new(core);
    let rows = json!([{"on": "settled", "act": "close_seat"}]);
    store_mode(&home, Some("unattended"), &rows);
    let kept = (json!("unattended"), rows);
    for word in ["unattended", "classic", "night", ""] {
        let said = request(&core, &home, "profile", word, None);
        assert_eq!(said, GONE, "{word:?}");
        assert_eq!(stored_mode(&home), kept, "{word:?}");
    }
    let refused = request(&core, &home, "profile", "interactive", Some(&id));
    assert_eq!(refused, crate::ledger::RULES_USER_ONLY);
    assert_eq!(stored_mode(&home), kept, "an agent cleared it");
    let said = request(&core, &home, "profile", "interactive", None);
    assert!(said.starts_with("Cleared."), "{said}");
    assert_eq!(stored_mode(&home), (Value::Null, Value::Null));
    done(core.into_inner().unwrap(), home);
}

#[test]
fn the_clear_names_only_what_ends() {
    let proof = "This project no longer asks for the core's proof at each close; a single change can still need it.";
    let time = "Requests that nobody answers now wait without a time limit.";
    let old = Some("unattended");
    for (word, own_time, own_proof, auto, says) in [
        (old, None, false, true, format!("Cleared. {proof} {time}")),
        (
            old,
            Some(0),
            false,
            true,
            format!("Cleared. {proof} {time}"),
        ),
        (old, Some(15), false, true, format!("Cleared. {proof}")),
        (old, None, true, true, format!("Cleared. {time}")),
        (old, None, false, false, format!("Cleared. {proof}")),
        (old, Some(15), true, true, "Cleared. No limit ends.".into()),
        (
            Some("classic"),
            None,
            false,
            true,
            "Cleared. No limit ends.".into(),
        ),
        (
            None,
            None,
            false,
            true,
            "This project has no old mode.".into(),
        ),
    ] {
        let (home, core, _, _) = seated("interactive");
        crate::ledger::Ledger::open(&home)
            .set_rule(&home, |p| {
                (p.deny_after_min, p.auto) = (own_time, auto);
                p.proof = if own_proof { "core" } else { "claim" }.into();
                Ok(())
            })
            .unwrap();
        store_mode(&home, word, &json!([]));
        let core = Mutex::new(core);
        let said = request(&core, &home, "profile", "interactive", None);
        assert_eq!(said, says, "{word:?} {own_time:?} {own_proof} {auto}");
        done(core.into_inner().unwrap(), home);
    }
}

#[test]
fn policy_list_shows_the_refusal_time_the_proof_rule_and_their_source() {
    let clears = "\"nunchiro task profile interactive\" clears it";
    let none =
        "the project asks for no core receipt at each close; a single change can still need one";
    let needs = "an agent's close needs the core's receipt (proof core)";
    let refused = |min| {
        format!("a waiting permission or outward request is refused after {min} min, never allowed")
    };
    let nothing = "nothing is refused by time";
    let auto_off = format!("{nothing}: auto-advance is off");
    let watch_off = format!("{nothing}: the watch is off (orch.kernel)");
    let both = format!("both come from the old mode unattended; {clears}");
    let only = |what: &str| format!("the {what} comes from the old mode unattended; {clears}");
    let old = Some("unattended");
    for (word, own_time, own_proof, auto, off, lines) in [
        (
            old,
            None,
            false,
            true,
            false,
            vec![refused(10), needs.into(), both],
        ),
        (
            old,
            Some(15),
            false,
            true,
            false,
            vec![refused(15), needs.into(), only("proof rule")],
        ),
        (
            old,
            None,
            true,
            true,
            false,
            vec![refused(10), needs.into(), only("refusal time")],
        ),
        (
            old,
            Some(15),
            true,
            true,
            false,
            vec![refused(15), needs.into()],
        ),
        (
            old,
            None,
            false,
            false,
            false,
            vec![auto_off, needs.into(), only("proof rule")],
        ),
        (
            old,
            None,
            false,
            true,
            true,
            vec![watch_off, needs.into(), only("proof rule")],
        ),
        (
            Some("classic"),
            None,
            false,
            true,
            false,
            vec![nothing.into(), none.into()],
        ),
        (
            None,
            None,
            false,
            true,
            false,
            vec![nothing.into(), none.into()],
        ),
    ] {
        let (home, mut core, id, _) = seated("interactive");
        crate::ledger::Ledger::open(&home)
            .set_rule(&home, |p| {
                (p.deny_after_min, p.auto) = (own_time, auto);
                p.proof = if own_proof { "core" } else { "claim" }.into();
                Ok(())
            })
            .unwrap();
        store_mode(&home, word, &json!([]));
        if off {
            core.settings.features.insert(KERNEL.into(), json!("off"));
        }
        let core = Mutex::new(core);
        let list = request(&core, &home, "policy", "list", None);
        let want = format!("{}: {}", home.display(), lines.join("\n  "));
        assert_eq!(list, want);
        let agent = request(&core, &home, "policy", "list", Some(&id));
        assert_eq!(agent, crate::ledger::RULES_USER_ONLY);
        done(core.into_inner().unwrap(), home);
    }
}

/// The rows of the old work modes say nothing any more, whatever they are. What an older version stored of them stays.
#[test]
fn a_playbook_with_policy_rows_raises_no_card() {
    use crate::playbook::{approved, edited, path, read_text, written};
    let p = std::env::temp_dir().join(format!("ns-rows-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&p).unwrap();
    let row = r#"{"on": "turn_end_clean", "act": "review", "max": 3}"#;
    // As the ledger has it: every version writes `seats`. The playbook itself needs no line at all.
    let stored = format!(r#"{{"seats": "ask", "policy": [{row}]}}"#);
    let old = serde_json::from_str::<crate::ledger::Place>(&stored).unwrap();
    for rules in [crate::ledger::Place::default(), old] {
        written(&p, &p, &rules);
        let text = read_text(&p).unwrap();
        assert!(
            !text.contains("policy"),
            "the write leaves the rows out: {text}"
        );
        assert!(edited(&p, &rules).is_none(), "a file without rows");
        for edit in [
            format!("{text}\n[[policy]]\non = \"settled\"\nact = \"review\"\n"),
            format!("{text}\n[[policy]]\non = \"pr_opened\"\nact = \"merge\"\nif = \"night\"\n"),
            format!("policy = \"any\"\n{text}"),
        ] {
            std::fs::write(path(&p), &edit).unwrap();
            assert!(edited(&p, &rules).is_none(), "{edit}");
            assert_eq!(approved(&rules, &edit).unwrap(), rules);
        }
    }
    let _ = std::fs::remove_dir_all(p);
}
