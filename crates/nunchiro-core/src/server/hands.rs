//! Unix socket routing for `nunchiro_wire::HandsReq` envelopes without adding legacy `Request`
//! variants (R2 freeze).
use super::{Registry, inside_token, token_equal};
use crate::caps::Reach;
use crate::hands::{HandsCaller, OutboxBridge, OutboxStageTx, StagedCard, peer_sig};
use crate::sessions::Sessions;
use crate::sessions::hands::{AnswerOrigin, ApprovedRun, Claimed};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq, WireEnvelope, WireResponse};
use serde_json::Value;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;

/// Returns `true` when `line` carries a JSON envelope whose `request.op` belongs to the `hands_*`
/// domain, so it is deserialized as `WireEnvelope<HandsReq>` instead of legacy `api::Request`.
pub(super) fn is_hands_line(line: &str) -> bool {
    #[derive(serde::Deserialize)]
    struct PeekReq {
        op: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct PeekEnv {
        request: Option<PeekReq>,
    }
    serde_json::from_str::<PeekEnv>(line)
        .ok()
        .and_then(|e| e.request)
        .and_then(|r| r.op)
        .is_some_and(|op| op.starts_with("hands_"))
}

/// Evaluates live effective `Reach` for session `session_id`, honoring `reach_enabled()` and live
/// `<home>/team/<bot>/reach.json` revocations along the session's teammate lineage (fail-closed).
fn resolve_live_reach(reg: &Sessions, home: &Path, session_id: &str) -> Option<Reach> {
    if !reg.reach_enabled() {
        return None;
    }
    let meta = reg.session_meta(session_id).ok()?;
    let mut effective = meta.reach?;
    let mut cur_id = Some(session_id.to_string());
    for _ in 0..16 {
        let Some(id) = cur_id else { break };
        let Ok(m) = reg.session_meta(&id) else {
            return None;
        };
        if let Some(r) = m.reach {
            effective.private &= r.private;
            effective.hands &= r.hands;
        }
        if let Some(bot_id) = m.teammate.as_deref() {
            match crate::team::reach::load(home, bot_id) {
                Ok(Some(live)) => {
                    effective.private &= live.private;
                    effective.hands &= live.hands;
                }
                Ok(None) => {}
                Err(_) => return None,
            }
        }
        cur_id = m.parent.clone();
    }
    if cur_id.is_some() {
        return None;
    }
    Some(effective)
}

fn check_local_peer(peer: &std::io::Result<crate::peer::Peer>, owner: bool) -> Result<(), String> {
    // PeerAccess::LocalOnly: refuse relayed/SSH/unreadable peers server-side.
    if crate::peer::maybe_relay(peer) {
        return Err(HandsRefusalCode::LocalOnly
            .format("hands and Layer 1 bridge calls are local-only; relayed peers are refused"));
    }
    let Ok(p) = peer else {
        return Err(HandsRefusalCode::PermissionDenied.format("peer identity unavailable"));
    };
    if p.uid != unsafe { libc::geteuid() } {
        return Err(HandsRefusalCode::PermissionDenied.format("peer uid mismatch"));
    }
    if !owner && crate::judge::outside(p).is_err() {
        return Err(
            HandsRefusalCode::PermissionDenied.format("judge run cannot access Layer 1 bridges")
        );
    }
    Ok(())
}

fn resolve_caller(
    stream: &UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    token: &str,
    sessions: &Registry,
    home: &Path,
    presented_token: &str,
    needs_peer_sig: bool,
) -> Result<HandsCaller, String> {
    let outside_token = presented_token.starts_with(crate::tokens::SECRET_PREFIX);
    let mut owner = token_equal(presented_token.as_bytes(), token.as_bytes());
    let mut effective_token = presented_token.to_string();
    if owner && let Some(session_token) = inside_token(peer, sessions)? {
        effective_token = session_token;
        owner = false;
    }
    check_local_peer(peer, owner)?;
    // Fail-closed: if the peer descends from ANY Nunchiro holder (including a second NUNCHIRO_HOME
    // core's agent shell), treat it as under_holder so it can never pose as an outside owner.
    let under_holder = if owner {
        match peer {
            Ok(p) => crate::peer::under_holder(p).unwrap_or(true),
            Err(_) => true,
        }
    } else {
        false
    };
    let (session_id, reach, binding_epoch) = if !owner && !outside_token {
        let mut reg = sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let caller = reg
            .agent_caller(&effective_token)
            .map_err(|_| HandsRefusalCode::PermissionDenied.format("unauthorized"))?;
        // TokenAccess::Never: refuse token-originated sessions even via their session token.
        if reg.token_of(&caller).is_some() {
            return Err(HandsRefusalCode::PermissionDenied
                .format("token-originated sessions cannot access Layer 1 bridges"));
        }
        crate::sessions::hands_steer::seen(&mut reg, &caller.id);
        let reach = resolve_live_reach(&reg, home, &caller.id);
        let epoch = reg
            .session_meta(&caller.id)
            .ok()
            .and_then(|m| m.started_at)
            .unwrap_or(1)
            .max(1);
        (Some(caller.id), reach, epoch)
    } else {
        (None, None, 1)
    };
    let core_under_holder = if needs_peer_sig {
        crate::peer::self_under_holder().unwrap_or(true)
    } else {
        false
    };
    let (peer_sig_ok, peer_sig_err) = if needs_peer_sig {
        let policy = peer_sig::default_policy_for_current_core();
        match peer_sig::verify_stream_peer_signature(stream, &policy) {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        }
    } else {
        (false, None)
    };
    Ok(HandsCaller {
        owner,
        owner_window: false,
        under_holder,
        core_under_holder,
        session_id,
        reach,
        binding_epoch,
        outside_token,
        peer_sig_ok,
        peer_sig_err,
        peer_pid: peer.as_ref().ok().map(|p| p.pid),
    })
}

struct RegistryOutbox<'a> {
    sessions: &'a <Registry as std::ops::Deref>::Target,
    caller_key: String,
}

