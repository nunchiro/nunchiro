use super::super::routine::{
    AlongsideConfig, AlongsideStore, InputSource, KeyedItem, LastCheckOutcome, SKIPPED_UNCHANGED,
    TickDecision, WakeReason, commit_run, diff_output_items, evaluate_tick, hash_items, load_state,
    should_notify, sidecar_path,
};
use super::super::{Outcome, fire};
use super::{MapFetcher, known, make_run, sample_cfg, temp_home};
use crate::api::{Reply, Request};
use crate::sessions::Sessions;
use serde_json::json;
use std::path::Path;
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

fn seed_calendar_baseline(dir: &Path, cfg: &AlongsideConfig, t0: u64) {
    let base = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![item(InputSource::Digest, "t1", json!({"title": "Ship"}))],
        )
        .ok(
            InputSource::CalendarToday,
            vec![
                item(
                    InputSource::CalendarToday,
                    "ev1",
                    json!({"title": "Standup"}),
                ),
                item(InputSource::CalendarToday, "ev2", json!({"title": "Demo"})),
            ],
        );
    let TickDecision::Wake { pending_state, .. } =
        evaluate_tick(dir, cfg, &base, t0, false).unwrap()
    else {
        panic!("expected baseline wake");
    };
    commit_run(dir, &pending_state).unwrap();
}

