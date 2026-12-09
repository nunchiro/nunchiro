//! Stage-1 0-token input hash + `min_force_hours`, Stage-2 keyed diff, and stale preservation.

use super::sidecar::{SKIPPED_UNCHANGED, hex_encode, load_state, save_state};
use super::{
    AlongsideConfig, ChangedItem, DiffCounts, InputSource, KeyedDiff, KeyedItem, LastCheckOutcome,
    RoutineState, SourceFetcher, StaleSource, TickDecision, WakeReason,
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const INPUT_HASH_DOMAIN: &[u8] = b"nunchiro-routine-input-v1\0";
const PROMPT_MAX_ITEMS: usize = 40;
const PROMPT_VALUE_MAX: usize = 240;

/// Recursively normalizes a JSON value so object keys are deterministically sorted.
pub fn canonicalize_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> = map
                .iter()
                .map(|(k, v)| (k, canonicalize_value(v)))
                .collect();
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_value).collect()),
        other => other.clone(),
    }
}

/// Normalizes and sorts keyed items by `(source, id)` into a deterministic list.
pub fn normalize_items(items: &[KeyedItem]) -> Vec<KeyedItem> {
    let mut map: BTreeMap<(InputSource, String), Value> = BTreeMap::new();
    for item in items {
        map.insert(
            (item.source, item.id.clone()),
            canonicalize_value(&item.payload),
        );
    }
    map.into_iter()
        .map(|((source, id), payload)| KeyedItem {
            id,
            source,
            payload,
        })
        .collect()
}

/// Deterministic canonical SHA-256 input hash over sorted normalized keyed items.
pub fn hash_items(items: &[KeyedItem]) -> String {
    let normalized = normalize_items(items);
    let body = serde_json::to_vec(&normalized).unwrap_or_default();
    let digest = Sha256::new()
        .chain_update(INPUT_HASH_DOMAIN)
        .chain_update(&body)
        .finalize();
    hex_encode(&digest)
}

/// Computes a Stage-2 keyed diff (`added`, `changed`, `removed`, `stale_sources`).
///
/// Any source present in `stale_sources` is excluded from removal/addition diffs so a transient
/// source failure never emits false removals for its preserved cached items.
pub fn diff_keyed_records(
    prev: &[KeyedItem],
    current: &[KeyedItem],
    stale_sources: &[StaleSource],
) -> KeyedDiff {
    let stale_set: BTreeSet<InputSource> = stale_sources.iter().map(|s| s.source).collect();
    let prev_map: BTreeMap<(InputSource, String), Value> = prev
        .iter()
        .map(|i| ((i.source, i.id.clone()), canonicalize_value(&i.payload)))
        .collect();
    let curr_map: BTreeMap<(InputSource, String), Value> = current
        .iter()
        .map(|i| ((i.source, i.id.clone()), canonicalize_value(&i.payload)))
        .collect();

    let mut diff = KeyedDiff {
        stale_sources: stale_sources.to_vec(),
        ..KeyedDiff::default()
    };
    for ((source, id), after) in &curr_map {
        if stale_set.contains(source) {
            continue;
        }
        match prev_map.get(&(*source, id.clone())) {
            None => diff.added.push(KeyedItem {
                id: id.clone(),
                source: *source,
                payload: after.clone(),
            }),
            Some(before) if before != after => diff.changed.push(ChangedItem {
                id: id.clone(),
                source: *source,
                before: before.clone(),
                after: after.clone(),
            }),
            Some(_) => {}
        }
    }
    for ((source, id), before) in &prev_map {
        if stale_set.contains(source) {
            continue;
        }
        if !curr_map.contains_key(&(*source, id.clone())) {
            diff.removed.push(KeyedItem {
                id: id.clone(),
                source: *source,
                payload: before.clone(),
            });
        }
    }
    diff
}

/// Stage-2 output/page keyed diff helper: empty diff with zero `needs_you` emits zero alerts.
pub fn diff_output_items(prev: &[KeyedItem], next: &[KeyedItem]) -> KeyedDiff {
    diff_keyed_records(prev, next, &[])
}

/// Returns true only when a Stage-2 output diff has changes or pending `needs_you` items.
pub fn should_notify(diff: &KeyedDiff, needs_you: usize) -> bool {
    !diff.is_empty_delta() || needs_you > 0
}