struct LockedRegistryStageTx<'a> {
    reg: &'a mut Sessions,
    caller_key: &'a str,
}

fn clean_outbox_source(source: Option<&str>) -> Option<String> {
    source
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
                .take(crate::outbox::SOURCE_MAX)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
}

impl OutboxStageTx for LockedRegistryStageTx<'_> {
    fn stage_card(
        &mut self,
        op: &str,
        args: &Value,
        source: Option<&str>,
        effect_id: &str,
    ) -> Result<StagedCard, String> {
        let shown = crate::outbox::check(op, args)?;
        if self.reg.queue.has_linked_outward_cards() {
            let _ = self.reg.queue.tick_and_purge_effect_cards();
        }
        let waiting = self.reg.outbox_count();
        if waiting >= crate::outbox::CARDS_MAX {
            return Err(format!(
                "{waiting} Outbox cards already wait for the user: stage more once they answer"
            ));
        }
        let ask = crate::queue::OwnerAsk::Outward {
            tool: op.to_string(),
            args: args.clone(),
            source: clean_outbox_source(source),
            new_domains: Vec::new(),
            from: self.caller_key.to_string(),
            hash: crate::approval::outward_call_hash(op, args),
            yes_at: None,
            lines: shown.lines.clone(),
            effect: Some(shown.effect.clone()),
            effect_id: Some(effect_id.to_string()),
        };
        let card_id = self.reg.queue.ask_owner(self.caller_key, ask)?;
        let (stored_session, stored_effect_id) = self
            .reg
            .queue
            .owner_decision(&card_id)
            .map(|d| {
                let eid = match d.owner {
                    Some(crate::queue::OwnerAsk::Outward { effect_id, .. }) => effect_id,
                    _ => None,
                };
                (d.session_id, eid.unwrap_or_else(|| effect_id.to_string()))
            })
            .unwrap_or_else(|| (self.caller_key.to_string(), effect_id.to_string()));
        if stored_effect_id != effect_id {
            if stored_session != self.caller_key {
                return Err(HandsRefusalCode::EffectBlocked
                    .format("reused Outbox card belongs to another session"));
            }
            return Ok(StagedCard {
                card_id,
                effect_id: stored_effect_id,
                reused: true,
            });
        }
        Ok(StagedCard {
            card_id,
            effect_id: stored_effect_id,
            reused: false,
        })
    }

    fn rollback_card(&mut self, card_id: &str) {
        let _ = self.reg.queue.answer_owner(|i| i.id == card_id);
    }

    fn purge_dead_cards(&mut self) {
        let _ = self.reg.queue.purge_dead_effect_cards();
    }
}

