//! Layer 1 Bridges & `Nunchiro Hands.app` helper broker.
//!
//! Enforces:
//! - Unix socket peer code-signature verification (`peer_sig`) for `HelperNext` / `HelperDone`.
//! - Non-nested sibling bundle staging & LaunchServices launch (`stage`).
//! - `private` Reach for all Layer 1 free reads (`check_private_reach`).
//! - Exact-card Outbox + Effect State Machine (`outbox::effect`) for all 5 Layer 1 writes.
//! - Shortcut owner allowlist + SHA-256 content-hash pinning with automatic revocation (`shortcuts`).
pub mod allowlist;
pub mod authority;
pub(crate) mod autonomy;
mod batch;
pub mod broker;
mod door;
pub mod fill;
pub(crate) mod first_use;
pub mod gate;
mod guide;
pub mod latch;
pub mod lease;
pub mod live;
pub mod log;
pub mod peer_sig;
mod policy;
pub mod shortcuts;
pub mod signin;
pub mod stage;
pub mod steer;
pub mod step;
pub mod taint;
pub mod vault;
pub mod verbs;
pub mod wait;
pub mod witness;

use crate::caps::Reach;
use crate::outbox::effect::{EffectStore, ReconcileOutcome};
pub use door::HandsDoor;
pub use nunchiro_vocab::FillKind;
pub use nunchiro_wire::{
    HANDS_ALL_OPS, HANDS_PROTOCOL_VERSION, HandVerb, HandsRefusalCode, HandsReply, HandsReq,
};
use serde_json::{Value, json};
use sha2::Digest;
use std::path::Path;
use std::time::Duration;

/// What Hands does once as the core starts: old pictures go, and the settings' Keychain key is read while this build may
/// still read it.
pub(crate) fn core_start(home: &Path) {
    witness::sweep(home);
    authority::warm(home);
}

/// Signing channel determining helper bundle ID and Application Support staging folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Dev,
    Release,
    Rc,
}

/// `HandsCaller::caller_key` of the owner: no session has this id.
const OWNER_KEY: &str = "owner";

/// Caller identity resolved at the Unix socket transport before entering the hands handler.
#[derive(Debug, Clone)]
pub struct HandsCaller {
    pub owner: bool,
    pub owner_window: bool,
    pub under_holder: bool,
    pub core_under_holder: bool,
    pub session_id: Option<String>,
    pub reach: Option<Reach>,
    pub door: HandsDoor,
    pub binding_epoch: u64,
    pub outside_token: bool,
    pub peer_sig_ok: bool,
    pub peer_sig_err: Option<String>,
    pub peer_pid: Option<i32>,
}

impl HandsCaller {
    /// The session itself, for a verb its owner approved and the core now runs for it.
    fn for_session(session_id: &str) -> Self {
        Self {
            owner: false,
            owner_window: false,
            under_holder: false,
            core_under_holder: false,
            session_id: Some(session_id.to_string()),
            reach: None,
            door: HandsDoor::Closed,
            binding_epoch: 1,
            outside_token: false,
            peer_sig_ok: false,
            peer_sig_err: None,
            peer_pid: None,
        }
    }

    pub fn caller_key(&self) -> &str {
        self.session_id.as_deref().unwrap_or(OWNER_KEY)
    }
}

/// Staged effect metadata returned by `stage_effect_only`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedEffect {
    pub effect_id: String,
    pub resource: String,
    pub op: String,
    pub args_hash: String,
    pub binding_hash: String,
}

/// Card metadata returned by `OutboxBridge::stage_card`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedCard {
    pub card_id: String,
    pub effect_id: String,
    pub reused: bool,
}

/// Registry-locked transaction handle for atomic Outbox card + `EffectStore` staging.
pub trait OutboxStageTx {
    fn stage_card(
        &mut self,
        op: &str,
        args: &Value,
        source: Option<&str>,
        effect_id: &str,
    ) -> Result<StagedCard, String>;
    fn rollback_card(&mut self, card_id: &str);
    fn purge_dead_cards(&mut self);
}