fn min_force_elapsed(
    last_completed_at: Option<u64>,
    now_ms: u64,
    min_force_hours: Option<u32>,
) -> bool {
    let Some(last) = last_completed_at else {
        return false;
    };
    // Backward clock jump fails closed so a routine never skips indefinitely.
    if now_ms < last {
        return true;
    }
    let Some(hours) = min_force_hours else {
        return false;
    };
    let threshold_ms = (hours as u64).saturating_mul(3_600_000);
    now_ms.saturating_sub(last) >= threshold_ms
}

/// Evaluates Stage-1 (0-token input hash + `min_force_hours`) and Stage-2 (keyed diff +
/// partial-fetch stale preservation) for one routine tick.
pub fn evaluate_tick(
    home: &Path,
    config: &AlongsideConfig,
    fetcher: &dyn SourceFetcher,
    now_ms: u64,
    force: bool,
) -> Result<TickDecision, String> {
    let mut prev = load_state(home, &config.entry_id)
        .unwrap_or_else(|_| RoutineState::empty(&config.entry_id));
    let (merged_items, stale_sources) = fetch_and_merge(&config.inputs, &prev.items, fetcher);
    let input_hash = hash_items(&merged_items);
    let is_initial = prev.last_completed_at.is_none();
    let force_elapsed = min_force_elapsed(prev.last_completed_at, now_ms, config.min_force_hours);

    // Stage-1 fast 0-token skip: all sources healthy, hash unchanged, within `min_force_hours`.
    if !force
        && !is_initial
        && stale_sources.is_empty()
        && prev.stale_sources.is_empty()
        && !force_elapsed
        && prev.last_input_hash.as_deref() == Some(input_hash.as_str())
    {
        return Ok(record_skip(home, &mut prev, now_ms, input_hash, vec![]));
    }

    // Stage-2 keyed diff over healthy sources; failed sources keep prior items as stale.
    let diff = diff_keyed_records(&prev.items, &merged_items, &stale_sources);
    let wake_reason = pick_wake_reason(force, is_initial, !diff.is_empty_delta(), force_elapsed);
    let Some(reason) = wake_reason else {
        return Ok(record_skip(
            home,
            &mut prev,
            now_ms,
            input_hash,
            stale_sources,
        ));
    };

    let pending_state = build_pending_state(
        &prev,
        now_ms,
        reason,
        &input_hash,
        merged_items,
        stale_sources,
        diff.counts(),
    );
    let prompt_appendix = format_diff_appendix(&diff, reason, config.page.as_deref());
    Ok(TickDecision::Wake {
        reason,
        input_hash,
        diff,
        prompt_appendix,
        pending_state: Box::new(pending_state),
    })
}

fn pick_wake_reason(
    force: bool,
    is_initial: bool,
    has_delta: bool,
    force_elapsed: bool,
) -> Option<WakeReason> {
    if force {
        Some(WakeReason::OwnerForced)
    } else if is_initial {
        Some(WakeReason::InitialBaseline)
    } else if has_delta {
        Some(WakeReason::DiffChanged)
    } else if force_elapsed {
        Some(WakeReason::MinForceElapsed)
    } else {
        None
    }
}

fn record_skip(
    home: &Path,
    prev: &mut RoutineState,
    now_ms: u64,
    input_hash: String,
    stale_sources: Vec<StaleSource>,
) -> TickDecision {
    prev.last_checked_at = Some(now_ms);
    prev.skipped_runs = prev.skipped_runs.saturating_add(1);
    prev.stale_sources = stale_sources.clone();
    prev.last_outcome = Some(if stale_sources.is_empty() {
        LastCheckOutcome::SkippedUnchanged
    } else {
        LastCheckOutcome::SkippedWithStale
    });
    let _ = save_state(home, prev);
    let reason = if stale_sources.is_empty() {
        format!("{SKIPPED_UNCHANGED}: inputs unchanged (0 tokens)")
    } else {
        format!(
            "{SKIPPED_UNCHANGED}: healthy inputs unchanged, {} stale source(s) preserved (0 tokens)",
            stale_sources.len()
        )
    };
    TickDecision::Skip {
        input_hash,
        stale_sources,
        reason,
    }
}