impl OutboxBridge for RegistryOutbox<'_> {
    fn with_stage_tx<T>(
        &self,
        f: impl FnOnce(&mut dyn OutboxStageTx) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut reg = self
            .sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let mut tx = LockedRegistryStageTx {
            reg: &mut reg,
            caller_key: &self.caller_key,
        };
        f(&mut tx)
    }

    fn spend_card(&self, effect_id: &str, op: &str, args_hash: &str) -> Result<String, String> {
        let mut reg = self
            .sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let now_ms = crate::queue::now_ms();
        // Advance any matured UndoWindow approvals immediately before spending.
        reg.expire_outbox(now_ms);
        let spent = reg
            .queue
            .outbox_spend_for_effect(&self.caller_key, effect_id, op, args_hash, now_ms)
            .ok_or_else(|| {
                HandsRefusalCode::EffectBlocked.format(
                    "no approved unspent Outbox card for this caller matches effect_id and args",
                )
            })?;
        Ok(spent.id)
    }

    fn ask_hands_card(&self, ask: crate::queue::OwnerAsk) -> Result<String, String> {
        let mut reg = self
            .sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        reg.queue.ask_owner(&self.caller_key, ask)
    }

    fn ask_hands_step(
        &self,
        ask: crate::queue::OwnerAsk,
        step: crate::hands::step::NewStep,
    ) -> Result<String, String> {
        let mut reg = self
            .sessions
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let now_ms = crate::queue::now_ms();
        crate::hands::step::raise(&mut reg.queue, &self.caller_key, ask, step, now_ms)
    }

    fn close_steps(&self, cards: &[String]) {
        if !cards.is_empty()
            && let Ok(mut reg) = self.sessions.lock()
        {
            crate::sessions::hands_steer::close_cards(&mut reg, cards, false);
        }
    }

    fn tell_session(&self, session_id: &str, text: String) {
        if let Ok(mut reg) = self.sessions.lock()
            && let Err(e) = reg.memory_line(session_id, text)
        {
            eprintln!("hands: a session did not hear its line: {e}");
        }
    }

    fn retire_hands_cards_for_bundle(&self, bundle_id: &str) {
        if let Ok(mut reg) = self.sessions.lock() {
            crate::sessions::hands::retire_bundle_cards(&mut reg, bundle_id);
        }
    }

    fn retire_hands_cards_for_session_bundle(&self, session_id: &str, bundle_id: &str) -> u32 {
        self.sessions
            .lock()
            .map(|mut reg| {
                crate::sessions::hands::retire_session_bundle_cards(&mut reg, session_id, bundle_id)
            })
            .unwrap_or(0)
    }

    fn retire_all_hands_cards(&self, reason: &str) -> u32 {
        self.sessions
            .lock()
            .map(|mut reg| crate::sessions::hands::retire_all_hands_cards(&mut reg, reason))
            .unwrap_or(0)
    }
}

/// Authorizes a verified `Nunchiro Hands.app` helper call through `nunchiro_safety::authorize`.
pub(crate) fn authorize_verified_helper_request(
    req: HandsReq,
) -> Result<nunchiro_safety::Authorized<HandsReq>, String> {
    nunchiro_safety::authorize(req, nunchiro_safety::CallerClass::Hands)
        .map_err(|e| HandsRefusalCode::PermissionDenied.format(&e.to_string()))
}