/// Bridge between `hands::handle_request` and the core's `Sessions` Outbox/owner queue.
pub trait OutboxBridge {
    fn with_stage_tx<T>(
        &self,
        f: impl FnOnce(&mut dyn OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String>;
    fn spend_card(&self, effect_id: &str, op: &str, args_hash: &str) -> Result<String, String>;
    /// Raises a Hands `OwnerAsk::{Lease, Step, Handoff}` card in the owner queue and returns its id.
    fn ask_hands_card(&self, ask: crate::queue::OwnerAsk) -> Result<String, String>;
    /// Raises the card of a witnessed Step and sets its op aside in one step (`step::raise`).
    fn ask_hands_step(
        &self,
        ask: crate::queue::OwnerAsk,
        step: step::NewStep,
    ) -> Result<String, String>;
    fn preview_open(&self, _card_id: &str, _session: &str, _bundle: &str) -> bool {
        false
    }
    /// Whether `card_id` is an open Hands card of the caller.
    fn card_is_open(&self, _card_id: &str) -> bool {
        false
    }
    /// Whether an open fill or sign-in card of this session is for this app.
    fn sign_in_card_is_open(&self, _session_id: &str, _bundle_id: &str) -> bool {
        false
    }
    /// The caller's run was started by a schedule: nobody is there to answer a card at once.
    fn unattended(&self) -> bool {
        false
    }
    /// Closes the cards that `steer::advance` ended.
    fn close_steps(&self, _cards: &[String]) {}
    /// Sends one line of the core's own to a session.
    fn tell_session(&self, _session_id: &str, _text: String) {}
    /// The owner's time in an app ended: closes the card that asked for it and gives its session the line.
    fn owner_done_by_hand(&self, session_id: &str, _bundle_id: &str, line: String) {
        self.tell_session(session_id, line);
    }
    /// Retires any open Hands owner cards targeting `bundle_id` (called on `AppRevoke`).
    fn retire_hands_cards_for_bundle(&self, _bundle_id: &str) {}
    /// The bot whose own session calls, when its Reach lets it use Mac apps.
    fn own_bot(&self) -> Option<autonomy::OwnBot> {
        None
    }
    /// The caller, and every session it comes from, read nothing from the web or mail, and the core could tell. What
    /// Hands itself read does not count.
    fn reads_clean(&self) -> bool {
        false
    }
    /// Puts the work of a run that ended into the owner's Digest.
    fn record_run(&self, _session_id: &str, _log: lease::RunLog) {}
    /// Who works in which app changed: the helper's menu bar item hears it now, not at the core's next tick.
    fn show_in_menu_bar(&self) {}
    /// Too many misses in a minute set the session's Mac app work back to `Careful`: the owner hears it.
    fn breaker_tripped(&self, _session_id: &str, _bundle_id: &str) {}
    /// Retires open Hands owner cards for `(session_id, bundle_id)` (called on targeted `LeaseRevoke`).
    fn retire_hands_cards_for_session_bundle(&self, _session_id: &str, _bundle_id: &str) -> u32 {
        0
    }
    /// Retires all open Hands owner cards across all sessions (called on global `LeaseRevoke` / Kill-Switch).
    fn retire_all_hands_cards(&self, _reason: &str) -> u32 {
        0
    }
}

/// The operations the window on this Mac may send: the Hands pane and the Mac apps list. Both places that take window
/// requests ask here, so they cannot drift apart.
pub(crate) fn is_owner_window_op(req: &HandsReq) -> bool {
    // What only the window may send, and what it shares with the owner's socket.
    req.access().owner == nunchiro_vocab::OwnerAccess::WindowOnly
        || matches!(
            req,
            HandsReq::PaneState
                | HandsReq::Status
                | HandsReq::KillSwitch { .. }
                | HandsReq::WitnessShot { .. }
                | HandsReq::AppAllowlist
                | HandsReq::AppRevoke { .. }
                | HandsReq::LeaseRevoke { .. }
        )
}

/// Deterministic binding hash tying an `EffectRecord` to the exact caller session, Outbox card,
/// operation, and canonical argument hash.
pub fn effect_binding_hash(caller_key: &str, card_id: &str, op: &str, args_hash: &str) -> String {
    let mut h = sha2::Sha256::new();
    h.update(b"hands-effect-v1\0");
    h.update(caller_key.as_bytes());
    h.update([0]);
    h.update(card_id.as_bytes());
    h.update([0]);
    h.update(op.as_bytes());
    h.update([0]);
    h.update(args_hash.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Fail-closed `private` Reach check for session callers performing Layer 1 bridge reads/writes.
pub fn check_private_reach(reach: Option<Reach>) -> Result<(), String> {
    match reach {
        Some(r) if r.private => Ok(()),
        _ => Err(HandsRefusalCode::ReachDenied.format(
            "Layer 1 bridges require `private` Reach (fail-closed); enable Private Reach for this bot in Bots > Details (or enable Home connectors) and start a new seat",
        )),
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
    if caller.core_under_holder {
        return Err(HandsRefusalCode::PermissionDenied
            .format("core running under a Nunchiro holder cannot accept helper connections"));
    }
    check_owner_not_under_holder(caller)?;
    if !caller.peer_sig_ok {
        return Err(caller.peer_sig_err.clone().unwrap_or_else(|| {
            HandsRefusalCode::PeerUntrusted.format("peer is not verified Nunchiro Hands.app")
        }));
    }
    Ok(())
}

/// Read-only preflight: checks owner allowlist membership & pinned hash WITHOUT ever revoking
/// the owner's pin on caller-supplied mismatches.
fn shortcut_preflight(home: &Path, args: &Value) -> Result<(), String> {
    let key = args
        .get("identifier")
        .and_then(Value::as_str)
        .or_else(|| args.get("name").and_then(Value::as_str))
        .ok_or_else(|| "shortcut_run requires `name`".to_string())?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "shortcut_run requires `name`".to_string())?;
    let sha = args
        .get("content_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| "shortcut_run requires `content_sha256`".to_string())?;
    shortcuts::ShortcutStore::with_lock(home, |store| {
        if store.verify_pinned(key, sha).is_ok() {
            Ok(())
        } else {
            store.verify_pinned(name, sha)
        }
    })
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
        shortcut_preflight(home, args)?;
    }
    let args_hash = crate::approval::outward_call_hash(op, args);
    let effect_id = format!("eff-{}", crate::store::new_id()?);
    let binding_hash = effect_binding_hash("owner", &effect_id, op, &args_hash);
    EffectStore::with_lock(home, |store| {
        store.stage(
            effect_id.clone(),
            shown.effect.target.clone(),
            op.to_string(),
            args_hash.clone(),
            binding_hash.clone(),
            1,
            now_ms,
        )
    })?;
    Ok(StagedEffect {
        effect_id,
        resource: shown.effect.target,
        op: op.to_string(),
        args_hash,
        binding_hash,
    })
}

/// Test-only helper (never exposed in non-test builds): marks a staged effect approved & ready.
#[cfg(test)]
pub fn approve_and_ready_effect_for_test(
    home: &Path,
    effect_id: &str,
    yes_at: u64,
) -> Result<(), String> {
    EffectStore::with_lock(home, |store| {
        store.approve(effect_id, yes_at)?;
        store.tick(yes_at.saturating_add(crate::outbox::UNDO_MS))?;
        Ok(())
    })
}

/// Executes a `Ready` effect through the Effect State Machine (`Executing` persisted BEFORE
/// dispatching to `Nunchiro Hands.app`, transitioning to `Applied | Refused | Unknown`).
#[allow(clippy::too_many_arguments)]
pub fn execute_staged_effect(
    home: &Path,
    effect_id: &str,
    op: &str,
    args: &Value,
    binding_hash: &str,
    epoch: u64,
    now_ms: u64,
    wait: Duration,
) -> Result<Value, String> {
    execute_staged_effect_inner(
        home,
        effect_id,
        op,
        args,
        binding_hash,
        epoch,
        Some(now_ms),
        wait,
    )
}

#[allow(clippy::too_many_arguments)]
fn execute_staged_effect_inner(
    home: &Path,
    effect_id: &str,
    op: &str,
    args: &Value,
    binding_hash: &str,
    epoch: u64,
    explicit_now: Option<u64>,
    wait: Duration,
) -> Result<Value, String> {
    if !crate::outbox::is_helper_op(op) {
        return Err(
            HandsRefusalCode::UnsupportedOp.format(&format!("not a Layer 1 write op: {op}"))
        );
    }
    crate::outbox::check(op, args)?;
    // Before the effect is claimed: under a stop it stays approved, and runs after Resume. The broker asks again.
    if let Some(stopped) = gate::refusal(home, &gate::Authority::Reach) {
        return Err(stopped);
    }
    if op == "shortcut_run" {
        shortcut_preflight(home, args)?;
    }
    let args_hash = crate::approval::outward_call_hash(op, args);
    let permit = EffectStore::with_lock(home, |store| {
        let claim_ms = explicit_now.unwrap_or_else(crate::queue::now_ms);
        let _ = store.tick(claim_ms)?;
        let permit = store
            .claim_for_dispatch(effect_id, binding_hash, epoch, claim_ms)
            .map_err(|e| HandsRefusalCode::EffectBlocked.format(&e))?;
        if permit.op != op || permit.args_hash != args_hash {
            let _ = store.finish_refused(effect_id, claim_ms, "op_or_args_mismatch");
            return Err(
                HandsRefusalCode::EffectBlocked.format("staged effect op/args mismatch; refused")
            );
        }
        Ok(permit)
    })?;
    let outward_permit =
        nunchiro_safety::outward::decide_outward(&nunchiro_safety::outward::OutwardFacts {
            tool: op,
            command: None,
            in_home: false,
            target: nunchiro_safety::outward::OutwardTarget {
                sink: nunchiro_safety::outward::OutwardSink::OutboxEmit,
                target_id: permit.op.clone(),
                payload_fingerprint: args_hash.clone(),
            },
            owner_approved_fingerprint: Some(&permit.args_hash),
        })
        .map_err(|e| {
            let _ = EffectStore::with_lock(home, |store| {
                store.finish_refused(
                    effect_id,
                    explicit_now.unwrap_or_else(crate::queue::now_ms),
                    "outward_permit_refused",
                )
            });
            HandsRefusalCode::EffectBlocked.format(&e.to_string())
        })?;

    // Off-lock helper I/O (`Executing` is already durable on disk; lock released above).
    let (started, outcome) = broker::for_home(home).run_outbox_with_permit(
        outward_permit,
        args.clone(),
        &gate::Authority::Reach,
        wait,
    );
    finish_effect_outcome(home, effect_id, op, args, started, outcome, explicit_now)
}

fn is_post_start_shortcut_failure(op: &str, err: &str) -> bool {
    op == "shortcut_run"
        && (err.starts_with("shortcut_run_ambiguous")
            || err.starts_with("shortcut_run: timed out")
            || err.starts_with("shortcut_run failed (exit "))
}

fn finish_effect_outcome(
    home: &Path,
    effect_id: &str,
    op: &str,
    args: &Value,
    started: bool,
    outcome: Result<Value, String>,
    min_finish_ms: Option<u64>,
) -> Result<Value, String> {
    let sample_now =
        || min_finish_ms.map_or_else(crate::queue::now_ms, |m| crate::queue::now_ms().max(m));
    match outcome {
        Ok(val) => {
            EffectStore::with_lock(home, |store| store.finish_applied(effect_id, sample_now()))?;
            Ok(val)
        }
        Err(err) => {
            if started
                && nunchiro_wire::CoreRefusalCode::parse(&err)
                    == Some(nunchiro_wire::CoreRefusalCode::MayHaveRun)
            {
                EffectStore::with_lock(home, |store| {
                    store.finish_unknown(effect_id, sample_now(), "helper_timeout_after_dispatch")
                })?;
                return Err(HandsRefusalCode::EffectBlocked.format(&err));
            }
            if started && is_post_start_shortcut_failure(op, &err) {
                EffectStore::with_lock(home, |store| {
                    store.finish_unknown(effect_id, sample_now(), &err)
                })?;
                return Err(HandsRefusalCode::EffectBlocked.format(&err));
            }
            if op == "shortcut_run" && err.contains("shortcut_hash_mismatch") {
                revoke_shortcut_from_helper(home, args);
                EffectStore::with_lock(home, |store| {
                    store.finish_refused(effect_id, sample_now(), "shortcut_hash_mismatch")
                })?;
                return Err(HandsRefusalCode::ShortcutRevoked.format(&err));
            }
            EffectStore::with_lock(home, |store| {
                store.finish_refused(effect_id, sample_now(), &err)
            })?;
            Err(err)
        }
    }
}

fn revoke_shortcut_from_helper(home: &Path, args: &Value) {
    let _ = shortcuts::ShortcutStore::with_lock(home, |sc| {
        let now_ms = crate::queue::now_ms();
        if let Some(id) = args.get("identifier").and_then(Value::as_str) {
            let _ = sc.revoke(id, "content_changed", now_ms);
        }
        if let Some(name) = args.get("name").and_then(Value::as_str) {
            let _ = sc.revoke(name, "content_changed", now_ms);
        }
        Ok(())
    });
}

fn sync_shortcut_list_hashes(home: &Path, data: &Value) {
    let Some(rows) = data.get("shortcuts").and_then(Value::as_array) else {
        return;
    };
    let mut live: Vec<(String, String)> = Vec::new();
    for r in rows {
        let Some(sha) = r.get("content_sha256").and_then(Value::as_str) else {
            continue;
        };
        if let Some(id) = r.get("identifier").and_then(Value::as_str) {
            live.push((id.to_string(), sha.to_string()));
        }
        if let Some(name) = r.get("name").and_then(Value::as_str) {
            live.push((name.to_string(), sha.to_string()));
        }
    }
    if !live.is_empty() {
        let _ = shortcuts::ShortcutStore::with_lock(home, |store| {
            store
                .sync_live_hashes(&live, crate::queue::now_ms())
                .map(|_| ())
        });
    }
}

fn run_bridge_read(home: &Path, op: &str, args: Value) -> Result<HandsReply, String> {
    let data =
        broker::for_home(home).run(op, args, &gate::Authority::Reach, broker::BRIDGE_WAIT)?;
    if op == "shortcut_list" {
        sync_shortcut_list_hashes(home, &data);
    }
    Ok(HandsReply::BridgeResult {
        op: op.to_string(),
        data,
    })
}

fn handle_bridge_stage(
    home: &Path,
    caller: &HandsCaller,
    op: String,
    args: Value,
    source: Option<String>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    check_bridge_caller(caller)?;
    if !crate::outbox::is_helper_op(&op) {
        return Err(
            HandsRefusalCode::UnsupportedOp.format(&format!("not a Layer 1 write op: {op}"))
        );
    }
    let shown = crate::outbox::check(&op, &args)?;
    if op == "shortcut_run" {
        shortcut_preflight(home, &args)?;
    }
    let args_hash = crate::approval::outward_call_hash(&op, &args);
    let candidate_id = format!("eff-{}", crate::store::new_id()?);
    let staged_card = outbox.with_stage_tx(|tx| {
        let mut staged_card = tx.stage_card(&op, &args, source.as_deref(), &candidate_id)?;
        if staged_card.reused {
            let expected_bind =
                effect_binding_hash(caller.caller_key(), &staged_card.card_id, &op, &args_hash);
            let reused_status = EffectStore::with_lock(home, |store| {
                let _ = store.tick(crate::queue::now_ms());
                Ok(store
                    .get(&staged_card.effect_id)
                    .map(|r| (r.state.is_live(), r.binding_hash == expected_bind)))
            })?;
            match reused_status {
                Some((true, true)) => return Ok(staged_card),
                Some((true, false)) => {
                    return Err(HandsRefusalCode::EffectBlocked
                        .format("reused Outbox card belongs to another caller"));
                }
                _ => {
                    tx.rollback_card(&staged_card.card_id);
                    tx.purge_dead_cards();
                    staged_card = tx.stage_card(&op, &args, source.as_deref(), &candidate_id)?;
                    if staged_card.reused {
                        return Err(HandsRefusalCode::EffectBlocked
                            .format("unable to replace stale Outbox card"));
                    }
                }
            }
        }
        let binding_hash =
            effect_binding_hash(caller.caller_key(), &staged_card.card_id, &op, &args_hash);
        let res = EffectStore::with_lock(home, |store| {
            store.stage(
                staged_card.effect_id.clone(),
                shown.effect.target.clone(),
                op.clone(),
                args_hash.clone(),
                binding_hash,
                caller.binding_epoch.max(1),
                crate::queue::now_ms(),
            )
        });
        if let Err(e) = res {
            tx.rollback_card(&staged_card.card_id);
            tx.purge_dead_cards();
            return Err(e);
        }
        Ok(staged_card)
    })?;
    Ok(HandsReply::BridgeStaged {
        card_id: staged_card.card_id,
        effect_id: staged_card.effect_id,
        op,
        args_hash,
    })
}

fn handle_bridge_write(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    match req {
        HandsReq::BridgeStage { op, args, source } => {
            handle_bridge_stage(home, caller, op, args, source, outbox)
        }
        HandsReq::BridgeExecute {
            effect_id,
            op,
            args,
        } => {
            check_bridge_caller(caller)?;
            if !crate::outbox::is_helper_op(&op) {
                return Err(HandsRefusalCode::UnsupportedOp
                    .format(&format!("not a Layer 1 write op: {op}")));
            }
            crate::outbox::check(&op, &args)?;
            // Before the card is spent: the owner's approval still counts after Resume.
            if let Some(stopped) = gate::refusal(home, &gate::Authority::Reach) {
                return Err(stopped);
            }
            if op == "shortcut_run" {
                shortcut_preflight(home, &args)?;
            }
            let args_hash = crate::approval::outward_call_hash(&op, &args);
            let card_id = outbox.spend_card(&effect_id, &op, &args_hash)?;
            let binding_hash = effect_binding_hash(caller.caller_key(), &card_id, &op, &args_hash);
            let data = execute_staged_effect_inner(
                home,
                &effect_id,
                &op,
                &args,
                &binding_hash,
                caller.binding_epoch.max(1),
                None,
                broker::BRIDGE_WRITE_WAIT,
            )?;
            Ok(HandsReply::BridgeResult { op, data })
        }
        HandsReq::BridgeReconcile { effect_id, applied } => {
            check_owner_not_under_holder(caller)?;
            let outcome = if applied {
                ReconcileOutcome::Applied
            } else {
                ReconcileOutcome::Refused
            };
            EffectStore::with_lock(home, |store| {
                store.reconcile_unknown(&effect_id, outcome, crate::queue::now_ms())
            })?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutAllow {
            name,
            content_sha256,
        } => {
            check_owner_not_under_holder(caller)?;
            shortcuts::ShortcutStore::with_lock(home, |store| {
                store.allow(&name, &content_sha256, crate::queue::now_ms())
            })?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutRevoke { name } => {
            check_owner_not_under_holder(caller)?;
            shortcuts::ShortcutStore::with_lock(home, |store| {
                store
                    .revoke(&name, "owner_revoked", crate::queue::now_ms())
                    .map(|_| ())
            })?;
            Ok(HandsReply::Ack)
        }
        HandsReq::ShortcutAllowlist => {
            check_owner_not_under_holder(caller)?;
            let entries = shortcuts::ShortcutStore::with_lock(home, |store| {
                Ok(store
                    .entries()
                    .iter()
                    .filter_map(|e| serde_json::to_value(e).ok())
                    .collect())
            })?;
            Ok(HandsReply::ShortcutAllowlist { entries })
        }
        other => handle_verb_or_allowlist(home, caller, other, outbox),
    }
}

fn handle_lease_request(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: String,
    note: Option<String>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    verbs::check_hands_caller(caller)?;
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::UnsupportedOp.format(
            "hands_lease_request must be called from an agent session; the owner does not need a lease",
        ));
    };
    // The moment of the asking: a stop from here on ends the card, and lets no bot start on its own.
    let stamp = steer::stamp(home, session_id);
    let asked = lease::for_home(home)
        .check_run(session_id)
        .and_then(|()| request_lease(home, caller, session_id, &bundle_id, note, &stamp, outbox));
    if asked.is_err() {
        autonomy::end_if_over(home, session_id, outbox);
        // The hotkey was armed for a request that gave nothing.
        lease::disarm_if_idle(home);
    }
    asked
}

fn request_lease(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    bundle_id: &str,
    note: Option<String>,
    stamp: &steer::Stamp,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    // Fail-closed "No kill-switch, no lease" gate before raising any lease request. After an owner Stop the helper is
    // not started for a request: the owner's Yes on the card arms it.
    if !latch::covers(home, session_id, bundle_id) {
        lease::ensure_kill_switch_armed(
            home,
            &gate::Authority::Asks {
                session_id: session_id.to_string(),
                bundle_id: bundle_id.to_string(),
            },
        )?;
    }
    let target = first_use::lease_target(home, caller, session_id, bundle_id)?;
    let verified_bundle = target.bundle_id.clone();
    if lease::for_home(home)
        .held_by_other(session_id, &verified_bundle, crate::queue::now_ms())
        .is_some()
    {
        return Err(lease::busy());
    }
    if let Some(started) =
        autonomy::start_unasked(home, caller, session_id, &target, stamp, outbox)?
    {
        return Ok(started);
    }
    if autonomy::unattended(home, session_id, outbox) {
        return Err(autonomy::keep_out(home, session_id, &target, outbox));
    }
    let card = step::lease_card(session_id, target, note.as_deref());
    let card_id = outbox.ask_hands_card(card)?;
    if !steer::note_lease_card(home, session_id, &card_id, stamp) {
        outbox.close_steps(&[card_id]);
        return Err(step::superseded());
    }
    let waiting = step::told_lease(&verified_bundle, &card_id);
    Ok(HandsReply::LeaseRequested {
        card_id,
        bundle_id: verified_bundle,
        waiting,
    })
}

fn revoke_pair(
    lease_id: Option<&str>,
    session_id: Option<String>,
    bundle_id: Option<String>,
) -> Result<Option<(String, String)>, String> {
    // Half a pair names nothing, and must not read as "revoke everything".
    if session_id.is_some() != bundle_id.is_some()
        || [session_id.as_deref(), bundle_id.as_deref(), lease_id]
            .into_iter()
            .flatten()
            .any(|id| id.trim().is_empty())
    {
        return Err(HandsRefusalCode::AppDenied.format(
            "lease_not_found: a revoke names a chat and its app together, or neither; nothing was revoked",
        ));
    }
    Ok(session_id.zip(bundle_id))
}

fn handle_lease_revoke(
    home: &Path,
    caller: &HandsCaller,
    lease_id: Option<String>,
    pair: Option<(String, String)>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    check_owner_not_under_holder(caller)?;
    let leases = lease::for_home(home);
    let mut unsaved = Vec::new();
    // The revoked chat and app stay stopped: only the owner's Yes on a new card starts Hands for them again.
    let mut stay_stopped = |lost: &[(String, String)]| {
        let stops = lost.iter().flat_map(|(sid, bid)| {
            [
                latch::LatchScope::Session(sid.clone()),
                latch::LatchScope::App(bid.clone()),
            ]
        });
        let stops: Vec<_> = stops.collect();
        if !stops.is_empty()
            && let Err(e) = latch::set(home, &stops)
        {
            unsaved.push(e);
        }
    };
    let row = lease_id.is_some() || pair.is_some();
    // The stop stands before the leases go, so a request that is on its way takes none after that. A row also names
    // the chat and app it showed: a done and a new lease can come before this look, and the row then finds nothing.
    let mut revoked = match &lease_id {
        Some(id) => leases.held_under(Some(id)),
        None if row => Vec::new(),
        None => leases.held_under(None),
    };
    if let Some((sid, bid)) = &pair
        && !revoked
            .iter()
            .any(|(s, b)| s == sid && b.eq_ignore_ascii_case(bid))
    {
        revoked.push((sid.clone(), bid.trim().to_string()));
    }
    if row && revoked.is_empty() {
        return Err(HandsRefusalCode::AppDenied.format(
            "lease_not_found: this lease is gone and the request named no chat and app, so nothing was revoked; look at the list again",
        ));
    }
    stay_stopped(&revoked);
    if !row {
        steer::stop_all(home);
    }
    // Every lease of the row's chat and app, not only the row: one can have replaced it since the first look, and the
    // stop came too late to refuse it.
    let late = match row {
        true => leases.revoke_row(lease_id.as_deref().unwrap_or_default(), &revoked),
        false => leases.revoke(None),
    };
    if !row {
        // Also what a request got between the first look and the stop.
        stay_stopped(&late);
        revoked.extend(late);
        policy::note_stopped(home, &revoked);
        step::revoke_all(home);
        let _ = outbox.retire_all_hands_cards("lease_revoked");
        witness::clear_all(home);
        if live::for_home(home).clear_all() {
            broker::for_home(home).request_live_stream_stop(None);
        }
        log::for_home(home).clear_all();
    } else {
        drop_revoked(home, revoked, "was revoked", outbox);
    }
    lease::disarm_if_idle(home);
    // The leases are gone either way. A stop that is not on disk is told as such, after everything else ended.
    match unsaved.pop() {
        Some(not_saved) => Err(not_saved),
        None => Ok(HandsReply::Ack),
    }
}

/// Cleans up after leases that the owner ended one by one: nothing that was asked under them lands any more.
fn drop_revoked(
    home: &Path,
    revoked: Vec<(String, String)>,
    how: &str,
    outbox: &impl OutboxBridge,
) {
    let now_ms = crate::queue::now_ms();
    let leases = lease::for_home(home);
    policy::note_stopped(home, &revoked);
    for (sid, bid) in revoked {
        step::invalidate_for(home, &sid, &bid);
        // A verb of this session that already left for the helper must not land after the revoke.
        let others = steer::advance(home, &sid, steer::Steer::Moved);
        let _ = outbox.retire_hands_cards_for_session_bundle(&sid, &bid);
        let why = format!("Your Hands lease for {bid} {how}");
        close_others(outbox, &sid, &others, &why);
        if !leases.has_any_lease_for_bundle(&bid, now_ms) {
            witness::clear_bundle(home, &bid);
            let had_live = live::for_home(home).clear_bundle(&bid);
            log::for_home(home).clear_outline_for_bundle(&bid);
            let broker = broker::for_home(home);
            broker.request_witness_evict(&bid);
            if had_live {
                broker.request_live_stream_stop(Some(&bid));
            }
        }
    }
}

/// The session is done with an app: its own lease ends, with its open cards there. No stop, and no other app changes.
fn handle_lease_done(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    verbs::check_hands_caller(caller)?;
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::UnsupportedOp
            .format("hands_lease_done must be called from an agent session"));
    };
    let leases = lease::for_home(home);
    for held in leases.list(Some(session_id), crate::queue::now_ms()) {
        if held.bundle_id.eq_ignore_ascii_case(bundle_id.trim()) {
            leases.revoke(Some(&held.lease_id));
            step::invalidate_for(home, session_id, &held.bundle_id);
            outbox.retire_hands_cards_for_session_bundle(session_id, &held.bundle_id);
            lease::end_if_unused(home, &held.bundle_id);
        }
    }
    Ok(HandsReply::Ack)
}

/// Waits for the owner's answer to the caller's own card, off every lock. Without an answer in time the card stays and
/// the session hears the outcome as a message, as it does when no call waits.
fn handle_card_wait(
    home: &Path,
    caller: &HandsCaller,
    card_id: &str,
    wait: Option<Duration>,
    left: Duration,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    verbs::check_hands_caller(caller)?;
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::UnsupportedOp
            .format("hands_card_wait must be called from an agent session"));
    };
    let reply = |how: &str, line: &str| HandsReply::VerbResult {
        verb: "card_wait".into(),
        data: json!({ "answer": how, "line": line }),
    };
    let still = |open: bool| match open {
        true => reply("waiting", ""),
        false => reply(wait::How::Later.word(), ""),
    };
    let asked = wait.unwrap_or(match autonomy::unattended(home, session_id, outbox) {
        true => Duration::ZERO,
        false => wait::WAIT_DEFAULT,
    });
    let wait = asked.min(left).min(wait::WAIT_MAX);
    let place = wait::Place::take(home, session_id, card_id);
    let open = outbox.card_is_open(card_id);
    let Some(place) = place.filter(|_| open || !wait.is_zero()) else {
        return Ok(still(open));
    };
    // A card that is gone can have left its outcome here just now; nothing more comes for it.
    let outcome = place.wait(if open { wait } else { Duration::ZERO });
    Ok(match outcome {
        Some(o) => reply(o.how.word(), &o.line),
        None => still(outbox.card_is_open(card_id)),
    })
}

