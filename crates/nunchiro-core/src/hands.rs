//! Layer 1 Bridges & `Nunchiro Hands.app` helper broker.
//!
//! Enforces:
//! - Unix socket peer code-signature verification (`peer_sig`) for `HelperNext` / `HelperDone`.
//! - Non-nested sibling bundle staging & LaunchServices launch (`stage`).
//! - `private` Reach for all Layer 1 free reads (`check_private_reach`).
//! - Exact-card Outbox + Effect State Machine (`outbox::effect`) for all 5 Layer 1 writes.
//! - Shortcut owner allowlist + SHA-256 content-hash pinning with automatic revocation (`shortcuts`).
pub mod broker;
pub mod peer_sig;
pub mod shortcuts;
pub mod stage;

use crate::caps::Reach;
use crate::outbox::effect::{EffectStore, ReconcileOutcome};
pub use nunchiro_wire::{
    HANDS_ALL_OPS, HANDS_PROTOCOL_VERSION, HandsRefusalCode, HandsReply, HandsReq,
};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// Signing channel determining helper bundle ID and Application Support staging folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Dev,
    Release,
    Rc,
}

/// Caller identity resolved at the Unix socket transport before entering the hands handler.
#[derive(Debug, Clone)]
pub struct HandsCaller {
    pub owner: bool,
    pub under_holder: bool,
    pub session_id: Option<String>,
    pub reach: Option<Reach>,
    pub outside_token: bool,
    pub peer_sig_ok: bool,
    pub peer_sig_err: Option<String>,
}

/// Staged effect metadata returned by `stage_effect_only`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedEffect {
    pub effect_id: String,
    pub resource: String,
    pub op: String,
    pub args_hash: String,
}

/// Fail-closed `private` Reach check for session callers performing Layer 1 bridge reads/writes.
pub fn check_private_reach(reach: Option<Reach>) -> Result<(), String> {
    match reach {
        Some(r) if r.private => Ok(()),
        _ => Err(HandsRefusalCode::ReachDenied
            .format("Layer 1 bridges require `private` Reach (fail-closed)")),
    }
}

fn check_owner_not_under_holder(caller: &HandsCaller) -> Result<(), String> {
    if caller.outside_token || !caller.owner || caller.session_id.is_some() {
        return Err(HandsRefusalCode::PermissionDenied.format("owner-only hands operation"));
    }
    if caller.under_holder {
        return Err(HandsRefusalCode::PermissionDenied
            .format("agent shell under a Nunchiro holder cannot invoke hands operations"));
    }
    Ok(())
}

fn check_bridge_caller(caller: &HandsCaller) -> Result<(), String> {
    if caller.outside_token {
        return Err(HandsRefusalCode::PermissionDenied
            .format("outside tokens cannot access Layer 1 bridges"));
    }
    if caller.owner && caller.session_id.is_none() {
        if caller.under_holder {
            return Err(HandsRefusalCode::PermissionDenied
                .format("agent shell under another Nunchiro core cannot access Layer 1 bridges"));
        }
        return Ok(());
    }
    if caller.session_id.is_none() {
        return Err(HandsRefusalCode::PermissionDenied.format("unauthorized caller"));
    }
    check_private_reach(caller.reach)
}

fn check_verified_helper(caller: &HandsCaller) -> Result<(), String> {
    check_owner_not_under_holder(caller)?;
    if !caller.peer_sig_ok {
        return Err(caller.peer_sig_err.clone().unwrap_or_else(|| {
            HandsRefusalCode::PeerUntrusted.format("peer is not verified Nunchiro Hands.app")
        }));
    }
    Ok(())
}

fn shortcut_preflight(home: &Path, args: &Value, now_ms: u64) -> Result<(), String> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "shortcut_run requires `name`".to_string())?;
    let sha = args
        .get("content_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| "shortcut_run requires `content_sha256`".to_string())?;
    let mut store = shortcuts::ShortcutStore::open(home)?;
    store.verify_or_revoke(name, sha, now_ms)
}

/// Validates a Layer 1 write op (`outbox::check`) and stages a `Pending` record in `EffectStore`.
pub fn stage_effect_only(
    home: &Path,
    op: &str,
    args: &Value,
    now_ms: u64,
) -> Result<StagedEffect, String> {
    if !crate::outbox::is_helper_op(op) {
        return Err(
            HandsRefusalCode::UnsupportedOp.format(&format!("not a Layer 1 write op: {op}"))
        );
    }
    let shown = crate::outbox::check(op, args)?;
    if op == "shortcut_run" {
        shortcut_preflight(home, args, now_ms)?;
    }
    let args_hash = crate::approval::outward_call_hash(op, args);
    let effect_id = format!("eff-{}", crate::store::new_id()?);
    let mut store = EffectStore::open(home)?;
    store.stage(
        effect_id.clone(),
        shown.effect.target.clone(),
        op.to_string(),
        args_hash.clone(),
        args_hash.clone(),
        1,
        now_ms,
    )?;
    Ok(StagedEffect {
        effect_id,
        resource: shown.effect.target,
        op: op.to_string(),
        args_hash,
    })
}