#[test]
fn stage1_canonical_hash_is_order_independent_and_skips_with_zero_tokens() {
    let dir = temp_home("stage1-skip");
    let cfg = sample_cfg("r001", vec![InputSource::Digest, InputSource::Loops]);

    let t0 = 1_700_000_000_000u64;
    let f1 = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![item(InputSource::Digest, "a", json!({"b": 2, "a": 1}))],
        )
        .ok(
            InputSource::Loops,
            vec![item(
                InputSource::Loops,
                "l1",
                json!({"who": "Sam", "what": "reply"}),
            )],
        );

    // Tick 1: initial baseline wakes the seat.
    let d1 = evaluate_tick(&dir, &cfg, &f1, t0, false).unwrap();
    let (h1, pending) = match d1 {
        TickDecision::Wake {
            reason,
            input_hash,
            pending_state,
            ..
        } => {
            assert_eq!(reason, WakeReason::InitialBaseline);
            (input_hash, pending_state)
        }
        other => panic!("expected initial wake, got {other:?}"),
    };
    commit_run(&dir, &pending).unwrap();

    // Reordered JSON object keys & swapped item order produce the exact same canonical hash.
    let h_reordered = hash_items(&[
        item(
            InputSource::Loops,
            "l1",
            json!({"what": "reply", "who": "Sam"}),
        ),
        item(InputSource::Digest, "a", json!({"a": 1, "b": 2})),
    ]);
    assert_eq!(h1, h_reordered);

    // Tick 2 (1 hour later, identical inputs with different key order): Stage-1 0-token skip!
    let f2 = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![item(InputSource::Digest, "a", json!({"a": 1, "b": 2}))],
        )
        .ok(
            InputSource::Loops,
            vec![item(
                InputSource::Loops,
                "l1",
                json!({"what": "reply", "who": "Sam"}),
            )],
        );
    let d2 = evaluate_tick(&dir, &cfg, &f2, t0 + 3_600_000, false).unwrap();
    assert!(matches!(d2, TickDecision::Skip { .. }));
    let st = load_state(&dir, &cfg.entry_id).unwrap();
    assert_eq!(st.skipped_runs, 1);
    assert_eq!(st.woken_runs, 1);
    assert_eq!(st.last_checked_at, Some(t0 + 3_600_000));
    assert_eq!(st.last_outcome, Some(LastCheckOutcome::SkippedUnchanged));

    // Tick 3 (24 hours later = min_force_hours): wakes even though hash is unchanged!
    let d3 = evaluate_tick(&dir, &cfg, &f2, t0 + 24 * 3_600_000, false).unwrap();
    match d3 {
        TickDecision::Wake { reason, .. } => assert_eq!(reason, WakeReason::MinForceElapsed),
        other => panic!("expected min_force_hours wake, got {other:?}"),
    }

    // Tick 4 (backward clock jump): fails closed by waking instead of skipping forever.
    let d4 = evaluate_tick(&dir, &cfg, &f2, t0 - 10_000, false).unwrap();
    match d4 {
        TickDecision::Wake { reason, .. } => assert_eq!(reason, WakeReason::MinForceElapsed),
        other => panic!("expected clock-jump wake, got {other:?}"),
    }

    // Tick 5 (owner manual force within window): wakes with OwnerForced.
    let d5 = evaluate_tick(&dir, &cfg, &f2, t0 + 60_000, true).unwrap();
    match d5 {
        TickDecision::Wake { reason, .. } => assert_eq!(reason, WakeReason::OwnerForced),
        other => panic!("expected owner force wake, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage2_partial_fetch_preserves_stale_items_without_false_removals() {
    let dir = temp_home("stage2-partial");
    let cfg = sample_cfg(
        "r002",
        vec![InputSource::Digest, InputSource::CalendarToday],
    );
    let t0 = 1_700_000_000_000u64;
    seed_calendar_baseline(&dir, &cfg, t0);

    // Case A: Calendar fails, Digest unchanged -> ZERO false removals, skips & records stale source!
    let fail_unchanged = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![item(InputSource::Digest, "t1", json!({"title": "Ship"}))],
        )
        .err(InputSource::CalendarToday, "calendar helper timed out");
    let d_skip = evaluate_tick(&dir, &cfg, &fail_unchanged, t0 + 600_000, false).unwrap();
    match d_skip {
        TickDecision::Skip { stale_sources, .. } => {
            assert_eq!(stale_sources.len(), 1);
            assert_eq!(stale_sources[0].source, InputSource::CalendarToday);
        }
        other => panic!("expected skip with stale preservation, got {other:?}"),
    }
    let st = load_state(&dir, &cfg.entry_id).unwrap();
    assert_eq!(st.items.len(), 3, "cached calendar items must be preserved");
    assert_eq!(st.last_outcome, Some(LastCheckOutcome::SkippedWithStale));

    // Case B: Calendar still fails, Digest adds t2 and modifies t1 -> wakes with diff + stale notice,
    // and ZERO false removals for ev1/ev2!
    let fail_with_diff = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![
                item(InputSource::Digest, "t1", json!({"title": "Ship v2"})),
                item(InputSource::Digest, "t2", json!({"title": "Review"})),
            ],
        )
        .err(InputSource::CalendarToday, "calendar helper timed out");
    let d_wake = evaluate_tick(&dir, &cfg, &fail_with_diff, t0 + 1_200_000, false).unwrap();
    match d_wake {
        TickDecision::Wake {
            reason,
            diff,
            prompt_appendix,
            pending_state,
            ..
        } => {
            assert_eq!(reason, WakeReason::DiffChanged);
            assert_eq!(diff.added.len(), 1);
            assert_eq!(diff.changed.len(), 1);
            assert!(
                diff.removed.is_empty(),
                "stale source must never emit false removals"
            );
            assert_eq!(diff.stale_sources.len(), 1);
            assert!(prompt_appendix.contains("calendar:today"));
            assert!(prompt_appendix.contains("stale source"));
            assert_eq!(pending_state.items.len(), 4);
            commit_run(&dir, &pending_state).unwrap();
        }
        other => panic!("expected diff wake, got {other:?}"),
    }

    // Case C: Calendar recovers and removes ev2 -> real removal is now detected!
    let recovered = MapFetcher::new()
        .ok(
            InputSource::Digest,
            vec![
                item(InputSource::Digest, "t1", json!({"title": "Ship v2"})),
                item(InputSource::Digest, "t2", json!({"title": "Review"})),
            ],
        )
        .ok(
            InputSource::CalendarToday,
            vec![item(
                InputSource::CalendarToday,
                "ev1",
                json!({"title": "Standup"}),
            )],
        );
    let d_rec = evaluate_tick(&dir, &cfg, &recovered, t0 + 1_800_000, false).unwrap();
    match d_rec {
        TickDecision::Wake { diff, .. } => {
            assert_eq!(diff.removed.len(), 1);
            assert_eq!(diff.removed[0].id, "ev2");
            assert!(diff.stale_sources.is_empty());
        }
        other => panic!("expected recovery diff wake, got {other:?}"),
    }

    // Stage-2 output diff / notification gate: empty diff + 0 needs_you -> no notification.
    let out_a = vec![item(InputSource::Digest, "p1", json!({"ok": true}))];
    let empty_diff = diff_output_items(&out_a, &out_a);
    assert!(!should_notify(&empty_diff, 0));
    assert!(should_notify(&empty_diff, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn schedule_fire_zero_token_skip_and_tampered_sidecar_fail_closed() {
    let utc = |_: i64| 0;
    let dir = temp_home("fire-e2e");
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
    store.upsert(cfg.clone()).unwrap();

    // Seed baseline state matching empty outbox so the due tick is unchanged and skips with 0 tokens.
    let empty_fetcher = MapFetcher::new().ok(InputSource::Outbox, vec![]);
    let TickDecision::Wake { pending_state, .. } =
        evaluate_tick(&dir, &cfg, &empty_fetcher, entry.next_ms - 60_000, false).unwrap()
    else {
        panic!("expected baseline");
    };
    commit_run(&dir, &pending_state).unwrap();

    let due_ms = entry.next_ms;
    let registry = Mutex::new(core);
    let stopping = AtomicBool::new(false);

    // Fire due tick -> 0-token skip: zero sessions launched, Outcome::Skipped recorded!
    let results = fire(&registry, &stopping, due_ms, &utc);
    assert_eq!(results, vec![Err(SKIPPED_UNCHANGED.to_string())]);
    assert!(
        no_sessions(&registry),
        "skipped routine must spawn zero sessions"
    );
    let list = registry.lock().unwrap().schedules.list().unwrap();
    let last = list[0].last.as_ref().unwrap();
    assert_eq!(last.result, Some(Outcome::Skipped));
    assert!(last.session.is_none());

    // Tamper alongside.json -> next due tick MUST fail closed with Outcome::Failed and 0 sessions!
    std::fs::write(
        sidecar_path(&dir),
        b"{\"version\":1,\"entries\":[],\"file_seal\":\"bad\"}",
    )
    .unwrap();
    let next_due = list[0].next_ms;
    let results2 = fire(&registry, &stopping, next_due, &utc);
    assert_eq!(results2.len(), 1);
    assert!(results2[0].is_err());
    assert!(no_sessions(&registry));
    let list2 = registry.lock().unwrap().schedules.list().unwrap();
    assert_eq!(
        list2[0].last.as_ref().unwrap().result,
        Some(Outcome::Failed)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