/// Closes the cards of a session's Steps that ended with its epoch, although nobody answered them, and tells it once.
fn close_others(outbox: &impl OutboxBridge, session_id: &str, cards: &[String], why: &str) {
    if cards.is_empty() {
        return;
    }
    outbox.close_steps(cards);
    outbox.tell_session(
        session_id,
        format!("{why}, so your open Hands Step cards closed and nothing ran. Take a fresh snapshot and ask again if they are still needed."),
    );
}

fn handle_app_revoke(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    check_owner_not_under_holder(caller)?;
    let mut lost = allowlist::AllowlistStore::with_lock(home, |store| {
        store.revoke_and_cut(bundle_id, crate::queue::now_ms())
    })?
    .unwrap_or_default();
    // Also when the app was not on the list: nothing of it may stay.
    lost.extend(lease::cut_bundle(home, bundle_id));
    latch::forget_app(home, bundle_id);
    if let Err(e) = authority::sweep(home) {
        // Harmless: an entry counts for the very record it was made for, and that one is revoked.
        eprintln!("hands: settings of {bundle_id} stay in the file: {e}");
    }
    outbox.retire_hands_cards_for_bundle(bundle_id);
    let ended: Vec<_> = lost
        .iter()
        .map(|(sid, _)| (sid.clone(), bundle_id.to_string()))
        .collect();
    policy::note_stopped(home, &ended);
    for (sid, others) in lost {
        let why = format!("Access to {bundle_id} was revoked");
        close_others(outbox, &sid, &others, &why);
    }
    witness::clear_bundle(home, bundle_id);
    let had_live = live::for_home(home).clear_bundle(bundle_id);
    log::for_home(home).clear_outline_for_bundle(bundle_id);
    let broker = broker::for_home(home);
    broker.request_witness_evict(bundle_id);
    if had_live {
        broker.request_live_stream_stop(Some(bundle_id));
    }
    lease::disarm_if_idle(home);
    Ok(HandsReply::Ack)
}

