//! What an older version stored of a work mode: the proof that it asks for at a close holds, and the data stays as it is.
use super::no_mode_tests::project;
use super::*;
use serde_json::{Value, json};
use std::path::PathBuf;

/// An old word asks for the core's proof as `proof = core` does, also with auto-advance off.
#[test]
fn an_old_unattended_place_still_needs_the_core_proof() {
    for (word, needs) in [
        (Some("unattended"), true),
        (Some(" unattended "), true),
        (Some("classic"), false),
        (Some("night"), false),
        (None, false),
    ] {
        for auto in [true, false] {
            let (home, repo, tree) = project("proof");
            let ledger = Ledger::open(&home);
            let rules = ledger.set_rule(&repo, |p| {
                (p.way, p.auto) = ("solo".into(), auto);
                p.profile = word.map(String::from);
                Ok(())
            });
            assert_eq!(rules.unwrap().proof, "claim", "no value of its own");
            let (task, _) = ledger.make(&repo, None, "Close", &[], false, 1).unwrap();
            ledger.attach(&task.id, &tree, 2).unwrap();
            let request = close::CloseRequest {
                task_id: &task.id,
                how: "done",
                is_owner: false,
                enforce_close_guard: true,
                caller_session: Some("lead"),
                caller_name: "Lead",
                receipt: None,
                now: 3,
            };
            let closed = close::close_item_with_hooks(
                &ledger,
                request,
                None,
                &|_| Default::default(),
                &|_| Ok(Default::default()),
            );
            let open = ledger.list().unwrap()[0].closed.is_none();
            let case = format!("{word:?}, auto {auto}");
            assert_eq!((closed.is_err(), open), (needs, needs), "{case}");
            if let Err(why) = closed {
                assert!(why.starts_with("proof_required"), "{case}: {why}");
            }
            std::fs::remove_dir_all(home).unwrap();
        }
    }
}

fn stored(name: &str, ledger: &Value) -> (PathBuf, Ledger) {
    let id = crate::store::new_id().unwrap();
    let home = std::env::temp_dir().join(format!("nunchiro-old-mode-{name}-{id}"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("ledger.json"), ledger.to_string()).unwrap();
    let ledger = Ledger::open(&home);
    (home, ledger)
}
fn on_disk(home: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(home.join("ledger.json")).unwrap()).unwrap()
}

/// An older version that runs again finds the word, the rows, their counts and a replacement that waits.
#[test]
fn an_old_word_and_its_rows_survive_a_save_unchanged() {
    let rows = json!([
        {"on": "turn_end_clean", "act": "review", "max": 3},
        {"on": "settled", "act": "close_seat"}
    ]);
    let counts = json!([{"rule": "turn_end_clean>review", "count": 2, "episode": "s1@abc"}]);
    let waits = json!({"old": "s1", "name": "Builder", "at": 5});
    let old = json!({
        "version": 1, "next": 2,
        "tasks": [{
            "id": "t1", "place": "/proj", "title": "Old", "created": 1, "updated": 1,
            "policy": counts, "replacing": waits
        }],
        "places": {
            "/proj": {"way": "team", "seats": "ask", "profile": " unattended ", "policy": rows}
        },
        "classic_migrated": true, "defaults_v3_migrated": true
    });
    let (home, ledger) = stored("save", &old);
    ledger
        .make(Path::new("/proj"), None, "New", &[], false, 9)
        .unwrap();
    let now = on_disk(&home);
    assert_eq!(now["tasks"].as_array().unwrap().len(), 2, "it was written");
    let place = &now["places"]["/proj"];
    assert_eq!(
        (&place["profile"], &place["policy"]),
        (&json!(" unattended "), &rows)
    );
    let task = &now["tasks"][0];
    assert_eq!((&task["policy"], &task["replacing"]), (&counts, &waits));
    for marker in ["classic_migrated", "defaults_v3_migrated"] {
        assert_eq!(now[marker], true, "{marker}");
    }
    std::fs::remove_dir_all(home).unwrap();
}

/// Without `seats: ask` such a place would start its workers in Auto, which is more than before.
#[test]
fn a_ledger_from_before_the_markers_keeps_seats_ask() {
    let old = json!({
        "version": 1, "next": 2,
        "tasks": [{"id": "t1", "place": "/proj", "title": "Old", "created": 1, "updated": 1}],
        "hosted": ["/seen"]
    });
    let (home, ledger) = stored("markers", &old);
    for written in [false, true] {
        for place in ["/proj", "/seen"] {
            let rules = ledger.try_place(Path::new(place)).unwrap();
            let kept = (rules.way.as_str(), rules.seats.as_str());
            assert_eq!(kept, ("team", "ask"), "{place}, written: {written}");
        }
        ledger
            .make(Path::new("/proj"), None, "New", &[], false, 9)
            .unwrap();
    }
    assert_eq!(on_disk(&home)["defaults_v3_migrated"], true);
    std::fs::remove_dir_all(home).unwrap();
}