fn fetch_and_merge(
    inputs: &[InputSource],
    prev_items: &[KeyedItem],
    fetcher: &dyn SourceFetcher,
) -> (Vec<KeyedItem>, Vec<StaleSource>) {
    let mut merged = Vec::new();
    let mut stale_sources = Vec::new();
    let mut failed_set = BTreeSet::new();
    for &source in inputs {
        match fetcher.fetch(source) {
            Ok(mut items) => {
                for item in &mut items {
                    item.source = source;
                }
                merged.extend(items);
            }
            Err(reason) => {
                failed_set.insert(source);
                stale_sources.push(StaleSource {
                    source,
                    reason: sanitize_line(&reason, 160),
                });
            }
        }
    }
    // Partial-fetch stale preservation: retain prior cached items for every failed source.
    for item in prev_items {
        if failed_set.contains(&item.source) {
            merged.push(item.clone());
        }
    }
    (normalize_items(&merged), stale_sources)
}

fn build_pending_state(
    prev: &RoutineState,
    now_ms: u64,
    reason: WakeReason,
    input_hash: &str,
    merged_items: Vec<KeyedItem>,
    stale_sources: Vec<StaleSource>,
    diff_counts: DiffCounts,
) -> RoutineState {
    let outcome = match reason {
        WakeReason::InitialBaseline => LastCheckOutcome::WokeInitial,
        WakeReason::DiffChanged => LastCheckOutcome::WokeDiff,
        WakeReason::MinForceElapsed => LastCheckOutcome::WokeMinForce,
        WakeReason::OwnerForced => LastCheckOutcome::WokeForced,
    };
    let stored_hash = if stale_sources.is_empty() {
        Some(input_hash.to_string())
    } else {
        prev.last_input_hash.clone()
    };
    RoutineState {
        version: 1,
        entry_id: prev.entry_id.clone(),
        last_checked_at: Some(now_ms),
        last_completed_at: Some(now_ms),
        last_input_hash: stored_hash,
        skipped_runs: prev.skipped_runs,
        woken_runs: prev.woken_runs.saturating_add(1),
        last_outcome: Some(outcome),
        stale_sources,
        items: merged_items,
        last_diff_counts: Some(diff_counts),
    }
}

/// Persists `pending_state` after a woken seat has successfully launched.
pub fn commit_run(home: &Path, state: &RoutineState) -> Result<(), String> {
    save_state(home, state)
}

fn sanitize_line(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !crate::board::rights::hidden(c))
        .take(max_chars)
        .collect()
}

/// Builds a compact, fenced structured diff + stale-source block passed to a woken seat.
pub fn format_diff_appendix(diff: &KeyedDiff, reason: WakeReason, page: Option<&str>) -> String {
    let why = match reason {
        WakeReason::InitialBaseline => "initial_baseline",
        WakeReason::DiffChanged => "diff_changed",
        WakeReason::MinForceElapsed => "min_force_hours_elapsed",
        WakeReason::OwnerForced => "owner_forced",
    };
    let mut lines = vec![match page {
        Some(p) => format!("[Alongside routine diff · reason={why} · page={p}]"),
        None => format!("[Alongside routine diff · reason={why}]"),
    }];
    lines.push("<<<".into());
    let mut budget = PROMPT_MAX_ITEMS;
    for item in &diff.added {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let val = sanitize_line(&item.payload.to_string(), PROMPT_VALUE_MAX);
        lines.push(format!("+ [{}] {}: {val}", item.source.as_str(), item.id));
    }
    for item in &diff.changed {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let after = sanitize_line(&item.after.to_string(), PROMPT_VALUE_MAX);
        lines.push(format!("~ [{}] {}: {after}", item.source.as_str(), item.id));
    }
    for item in &diff.removed {
        if budget == 0 {
            break;
        }
        budget -= 1;
        lines.push(format!("- [{}] {}", item.source.as_str(), item.id));
    }
    if diff.is_empty_delta() {
        lines.push("(no item deltas; forced refresh)".into());
    }
    for stale in &diff.stale_sources {
        let why = sanitize_line(&stale.reason, 140);
        lines.push(format!(
            "! stale source [{}]: {why} (prior items preserved; do not treat as removed)",
            stale.source.as_str()
        ));
    }
    lines.push(">>>".into());
    lines.join("\n")
}