fn handle_verb_or_allowlist(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    match req {
        req @ HandsReq::Batch { .. } => batch::handle(home, caller, req, outbox),
        HandsReq::StepPreview { card_id, show } => {
            guide::preview(home, caller, &card_id, show, outbox)
        }
        HandsReq::Verb {
            target,
            snapshot_id,
            verb,
        } => verbs::handle_verb(home, caller, target, snapshot_id, verb, outbox),
        req @ HandsReq::AppAllow { .. } => handle_app_allow(home, caller, req),
        HandsReq::AppRevoke { bundle_id } => handle_app_revoke(home, caller, &bundle_id, outbox),
        HandsReq::AppAllowlist => {
            check_owner_not_under_holder(caller)?;
            let entries = allowlist::AllowlistStore::with_lock(home, |store| {
                Ok(store
                    .entries()
                    .iter()
                    .filter_map(|e| serde_json::to_value(e).ok())
                    .collect())
            })?;
            Ok(HandsReply::AppAllowlist { entries })
        }
        HandsReq::LeaseRequest { bundle_id, note } => {
            handle_lease_request(home, caller, bundle_id, note, outbox)
        }
        HandsReq::HandoffRequest {
            bundle_id,
            reason,
            note,
        } => signin::request(home, caller, &bundle_id, &reason, note.as_deref(), outbox),
        req @ (HandsReq::FillRequest { .. }
        | HandsReq::SecretSheet { .. }
        | HandsReq::SecretSheetState { .. }
        | HandsReq::CodePanel { .. }
        | HandsReq::VaultList { card_id: None }
        | HandsReq::VaultRemove { .. }
        | HandsReq::VaultWipe) => handle_sign_in_req(home, caller, req, outbox),
        HandsReq::LeaseList => {
            verbs::check_hands_caller(caller)?;
            lease::refresh_kill_switch_from_broker(home);
            let scope = caller.session_id.as_deref();
            let leases = lease::for_home(home)
                .list(scope, crate::queue::now_ms())
                .into_iter()
                .filter_map(|l| serde_json::to_value(l).ok())
                .collect();
            Ok(HandsReply::LeaseList { leases })
        }
        HandsReq::LeaseRevoke {
            lease_id,
            session_id,
            bundle_id,
        } => {
            let pair = revoke_pair(lease_id.as_deref(), session_id, bundle_id)?;
            handle_lease_revoke(home, caller, lease_id, pair, outbox)
        }
        HandsReq::LeaseDone { bundle_id } => handle_lease_done(home, caller, &bundle_id, outbox),
        HandsReq::CardWait {
            card_id,
            wait_ms,
            left_ms,
        } => handle_card_wait(
            home,
            caller,
            &card_id,
            wait_ms.map(Duration::from_millis),
            Duration::from_millis(left_ms),
            outbox,
        ),
        HandsReq::PaneState => handle_pane_state(home, caller),
        HandsReq::KillSwitch { reason } => handle_kill_switch(home, caller, reason, outbox),
        req @ (HandsReq::Resume
        | HandsReq::Takeover { .. }
        | HandsReq::HandBack { .. }
        | HandsReq::SignInPlace { .. }
        | HandsReq::ClearSignInLock { .. }
        | HandsReq::OwnerStop { .. }) => handle_steer_req(home, caller, req, outbox),
        HandsReq::WitnessShot { sha } => {
            check_owner_not_under_holder(caller)?;
            let png_b64 = witness::read_png_b64(home, &sha, crate::queue::now_ms())?;
            Ok(HandsReply::WitnessShot {
                png_b64,
                content_type: "image/png".into(),
            })
        }
        HandsReq::WitnessPick {
            bundle_id,
            window_id,
        } => handle_witness_pick(home, caller, bundle_id, window_id),
        req @ (HandsReq::MacApps
        | HandsReq::MacAppChange { .. }
        | HandsReq::MacAppIcon { .. }
        | HandsReq::RunningApps) => policy::handle(home, caller, req, outbox),
        other => live::handle_live_req(home, caller, other),
    }
}

