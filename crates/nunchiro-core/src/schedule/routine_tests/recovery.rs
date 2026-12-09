use super::super::routine::{
    Action, AlongsideStore, InputSource, KeyedItem, TickDecision, WakeReason, commit_after_start,
    commit_run, eval_before_start, evaluate_tick, hash_items, load_state, state_path,
};
use super::super::{Entry, Outcome, fire};
use super::{MapFetcher, known, make_run, sample_cfg, temp_home};
use crate::api::{Reply, Request};
use crate::pressure::Who;
use crate::queue::OwnerAsk;
use crate::sessions::Sessions;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

fn item(source: InputSource, id: &str, payload: serde_json::Value) -> KeyedItem {
    KeyedItem {
        id: id.into(),
        source,
        payload,
    }
}

fn no_sessions(registry: &Mutex<Sessions>) -> bool {
    matches!(
        registry.lock().unwrap().handle(Request::List).unwrap(),
        Reply::Snapshot { sessions, .. } if sessions.is_empty()
    )
}

fn setup_corrupt_state_routine(name: &str) -> (PathBuf, Sessions, Entry) {
    let utc = |_: i64| 0;
    let dir = temp_home(name);
    let mut core = Sessions::open(&dir).unwrap();
    let t_add = 1_700_000_000_000u64;
    let entry = core
        .schedules
        .add(
            make_run(&dir),
            "08:00".into(),
            true,
            None,
            &known(&dir),
            t_add,
            &utc,
        )
        .unwrap();
    let cfg = sample_cfg(&entry.id, vec![InputSource::Outbox]);
    let mut store = AlongsideStore::load(&dir).unwrap();
    store.upsert(cfg).unwrap();

    let st_path = state_path(&dir, &entry.id).unwrap();
    std::fs::create_dir_all(st_path.parent().unwrap()).unwrap();
    std::fs::write(&st_path, b"{").unwrap();
    (dir, core, entry)
}

#[test]
fn corrupt_state_scheduled_fire_records_failed_and_raises_card() {
    let utc = |_: i64| 0;
    let (dir, core, entry) = setup_corrupt_state_routine("corrupt-state-card");
    let due_ms = entry.next_ms;
    let registry = Mutex::new(core);
    let stopping = AtomicBool::new(false);

    let results = fire(&registry, &stopping, due_ms, &utc);
    assert_eq!(results.len(), 1);
    assert!(results[0].is_err());
    assert!(no_sessions(&registry));

    let locked = registry.lock().unwrap();
    let list = locked.schedules.list().unwrap();
    assert_eq!(
        list[0].last.as_ref().unwrap().result,
        Some(Outcome::Failed),
        "corrupt state on scheduled tick must record Outcome::Failed"
    );
    let has_card = locked.queue.owner_items().iter().any(|item| {
        matches!(
            &item.owner,
            Some(OwnerAsk::Schedule {
                change,
                id: Some(id),
                ..
            }) if change == "failed" && id == &entry.id
        )
    });
    assert!(has_card, "corrupt state must raise a failed-run card");
    drop(locked);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_state_owner_forced_run_proceeds_from_empty_baseline() {
    let (dir, core, entry) = setup_corrupt_state_routine("corrupt-state-force");
    let due_ms = entry.next_ms;
    let registry = Mutex::new(core);

    let prep = eval_before_start(&registry, &entry, due_ms, Who::Window)
        .expect("owner-forced run must succeed despite corrupt state")
        .expect("owner-forced run must wake instead of skipping");
    assert!(prep.pending_state.is_some());
    assert!(
        prep.entry
            .run
            .task
            .as_deref()
            .is_some_and(|t| t.contains("owner_forced"))
    );
    commit_after_start(&prep);
    assert!(
        load_state(&dir, &entry.id).is_ok(),
        "committing owner-forced run must replace corrupt state with valid baseline"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_state_surfaces_load_error_in_status_and_list() {
    let (dir, mut core, entry) = setup_corrupt_state_routine("corrupt-state-status");

    let status_reply = core
        .handle(Request::Routine {
            action: Action::Status {
                entry_id: entry.id.clone(),
            },
        })
        .unwrap();
    let status_json = serde_json::to_value(&status_reply).unwrap();
    assert!(
        status_json["routines"][0]["state"]["state_error"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "routine status must surface state load error: {status_json}"
    );

    let list_reply = core
        .handle(Request::Routine {
            action: Action::List,
        })
        .unwrap();
    let list_json = serde_json::to_value(&list_reply).unwrap();
    assert!(
        list_json["routines"][0]["state"]["state_error"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "routine list must surface state load error: {list_json}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn per_source_cap_tracks_dropped_count_in_hash_and_appendix() {
    let dir = temp_home("cap-dropped-count");
    let cfg = sample_cfg("rcap", vec![InputSource::Digest]);
    let t0 = 1_700_000_000_000u64;

    let make_items = |n: usize| -> Vec<KeyedItem> {
        (0..n)
            .map(|i| {
                item(
                    InputSource::Digest,
                    &format!("item-{i:04}"),
                    json!({"v": i}),
                )
            })
            .collect()
    };
    let items_105 = make_items(105);
    let items_106 = make_items(106);

    assert_ne!(
        hash_items(&items_105),
        hash_items(&items_106),
        "input hash must include dropped item count past per-source cap"
    );

    let f105 = MapFetcher::new().ok(InputSource::Digest, items_105);
    let TickDecision::Wake {
        prompt_appendix,
        pending_state,
        ..
    } = evaluate_tick(&dir, &cfg, &f105, t0, false).unwrap()
    else {
        panic!("expected baseline wake");
    };
    assert!(
        prompt_appendix.contains("5 items not tracked"),
        "appendix must report dropped item count: {prompt_appendix}"
    );
    commit_run(&dir, &pending_state).unwrap();

    // Unchanged 105 items still Stage-1 skips cleanly.
    let skip = evaluate_tick(&dir, &cfg, &f105, t0 + 60_000, false).unwrap();
    assert!(matches!(skip, TickDecision::Skip { .. }));

    // Adding a 106th item past the cap changes the dropped count and wakes.
    let f106 = MapFetcher::new().ok(InputSource::Digest, items_106);
    let wake = evaluate_tick(&dir, &cfg, &f106, t0 + 120_000, false).unwrap();
    match wake {
        TickDecision::Wake {
            reason,
            prompt_appendix,
            ..
        } => {
            assert_eq!(reason, WakeReason::DiffChanged);
            assert!(
                prompt_appendix.contains("6 items not tracked"),
                "appendix must report updated dropped item count: {prompt_appendix}"
            );
        }
        other => panic!("expected wake when dropped count increases, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}