/// Helper for integration tests and owner approval wiring: marks a staged effect approved & ready.
pub fn approve_and_ready_effect_for_test(
    home: &Path,
    effect_id: &str,
    yes_at: u64,
) -> Result<(), String> {
    let mut store = EffectStore::open(home)?;
    store.approve(effect_id, yes_at)?;
    store.tick(yes_at.saturating_add(crate::outbox::UNDO_MS))?;
    Ok(())
}

/// Executes a `Ready` effect through the Effect State Machine (`Executing` persisted BEFORE
/// dispatching to `Nunchiro Hands.app`, transitioning to `Applied | Refused | Unknown`).
pub fn execute_staged_effect(
    home: &Path,
    effect_id: &str,
    op: &str,
    args: &Value,
    now_ms: u64,
    wait: Duration,
) -> Result<Value, String> {
    if !crate::outbox::is_helper_op(op) {
        return Err(
            HandsRefusalCode::UnsupportedOp.format(&format!("not a Layer 1 write op: {op}"))
        );
    }
    crate::outbox::check(op, args)?;
    if op == "shortcut_run" {
        shortcut_preflight(home, args, now_ms)?;
    }
    let args_hash = crate::approval::outward_call_hash(op, args);
    let mut store = EffectStore::open(home)?;
    let _ = store.tick(now_ms)?;
    let permit = store
        .claim_for_dispatch(effect_id, &args_hash, 1, now_ms)
        .map_err(|e| HandsRefusalCode::EffectBlocked.format(&e))?;
    if permit.op != op || permit.args_hash != args_hash {
        let _ = store.finish_refused(effect_id, now_ms, "op_or_args_mismatch");
        return Err(
            HandsRefusalCode::EffectBlocked.format("staged effect op/args mismatch; refused")
        );
    }
    // Lock/store dropped before off-lock I/O to helper (`Executing` is already durable on disk).
    drop(store);

    let (started, outcome) = broker::for_home(home).run_detailed(op, args.clone(), wait);
    let finish_ms = crate::queue::now_ms().max(now_ms);
    let mut store = EffectStore::open(home)?;
    match outcome {
        Ok(val) => {
            store.finish_applied(effect_id, finish_ms)?;
            Ok(val)
        }
        Err(err) => {
            if op == "shortcut_run" && err.contains("shortcut_hash_mismatch") {
                if let Some(name) = args.get("name").and_then(Value::as_str)
                    && let Ok(mut sc) = shortcuts::ShortcutStore::open(home)
                {
                    let _ = sc.revoke(name, "content_changed", finish_ms);
                }
                store.finish_refused(effect_id, finish_ms, "shortcut_hash_mismatch")?;
                return Err(HandsRefusalCode::ShortcutRevoked.format(&err));
            }
            if started && err == broker::MAY_HAVE_RUN {
                store.finish_unknown(effect_id, finish_ms, "helper_timeout_after_dispatch")?;
                return Err(HandsRefusalCode::EffectBlocked.format(&err));
            }
            store.finish_refused(effect_id, finish_ms, &err)?;
            Err(err)
        }
    }
}

fn sync_shortcut_list_hashes(home: &Path, data: &Value, now_ms: u64) {
    let Some(rows) = data.get("shortcuts").and_then(Value::as_array) else {
        return;
    };
    let live: Vec<(String, String)> = rows
        .iter()
        .filter_map(|r| {
            let name = r.get("name")?.as_str()?.to_string();
            let sha = r.get("content_sha256")?.as_str()?.to_string();
            Some((name, sha))
        })
        .collect();
    if !live.is_empty()
        && let Ok(mut store) = shortcuts::ShortcutStore::open(home)
    {
        let _ = store.sync_live_hashes(&live, now_ms);
    }
}

fn run_bridge_read(home: &Path, op: &str, args: Value, now_ms: u64) -> Result<HandsReply, String> {
    let data = broker::for_home(home).run(op, args, broker::BRIDGE_WAIT)?;
    if op == "shortcut_list" {
        sync_shortcut_list_hashes(home, &data, now_ms);
    }
    Ok(HandsReply::BridgeResult {
        op: op.to_string(),
        data,
    })
}