fn handle_app_allow(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
) -> Result<HandsReply, String> {
    let HandsReq::AppAllow {
        bundle_id,
        team_id,
        electron,
        allow_browser,
    } = req
    else {
        unreachable!("the caller sends only this request here")
    };
    check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(HandsRefusalCode::PermissionDenied
            .format("a Mac app is allowed in the Nunchiro window on this Mac only"));
    }
    let now = crate::queue::now_ms();
    allowlist::AllowlistStore::with_lock(home, |store| {
        store
            .allow(&bundle_id, &team_id, electron, allow_browser, now)
            .map(|_| ())
    })?;
    Ok(HandsReply::Ack)
}

/// A session asks for a saved sign-in in one field, and the owner's window looks after the saved ones.
fn handle_sign_in_req(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    if let HandsReq::FillRequest {
        bundle_id,
        snapshot_id,
        index,
        kind,
        note,
    } = &req
    {
        let asked = fill::Asked {
            bundle_id,
            snapshot_id,
            index: *index,
            kind: *kind,
            note: note.as_deref(),
        };
        return fill::request(home, caller, &asked, outbox);
    }
    check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(HandsRefusalCode::PermissionDenied
            .format("saved sign-ins are for the Nunchiro window on this Mac only"));
    }
    vault::handle(home, req, outbox)
}