/// Handles one `WireEnvelope<HandsReq>` connection on `core.sock` and writes `WireResponse<HandsReply>`.
pub(super) fn handle_connection(
    stream: &mut UnixStream,
    peer: &std::io::Result<crate::peer::Peer>,
    line: &str,
    token: &str,
    sessions: &Registry,
    home: &Path,
) -> Result<(), String> {
    let response: WireResponse<HandsReply> = (|| {
        if !line.ends_with('\n') {
            return Err("incomplete or oversized request".into());
        }
        let env: WireEnvelope<HandsReq> = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let is_hands_peer = peer
            .as_ref()
            .map_or(true, |p| peer_sig::is_hands_helper_peer(stream, p));
        let req = if is_hands_peer {
            authorize_verified_helper_request(env.request)?.into_request()
        } else {
            env.request
        };
        if matches!(
            req,
            HandsReq::WitnessPick { .. }
                | HandsReq::LiveStreamStart { .. }
                | HandsReq::LiveStreamStop { .. }
                | HandsReq::LiveFrame { .. }
        ) {
            return Err(HandsRefusalCode::PermissionDenied.format(&format!(
                "{} is only allowed from the owner window",
                req.op_name()
            )));
        }
        let needs_sig = matches!(
            req,
            HandsReq::HelperNext { .. }
                | HandsReq::HelperDone { .. }
                | HandsReq::LiveFramePush { .. }
                | HandsReq::OwnerStop { .. }
        ) || (is_hands_peer && matches!(req, HandsReq::KillSwitch { .. }));
        let caller = resolve_caller(stream, peer, token, sessions, home, &env.token, needs_sig)?;
        let outbox = RegistryOutbox {
            sessions,
            caller_key: caller.caller_key().to_string(),
        };
        crate::hands::handle_request(home, &caller, req, &outbox)
    })();
    let mut bytes = serde_json::to_vec(&response).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    stream.write_all(&bytes).map_err(|e| e.to_string())
}

/// An owner answer from the owner socket or a verified relay.
pub(crate) fn answer_owner_off_lock(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    request: crate::api::Request,
) -> crate::api::Response {
    answer_with_origin(registry, stopping, AnswerOrigin::Other, request)
}

/// An owner answer from a page connection: `local` is this Mac's own window, not a paired browser.
pub(crate) fn answer_page(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    local: bool,
    request: crate::api::Request,
) -> crate::api::Response {
    let origin = if local {
        AnswerOrigin::LocalWindow
    } else {
        AnswerOrigin::Other
    };
    answer_with_origin(registry, stopping, origin, request)
}

/// Runs an owner `Request::Answer` off the session registry lock: briefly checks whether the card
/// is a Hands `Lease`/`Step` approval, drops the lock, launches/arms the helper kill-switch
/// strictly off-lock, and claims the Yes. Every other answer goes to `templates::dispatch::answer_owner_off_lock`.
///
/// `origin` says which door the answer came through: a Hands Yes is taken from this Mac's window only.
fn answer_with_origin(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    origin: AnswerOrigin,
    request: crate::api::Request,
) -> crate::api::Response {
    if stopping.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("core is stopping".into());
    }
    let target = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        crate::sessions::hands::pending_hands_approval_for_request(&sessions, &request)
    };
    if let Some(target) = target {
        if origin != AnswerOrigin::LocalWindow {
            return Err(crate::sessions::hands::WINDOW_ONLY.into());
        }
        crate::hands::absorb_helper_stop(
            &target.home,
            &RegistryOutbox {
                sessions: registry,
                caller_key: "owner".into(),
            },
        );
        crate::sessions::hands::arm_hands_approval_off_lock(&target)?;
        let claimed = {
            let mut reg = registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?;
            check_still_hands(&reg, &target)?;
            // The helper can have stopped on the hotkey while it was armed for this Yes.
            if crate::hands::latch::marker_waits(&target.home) {
                return Err(crate::hands::latch::stopped());
            }
            let now_ms = crate::queue::now_ms();
            crate::sessions::hands::claim_hands_yes(&mut reg, &target.item, origin, now_ms)
        };
        crate::team::wake_goals(registry);
        return match claimed? {
            Claimed::Done(reply) => Ok(*reply),
            Claimed::Run(run) => start_approved(registry, *run),
        };
    }
    crate::templates::dispatch::answer_owner_off_lock(registry, stopping, request)
}

/// A session whose Hands Reach the owner took away while its card waited runs nothing on a Yes.
fn check_still_hands(
    reg: &Sessions,
    target: &crate::sessions::hands::PendingYes,
) -> Result<(), String> {
    let gone = reg.session_meta(&target.session_id).is_ok()
        && !resolve_live_reach(reg, &target.home, &target.session_id).is_some_and(|r| r.hands);
    if gone {
        return Err(HandsRefusalCode::ReachDenied
            .format("this chat may not use Mac apps any more, so nothing ran"));
    }
    Ok(())
}