fn handle_bridge_write<F>(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    now_ms: u64,
    stage_owner_card: F,
) -> Result<HandsReply, String>
where
    F: FnOnce(&str, &Value, Option<&str>) -> Result<String, String>,
{
    match req {
        HandsReq::BridgeStage { op, args, source } => {
            check_bridge_caller(caller)?;
            let staged = stage_effect_only(home, &op, &args, now_ms)?;
            let card_id = stage_owner_card(&op, &args, source.as_deref())?;
            Ok(HandsReply::BridgeStaged {
                card_id,
                effect_id: staged.effect_id,
                op: staged.op,
                args_hash: staged.args_hash,
            })
        }
        HandsReq::BridgeExecute {
            effect_id,
            op,
            args,
        } => {
            check_bridge_caller(caller)?;
            let data =
                execute_staged_effect(home, &effect_id, &op, &args, now_ms, broker::BRIDGE_WAIT)?;
            Ok(HandsReply::BridgeResult { op, data })
        }
        HandsReq::BridgeReconcile { effect_id, applied } => {
            check_owner_not_under_holder(caller)?;
            let mut store = EffectStore::open(home)?;
            let outcome = if applied {
                ReconcileOutcome::Applied
            } else {
                ReconcileOutcome::Refused
            };
            store.reconcile_unknown(&effect_id, outcome, now_ms)?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutAllow {
            name,
            content_sha256,
        } => {
            check_owner_not_under_holder(caller)?;
            let mut store = shortcuts::ShortcutStore::open(home)?;
            store.allow(&name, &content_sha256, now_ms)?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutRevoke { name } => {
            check_owner_not_under_holder(caller)?;
            let mut store = shortcuts::ShortcutStore::open(home)?;
            store.revoke(&name, "owner_revoked", now_ms)?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutAllowlist => {
            check_owner_not_under_holder(caller)?;
            let store = shortcuts::ShortcutStore::open(home)?;
            let entries = store
                .entries()
                .iter()
                .filter_map(|e| serde_json::to_value(e).ok())
                .collect();
            Ok(HandsReply::ShortcutAllowlist { entries })
        }
        _ => Err(HandsRefusalCode::UnsupportedOp.format("unexpected hands request")),
    }
}

fn handle_bridge_op<F>(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    now_ms: u64,
    stage_owner_card: F,
) -> Result<HandsReply, String>
where
    F: FnOnce(&str, &Value, Option<&str>) -> Result<String, String>,
{
    match req {
        HandsReq::CalendarList { from, to, calendar } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "calendar_list",
                json!({"from": from, "to": to, "calendar": calendar}),
                now_ms,
            )
        }
        HandsReq::CalendarGet { event_id, calendar } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "calendar_get",
                json!({"event_id": event_id, "calendar": calendar}),
                now_ms,
            )
        }
        HandsReq::RemindersList {
            list,
            include_completed,
        } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "reminders_list",
                json!({"list": list, "include_completed": include_completed}),
                now_ms,
            )
        }
        HandsReq::NotesSearch { query, limit } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "notes_search",
                json!({"query": query, "limit": limit}),
                now_ms,
            )
        }
        HandsReq::NotesRead { note_id } => {
            check_bridge_caller(caller)?;
            run_bridge_read(home, "notes_read", json!({"note_id": note_id}), now_ms)
        }
        HandsReq::ShortcutList => {
            check_bridge_caller(caller)?;
            run_bridge_read(home, "shortcut_list", json!({}), now_ms)
        }
        other => handle_bridge_write(home, caller, other, now_ms, stage_owner_card),
    }
}

/// Dispatches one authenticated `HandsReq` on the local core.
pub fn handle_request<F>(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    stage_owner_card: F,
) -> Result<HandsReply, String>
where
    F: FnOnce(&str, &Value, Option<&str>) -> Result<String, String>,
{
    let now_ms = crate::queue::now_ms();
    match req {
        HandsReq::Ping => {
            check_owner_not_under_holder(caller)?;
            Ok(HandsReply::Pong {
                protocol_version: HANDS_PROTOCOL_VERSION,
            })
        }
        HandsReq::Status => {
            check_owner_not_under_holder(caller)?;
            let st = broker::for_home(home).status();
            Ok(HandsReply::Status {
                available: st.available,
                helper_version: st.helper_version,
                granted_apps: st.granted_apps,
            })
        }
        HandsReq::Capabilities { target } => {
            check_owner_not_under_holder(caller)?;
            let ops = HANDS_ALL_OPS.iter().map(|s| (*s).to_string()).collect();
            let supported = target.as_deref().is_none_or(|t| {
                matches!(
                    t,
                    "com.apple.iCal"
                        | "com.apple.reminders"
                        | "com.apple.Notes"
                        | "com.apple.shortcuts"
                )
            });
            Ok(HandsReply::Capabilities {
                protocol_version: HANDS_PROTOCOL_VERSION,
                ops,
                target,
                supported,
            })
        }
        HandsReq::TccCheck => {
            check_owner_not_under_holder(caller)?;
            let report = crate::permissions::probe_main_app_tcc();
            Ok(HandsReply::TccCheck {
                warning: report.warning,
                held: report.held,
                grants: serde_json::to_value(report.grants).unwrap_or_else(|_| json!({})),
            })
        }
        HandsReq::HelperNext {
            helper_version,
            granted_apps,
        } => {
            check_verified_helper(caller)?;
            let job = broker::for_home(home)
                .next(helper_version, granted_apps, broker::POLL_WAIT)
                .and_then(|j| serde_json::to_value(j).ok());
            Ok(HandsReply::HelperJob { job })
        }
        HandsReq::HelperDone {
            id,
            ok,
            result,
            error,
        } => {
            check_verified_helper(caller)?;
            let outcome = if ok {
                Ok(result.unwrap_or_else(|| json!({})))
            } else {
                Err(error.unwrap_or_else(|| "helper reported failure".into()))
            };
            broker::for_home(home).done(id, outcome)?;
            Ok(HandsReply::Ack)
        }
        other => handle_bridge_op(home, caller, other, now_ms, stage_owner_card),
    }
}