/// The owner takes the wheel or gives it back: Resume, Takeover, HandBack and the sign-in lock from the window on this
/// Mac, and Esc from the helper.
fn handle_steer_req(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    if let HandsReq::OwnerStop { caller_key } = &req {
        check_verified_helper(caller)?;
        return owner_stop(home, caller_key, outbox);
    }
    check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(HandsRefusalCode::PermissionDenied.format(
            "Hands is resumed, taken over and handed back in the Nunchiro window on this Mac only",
        ));
    }
    match req {
        HandsReq::Takeover {
            session_id,
            bundle_id,
        } => return signin::take_over(home, &session_id, &bundle_id, outbox),
        HandsReq::SignInPlace {
            session_id,
            bundle_id,
        } => return signin::place(home, &session_id, &bundle_id),
        HandsReq::ClearSignInLock { bundle_id } => signin::clear(home, &bundle_id)?,
        HandsReq::HandBack {
            session_id,
            bundle_id,
        } => signin::hand_back(home, &session_id, &bundle_id, outbox)?,
        _ => {
            latch::resume(home)?;
            steer::resume_all(home);
        }
    }
    Ok(HandsReply::Ack)
}

/// Esc in an app, or Pause in the menu bar, for one chat. The chat stays stopped, on disk first, so neither a restart
/// nor its next schedule takes it down. The helper exits with it, so the leases of every chat end here, before the
/// answer: nothing that was let in under them runs or reads any more (ADR 0007). `Err` when the stop holds but is not
/// saved: the helper then keeps its marker, and the owner hears it.
fn owner_stop(
    home: &Path,
    caller_key: &str,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let mut saved = Ok(());
    if caller_key != OWNER_KEY {
        saved = latch::set(home, &[latch::LatchScope::Paused(caller_key.to_string())]);
        let cards = steer::advance(home, caller_key, steer::Steer::OwnerStop);
        lease::for_home(home).stop_run(caller_key);
        outbox.close_steps(&cards);
    }
    let leases = lease::for_home(home);
    leases.disarm_kill_switch();
    let revoked = leases.revoke(None);
    policy::note_stopped(home, &revoked);
    broker::for_home(home).kill_switch_abort(true);
    step::revoke_all(home);
    let _ = outbox.retire_all_hands_cards("kill_switch");
    witness::clear_all(home);
    live::for_home(home).clear_all();
    log::for_home(home).clear_all();
    outbox.show_in_menu_bar();
    saved.map(|()| HandsReply::Ack)
}