/// Runs a claimed Step on its own thread: the window that sent the Yes keeps answering meanwhile, and the registry
/// stays free. Every run is a Yes of this Mac's window today; another verified door would call this same function.
fn start_approved(registry: &Registry, run: ApprovedRun) -> crate::api::Response {
    start_approved_with(registry, run, |job| {
        std::thread::Builder::new()
            .name("hands-yes".into())
            .spawn(job)
            .map(drop)
    })
}

/// `start_approved` on the thread `spawn` makes. When there is none, the Step ends as one that never ran.
fn start_approved_with(
    registry: &Registry,
    run: ApprovedRun,
    spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
) -> crate::api::Response {
    // Shared with the thread, so a thread that never starts leaves the run here.
    let waiting = std::sync::Arc::new(std::sync::Mutex::new(Some(run)));
    let take = |slot: &std::sync::Mutex<Option<ApprovedRun>>| {
        slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    };
    let job = {
        let (registry, waiting) = (registry.clone(), waiting.clone());
        move || {
            let Some(run) = take(&waiting) else { return };
            let outbox = RegistryOutbox {
                sessions: &registry,
                caller_key: run.open.step.session_id.clone(),
            };
            let session_id = run.open.step.session_id.clone();
            let line = crate::hands::verbs::run_approved(
                &run.home,
                run.open,
                &run.summary,
                &run.app,
                &outbox,
            );
            crate::hands::broker::for_home(&run.home).unpin_snapshot(&run.card_id);
            outbox.tell_session(&session_id, line);
        }
    };
    let Err(e) = spawn(Box::new(job)) else {
        return Ok(crate::api::Reply::Ack);
    };
    if let Some(run) = take(&waiting) {
        let session_id = run.open.step.session_id.clone();
        crate::hands::step::give_back(&run.home, &run.card_id, run.open);
        let line = format!(
            "The owner said yes to your Hands Step ({}) in {}, but Nunchiro could not start it, so nothing ran. Take a fresh snapshot and ask again if it is still needed.",
            run.summary, run.app
        );
        if let Ok(mut reg) = registry.lock()
            && let Err(e) = reg.memory_line(&session_id, line)
        {
            eprintln!("hands: a session did not hear its line: {e}");
        }
    }
    Err(format!(
        "the approved action did not start, so nothing ran: {e}"
    ))
}

/// Handles an authorized owner-window WebSocket `HandsReq` using the shared `RegistryOutbox`.
/// Explicitly restricted to Hands Control Pane operations (`PaneState`, `KillSwitch`,
/// `WitnessShot`, `WitnessPick`, `LiveStreamStart`, `LiveStreamStop`, `LiveFrame`).
pub(crate) fn handle_owner_window_hands(
    sessions: &Registry,
    home: &Path,
    req: HandsReq,
) -> WireResponse<HandsReply> {
    if !matches!(
        req,
        HandsReq::PaneState
            | HandsReq::KillSwitch { .. }
            | HandsReq::Resume
            | HandsReq::Takeover { .. }
            | HandsReq::HandBack { .. }
            | HandsReq::WitnessShot { .. }
            | HandsReq::WitnessPick { .. }
            | HandsReq::LiveStreamStart { .. }
            | HandsReq::LiveStreamStop { .. }
            | HandsReq::LiveFrame { .. }
    ) {
        return Err(HandsRefusalCode::PermissionDenied.format(
            "owner window websocket only allows hands pane, kill switch, resume, takeover, witness, and live stream control ops",
        ));
    }
    let under = crate::peer::self_under_holder().unwrap_or(true);
    let caller = HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: under,
        core_under_holder: under,
        session_id: None,
        reach: None,
        binding_epoch: 1,
        outside_token: false,
        peer_sig_ok: false,
        peer_sig_err: None,
        peer_pid: None,
    };
    let outbox = RegistryOutbox {
        sessions,
        caller_key: "owner".to_string(),
    };
    crate::hands::handle_request(home, &caller, req, &outbox)
}

#[cfg(test)]
#[path = "hands_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "hands_spawn_tests.rs"]
mod spawn_tests;