fn handle_witness_pick(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: String,
    window_id: Option<u32>,
) -> Result<HandsReply, String> {
    check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(HandsRefusalCode::PermissionDenied
            .format("hands_witness_pick is only allowed from the owner window"));
    }
    lease::refresh_kill_switch_from_broker(home);
    let (permit, allow_browser) = verbs::mint_target_permit(home, &bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let electron = permit.electron();
    drop(permit);
    let now_ms = crate::queue::now_ms();
    if !lease::for_home(home).has_any_lease_for_bundle(&verified_bundle, now_ms) {
        return Err(HandsRefusalCode::AppDenied
            .format("hands_witness_pick requires an active Hands lease for this app"));
    }
    let broker = broker::for_home(home);
    let ticket = broker.app_ticket(&verified_bundle);
    signin::refuse_picture(home, &verified_bundle)?;
    let mut payload = json!({
        "expected_bundle_id": verified_bundle,
        "expected_team_id": verified_team,
        "electron": electron,
        "allow_browser": allow_browser,
        "allow_picker": true,
    });
    if let Some(wid) = window_id {
        payload["window_id"] = json!(wid);
    }
    let data = broker.run_picture(
        "witness_pick",
        &ticket,
        payload,
        &gate::Authority::AppView {
            bundle_id: verified_bundle.clone(),
        },
        broker::BRIDGE_WAIT,
    )?;
    store_picked_witness(home, &ticket, &data)
}

fn store_picked_witness(
    home: &Path,
    ticket: &broker::AppTicket,
    data: &Value,
) -> Result<HandsReply, String> {
    let verified_bundle = ticket.bundle_id();
    if data.get("handoff").and_then(Value::as_bool) == Some(true) {
        witness::clear_latest(home);
        let detail = data
            .get("detail")
            .and_then(Value::as_str)
            .unwrap_or("pixel_witness_unavailable");
        log::for_home(home).record(log::NewStepLog {
            ts_ms: crate::queue::now_ms(),
            session_id: None,
            bundle_id: verified_bundle.to_string(),
            verb: "witness_pick".into(),
            status: log::StepLogStatus::Handoff,
            summary: format!("handoff: pixel_witness_unavailable ({detail})"),
            ring_png_id: None,
            ring: None,
        });
        return Err(
            HandsRefusalCode::Handoff.format(&format!("pixel_witness_unavailable: {detail}"))
        );
    }
    let finish_ms = crate::queue::now_ms();
    if !lease::for_home(home).has_any_lease_for_bundle(verified_bundle, finish_ms) {
        broker::for_home(home).request_witness_evict(verified_bundle);
        return Err(
            HandsRefusalCode::AppDenied.format("Hands lease ended while window picker was open")
        );
    }
    let png_b64 = data
        .get("png_b64")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            witness::clear_latest(home);
            HandsRefusalCode::Handoff.format("pixel_witness_unavailable: helper returned no PNG")
        })?;
    let claimed_sha = data
        .get("png_sha256")
        .and_then(Value::as_str)
        .or_else(|| data.get("sha256").and_then(Value::as_str));
    let window_title = data
        .get("window_title")
        .or_else(|| data.get("window"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let width = data.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
    let height = data.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
    let keep = || {
        witness::store_png_b64(
            home,
            png_b64,
            claimed_sha,
            verified_bundle,
            &window_title,
            width,
            height,
            None,
            finish_ms,
        )
    };
    let kept = broker::for_home(home).if_open(ticket, keep);
    let stored = kept.ok_or_else(|| steer::SIGNED_IN.told())?.map_err(|e| {
        witness::clear_latest(home);
        HandsRefusalCode::Handoff.format(&format!("pixel_witness_unavailable: {e}"))
    })?;
    #[cfg(test)]
    run_after_picked_witness_store_hook();
    evict_picked_witness_if_lease_ended(home, verified_bundle)?;
    signin::refuse_picture(home, verified_bundle).inspect_err(|_| {
        witness::clear_bundle(home, verified_bundle);
        broker::for_home(home).request_witness_evict(verified_bundle);
    })?;
    let verified_b64 = witness::read_png_b64(home, &stored.png_sha256, finish_ms)?;
    log::for_home(home).record(log::NewStepLog {
        ts_ms: finish_ms,
        session_id: None,
        bundle_id: stored.bundle_id.clone(),
        verb: "witness_pick".into(),
        status: log::StepLogStatus::Ok,
        summary: format!("witness_pick {}", stored.window_title),
        ring_png_id: Some(stored.png_sha256.clone()),
        ring: None,
    });
    Ok(HandsReply::WitnessPick {
        bundle_id: stored.bundle_id,
        window_title: stored.window_title,
        png_sha256: stored.png_sha256,
        png_b64: verified_b64,
        content_type: "image/png".into(),
        width: stored.width,
        height: stored.height,
    })
}

#[cfg(test)]
std::thread_local! {
    static AFTER_PICKED_WITNESS_STORE_HOOK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_after_picked_witness_store_hook(hook: Box<dyn FnOnce()>) {
    AFTER_PICKED_WITNESS_STORE_HOOK.with(|cell| cell.set(Some(hook)));
}

#[cfg(test)]
fn run_after_picked_witness_store_hook() {
    if let Some(hook) = AFTER_PICKED_WITNESS_STORE_HOOK.with(|cell| cell.take()) {
        hook();
    }
}

fn evict_picked_witness_if_lease_ended(home: &Path, verified_bundle: &str) -> Result<(), String> {
    if lease::for_home(home).has_any_lease_for_bundle(verified_bundle, crate::queue::now_ms()) {
        return Ok(());
    }
    witness::clear_bundle(home, verified_bundle);
    let had_live = live::for_home(home).clear_bundle(verified_bundle);
    let broker = broker::for_home(home);
    broker.request_witness_evict(verified_bundle);
    if had_live {
        broker.request_live_stream_stop(Some(verified_bundle));
    }
    Err(HandsRefusalCode::AppDenied.format("Hands lease ended while storing picked witness"))
}

fn handle_pane_state(home: &Path, caller: &HandsCaller) -> Result<HandsReply, String> {
    check_owner_not_under_holder(caller)?;
    lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let broker = broker::for_home(home);
    let leases = lease::for_home(home);
    let st = broker.status();
    let active_leases: Vec<Value> = leases
        .list(None, now_ms)
        .into_iter()
        .filter_map(|l| serde_json::to_value(l).ok())
        .collect();
    let step_log = log::for_home(home);
    let ax_outline = step_log
        .latest_ax_outline()
        .and_then(|o| serde_json::to_value(o).ok());
    let latest_witness = witness::latest(home, now_ms).and_then(|w| serde_json::to_value(w).ok());
    let log_entries: Vec<Value> = step_log
        .entries()
        .into_iter()
        .filter_map(|e| serde_json::to_value(e).ok())
        .collect();
    let (takeovers, sign_in_locks) = signin::pane_rows(home);
    Ok(HandsReply::PaneState {
        available: st.available,
        kill_switch_ready: leases.is_kill_switch_ready(),
        stopped: !latch::scopes(home).is_empty(),
        hotkey: lease::KILL_SWITCH_HOTKEY.to_string(),
        leases: active_leases,
        ax_outline,
        latest_witness,
        log: log_entries,
        takeovers,
        sign_in_locks,
    })
}

fn handle_kill_switch(
    home: &Path,
    caller: &HandsCaller,
    reason: Option<String>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    if caller.peer_sig_ok {
        check_verified_helper(caller)?;
    } else {
        check_owner_not_under_holder(caller)?;
    }
    let from_helper = caller.peer_sig_ok;
    let why = reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if from_helper { "hotkey" } else { "pane_stop" });
    let (leases_ended, jobs_aborted, cards_retired) = stop_all(home, from_helper, why, outbox)?;
    Ok(HandsReply::KillSwitch {
        leases_ended,
        jobs_aborted,
        cards_retired,
    })
}

/// Ends every lease, approval, job and card, and sets the durable latch. Returns the counts of ended leases, aborted
/// jobs and retired cards. `Err`: all of that happened, and the stop is not on disk.
fn stop_all(
    home: &Path,
    from_helper: bool,
    why: &str,
    outbox: &impl OutboxBridge,
) -> Result<(u32, u32, u32), String> {
    // Shut the gate in memory BEFORE revoking leases or writing disk, so no pre-stop lease, op, or queued job can
    // reach the helper while revocation and disk persistence run.
    let stopping = latch::begin_stop(home, &[latch::LatchScope::All]);
    let leases = lease::for_home(home);
    leases.disarm_kill_switch();
    let revoked = leases.revoke(None);
    policy::note_stopped(home, &revoked);
    let leases_ended = revoked.len() as u32;
    let (in_flight_aborted, queued_dropped) = broker::for_home(home).kill_switch_abort(from_helper);
    step::revoke_all(home);
    steer::stop_all(home);
    witness::clear_all(home);
    live::for_home(home).clear_all();
    let step_log = log::for_home(home);
    step_log.clear_all();
    let saved = latch::persist(home);
    let cards_retired = outbox.retire_all_hands_cards("kill_switch");
    drop(stopping);
    let jobs_aborted = in_flight_aborted.saturating_add(queued_dropped);
    step_log.record(log::NewStepLog {
        ts_ms: crate::queue::now_ms(),
        session_id: None,
        bundle_id: "*".into(),
        verb: "kill_switch".into(),
        status: if in_flight_aborted > 0 {
            log::StepLogStatus::MayHaveRun
        } else {
            log::StepLogStatus::Handoff
        },
        summary: format!(
            "kill-switch ({why}): ended {leases_ended} lease(s), aborted {in_flight_aborted} in-flight / {queued_dropped} queued job(s)"
        ),
        ring_png_id: None,
        ring: None,
    });
    saved.map(|()| (leases_ended, jobs_aborted, cards_retired))
}

/// A helper that stopped and exited without reaching the core left a marker: the stop it stands for happens now.
pub fn absorb_helper_stop(home: &Path, outbox: &impl OutboxBridge) {
    let Some(seen) = latch::markers_if_waiting(home) else {
        return;
    };
    // Keep the markers on disk (and Standing::Shut in memory) until pre-stop leases/ops/steps are revoked and the
    // durable latch is written, then remove exactly the ones seen here: one that came since is another stop.
    if stop_all(home, true, "helper_stop", outbox).is_ok() {
        seen.remove_best_effort(home);
    }
}

fn handle_bridge_op(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    match req {
        HandsReq::CalendarList { from, to, calendar } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "calendar_list",
                json!({"from": from, "to": to, "calendar": calendar}),
            )
        }
        HandsReq::CalendarGet { event_id, calendar } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "calendar_get",
                json!({"event_id": event_id, "calendar": calendar}),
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
            )
        }
        HandsReq::NotesSearch { query, limit } => {
            check_bridge_caller(caller)?;
            run_bridge_read(
                home,
                "notes_search",
                json!({"query": query, "limit": limit}),
            )
        }
        HandsReq::NotesRead { note_id } => {
            check_bridge_caller(caller)?;
            run_bridge_read(home, "notes_read", json!({"note_id": note_id}))
        }
        HandsReq::ShortcutList => {
            check_bridge_caller(caller)?;
            run_bridge_read(home, "shortcut_list", json!({}))
        }
        other => handle_bridge_write(home, caller, other, outbox),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_helper_next(
    home: &Path,
    caller: &HandsCaller,
    helper_version: Option<String>,
    granted_apps: Vec<String>,
    protocol_version: Option<u32>,
    kill_switch_ready: Option<bool>,
    control_only: bool,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    check_verified_helper(caller)?;
    let broker = broker::for_home(home);
    if let Some(pid) = caller.peer_pid {
        broker.record_helper_pid(pid);
    }
    // HelperNext MUST NEVER flip kill_switch_ready false -> true, and an outdated helper below
    // `HANDS_ACT_PROTOCOL` is always treated as unarmed. On an unarmed poll, ONLY a real
    // armed/leased -> unarmed transition bumps arm_epoch, revokes StepBook, and retires Hands cards.
    // Idle unarmed polls with 0 leases never wipe pending 30-min cards or sabotage kill_switch_arm.
    let current_helper = protocol_version.unwrap_or(1) >= gate::HANDS_ACT_PROTOCOL;
    if !(current_helper && kill_switch_ready.unwrap_or(false)) {
        let leases = lease::for_home(home);
        if let Some(revoked) = leases.handle_passive_unarmed_poll() {
            step::revoke_all(home);
            let _ = outbox.retire_all_hands_cards("kill_switch");
            if live::for_home(home).clear_all() {
                broker.request_live_stream_stop(None);
            }
            if !revoked.is_empty() {
                witness::clear_all(home);
                log::for_home(home).clear_all();
            }
        }
        let _ = broker.abort_queued_mutating_jobs();
    }
    for bid in live::for_home(home).reap_expired(crate::queue::now_ms()) {
        broker.request_live_stream_stop(Some(&bid));
    }
    let wait = if control_only {
        broker::CONTROL_POLL_WAIT
    } else {
        broker::POLL_WAIT
    };
    let job = broker
        .next_with_options(
            helper_version,
            granted_apps,
            protocol_version,
            control_only,
            wait,
        )
        .and_then(|j| serde_json::to_value(j).ok());
    Ok(HandsReply::HelperJob { job })
}

/// Dispatches one authenticated `HandsReq` on the local core.
pub fn handle_request(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    // Pause and Esc leave the marker before the helper reports them: the report is the stop it stands for, not one the
    // core missed. Any other request takes a marker that waits as a stop of everything.
    if !matches!(req, HandsReq::OwnerStop { .. }) {
        absorb_helper_stop(home, outbox);
    }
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
                let t = t.trim();
                let probe = nunchiro_safety::AppIdentity {
                    bundle_id: Some(t),
                    ..nunchiro_safety::AppIdentity::default()
                };
                if nunchiro_safety::check_hard_denylist(&probe).is_some() {
                    return false;
                }
                matches!(
                    t,
                    "com.apple.iCal"
                        | "com.apple.reminders"
                        | "com.apple.Notes"
                        | "com.apple.shortcuts"
                ) || allowlist::AllowlistStore::with_lock(home, |s| Ok(s.lookup_active(t).is_ok()))
                    .unwrap_or(false)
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
            protocol_version,
            kill_switch_ready,
            control_only,
        } => handle_helper_next(
            home,
            caller,
            helper_version,
            granted_apps,
            protocol_version,
            kill_switch_ready,
            control_only,
            outbox,
        ),
        HandsReq::GuideHidden { guide_id } => {
            check_verified_helper(caller)?;
            guide::finish(home, guide_id);
            Ok(HandsReply::Ack)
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
            if let Some(late) = broker::for_home(home).done(id, outcome)?
                && late.caller_key != OWNER_KEY
            {
                outbox.tell_session(&late.caller_key, late.line());
            }
            Ok(HandsReply::Ack)
        }
        other => handle_bridge_op(home, caller, other, outbox),
    }
}

#[cfg(test)]
#[path = "hands_tests.rs"]
mod tests;

#[cfg(test)]
mod fast_tests;
