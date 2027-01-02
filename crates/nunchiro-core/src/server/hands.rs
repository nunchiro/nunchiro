//! Unix socket routing for `nunchiro_wire::HandsReq` envelopes without adding legacy `Request`
//! variants (R2 freeze).
mod fill;

use super::{Registry, inside_token, token_equal};
use crate::caps::Reach;
use crate::hands::{HandsCaller, HandsDoor, OutboxBridge, OutboxStageTx, StagedCard, peer_sig};
use crate::sessions::Sessions;
use crate::sessions::hands::{AnswerOrigin, ApprovedRun, Claimed};
use nunchiro_wire::{HandsRefusalCode, HandsReply, HandsReq, WireEnvelope, WireResponse};
use serde_json::Value;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;

pub(crate) use fill::{allow_fill, list_for_card};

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

/// Works out the door of session `session_id` from what the owner set, now. Everyone the session comes from counts: a
/// limit on any of them is a limit on it. Anything that cannot be read shuts the door.
fn resolve_door(reg: &Sessions, home: &Path, session_id: &str) -> HandsDoor {
    let Some(lineage) = crate::sessions::hands_lineage(reg, session_id) else {
        return HandsDoor::Closed;
    };
    if lineage
        .iter()
        .any(|m| m.kind == crate::api::AgentKind::Shell)
    {
        return HandsDoor::Closed;
    }
    let remote = reg.is_remote_session(session_id)
        || lineage.iter().any(|m| {
            reg.is_remote_session(&m.id)
                || m.machine.is_some()
                || m.remote_worker
                || m.machine_access.is_some()
        });
    if remote {
        return HandsDoor::Closed;
    }
    // With Reach on, a recorded Reach already carries the bot's, so a bot without a file of its own adds nothing.
    let carried = reg.reach_enabled() && lineage[0].reach.is_some();
    // A recorded Reach is the owner's word on the chat, also while the setting is off: no card widens it.
    let mut by_reach = false;
    let mut private = true;
    for m in &lineage {
        if let Some(r) = m.reach {
            if !r.hands {
                return HandsDoor::Closed;
            }
            by_reach = true;
            private &= r.private;
        }
        for bot in [&m.teammate, &m.grants_bot].into_iter().flatten() {
            by_reach = true;
            match crate::team::reach::load(home, bot) {
                Ok(Some(live)) if live.hands => private &= live.private,
                Ok(None) if carried => {}
                _ => return HandsDoor::Closed,
            }
        }
    }
    if by_reach {
        HandsDoor::ByReach { private }
    } else {
        HandsDoor::ByOwnerCard
    }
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
    if owner && let Some(session_token) = inside_token(peer, sessions, None)?.0 {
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
    let (session_id, reach, door, binding_epoch) = if !owner && !outside_token {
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
        let door = resolve_door(&reg, home, &caller.id);
        let epoch = reg
            .session_meta(&caller.id)
            .ok()
            .and_then(|m| m.started_at)
            .unwrap_or(1)
            .max(1);
        (Some(caller.id), reach, door, epoch)
    } else {
        (None, None, HandsDoor::Closed, 1)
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
        door,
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
        crate::sessions::hands::ask_card(&mut reg, &self.caller_key, ask)
    }

    fn preview_open(&self, card_id: &str, session: &str, bundle: &str) -> bool {
        use crate::queue::OwnerAsk;
        self.sessions.lock().is_ok_and(|reg| {
            reg.queue.owner_decision(card_id).is_some_and(|item| {
                item.session_id == session
                    && match item.owner {
                        Some(OwnerAsk::Step { hands: Some(h), .. }) => {
                            h.bundle_id == bundle
                                && crate::hands::step::is_open(reg.home(), card_id)
                        }
                        Some(OwnerAsk::Handoff { hands: Some(h), .. }) => h.bundle_id == bundle,
                        _ => false,
                    }
            })
        })
    }

    fn card_is_open(&self, card_id: &str) -> bool {
        self.sessions.lock().is_ok_and(|reg| {
            reg.queue.owner_decision(card_id).is_some_and(|i| {
                i.session_id == self.caller_key
                    && i.owner
                        .as_ref()
                        .is_some_and(crate::hands::step::is_hands_card)
            })
        })
    }

    fn sign_in_card_is_open(&self, session_id: &str, bundle_id: &str) -> bool {
        self.sessions.lock().is_ok_and(|reg| {
            crate::sessions::hands::sign_in_card_is_open(&reg, session_id, bundle_id)
        })
    }

    fn unattended(&self) -> bool {
        self.sessions
            .lock()
            .ok()
            .and_then(|reg| reg.session_meta(&self.caller_key).ok())
            .is_some_and(|m| m.schedule.is_some())
    }

    fn own_bot(&self) -> Option<crate::hands::autonomy::OwnBot> {
        let reg = self.sessions.lock().ok()?;
        crate::sessions::hands::own_bot(&reg, &self.caller_key)
    }

    fn reads_clean(&self) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|reg| crate::sessions::hands::hands_may_read(&reg, &self.caller_key))
    }

    fn record_run(&self, _session_id: &str, log: crate::hands::lease::RunLog) {
        if let Ok(mut reg) = self.sessions.lock() {
            crate::sessions::hands::record_run(&mut reg, log);
        }
    }

    fn show_in_menu_bar(&self) {
        if let Ok(reg) = self.sessions.lock() {
            crate::sessions::hands_steer::show_in_menu_bar(&reg, crate::queue::now_ms());
        }
    }

    fn breaker_tripped(&self, session_id: &str, bundle_id: &str) {
        if let Ok(mut reg) = self.sessions.lock() {
            crate::sessions::hands::breaker_tripped(&mut reg, session_id, bundle_id);
        }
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

    fn owner_done_by_hand(&self, session_id: &str, bundle_id: &str, line: String) {
        if let Ok(mut reg) = self.sessions.lock() {
            crate::sessions::hands_steer::done_by_hand(
                &mut reg,
                session_id,
                bundle_id,
                crate::hands::wait::How::Yes,
                line,
            );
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
    let mut waited = None;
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
        if req.access().owner == nunchiro_vocab::OwnerAccess::WindowOnly {
            return Err(HandsRefusalCode::PermissionDenied.format(&format!(
                "{} is only allowed from the owner window",
                req.op_name()
            )));
        }
        let needs_sig = matches!(
            req,
            HandsReq::HelperNext { .. }
                | HandsReq::GuideHidden { .. }
                | HandsReq::HelperDone { .. }
                | HandsReq::LiveFramePush { .. }
                | HandsReq::OwnerStop { .. }
        ) || (is_hands_peer && matches!(req, HandsReq::KillSwitch { .. }));
        let caller = resolve_caller(stream, peer, token, sessions, home, &env.token, needs_sig)?;
        let outbox = RegistryOutbox {
            sessions,
            caller_key: caller.caller_key().to_string(),
        };
        if matches!(req, HandsReq::CardWait { .. }) {
            waited = caller.session_id.clone();
        }
        crate::hands::handle_request(home, &caller, req, &outbox)
    })();
    let mut bytes = serde_json::to_vec(&response).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    let sent = stream.write_all(&bytes).map_err(|e| e.to_string());
    if sent.is_err()
        && let Some((session_id, line)) = waited.and_then(|s| Some((s, outcome_line(&response)?)))
    {
        // The call that waited is gone, so its answer goes the other way.
        let caller_key = session_id.clone();
        RegistryOutbox {
            sessions,
            caller_key,
        }
        .tell_session(&session_id, line);
    }
    sent
}

/// The outcome of a card that a `hands_card_wait` reply carries.
fn outcome_line(response: &WireResponse<HandsReply>) -> Option<String> {
    let Ok(HandsReply::VerbResult { verb, data }) = response else {
        return None;
    };
    let line = data.get("line")?.as_str()?;
    (verb == "card_wait" && !line.is_empty()).then(|| line.to_string())
}

/// An owner answer from the owner socket or a verified relay.
pub(crate) fn answer_owner_off_lock(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    request: crate::api::Request,
) -> crate::api::Response {
    answer_with_origin(
        registry,
        stopping,
        AnswerOrigin::Other,
        Ticked::default(),
        request,
    )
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
    answer_with_origin(registry, stopping, origin, Ticked::default(), request)
}

/// What the owner ticked on a Hands card besides Yes.
#[derive(Debug, Clone, Copy, Default)]
struct Ticked {
    read_text: bool,
    remember: bool,
}

/// The owner's Yes on a Lease card in the window on this Mac, with the choice they made on it.
pub(crate) fn allow_lease(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    card_id: String,
    read_text: bool,
) -> WireResponse<HandsReply> {
    let ticked = Ticked {
        read_text,
        ..Ticked::default()
    };
    allow_ticked(registry, stopping, card_id, ticked, |ask| {
        let lease = matches!(ask, crate::queue::OwnerAsk::Lease { hands: Some(_), .. });
        lease
            .then_some(())
            .ok_or("this card is not a Mac app lease")
    })
}

/// The owner's Yes on a Step card in the window on this Mac. `remember`: this button asks no more.
pub(crate) fn allow_step(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    card_id: String,
    remember: bool,
) -> WireResponse<HandsReply> {
    let ticked = Ticked {
        remember,
        ..Ticked::default()
    };
    allow_ticked(registry, stopping, card_id, ticked, |ask| match ask {
        crate::queue::OwnerAsk::Step { hands: Some(w), .. } if w.can_remember || !remember => {
            Ok(())
        }
        crate::queue::OwnerAsk::Step { hands: Some(_), .. } => Err("this button always asks"),
        _ => Err("this card is not a Mac app step"),
    })
}

/// A card that is gone is no mismatch: the answer itself says so.
fn allow_ticked(
    registry: &Registry,
    stopping: &std::sync::atomic::AtomicBool,
    card_id: String,
    ticked: Ticked,
    fits: impl FnOnce(&crate::queue::OwnerAsk) -> Result<(), &'static str>,
) -> WireResponse<HandsReply> {
    let ask = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?
        .queue
        .owner_decision(&card_id)
        .and_then(|i| i.owner);
    if let Some(ask) = ask {
        fits(&ask).map_err(|why| HandsRefusalCode::UnsupportedOp.format(why))?;
    }
    let request = crate::sessions::hands::yes_request(card_id);
    let origin = AnswerOrigin::LocalWindow;
    answer_with_origin(registry, stopping, origin, ticked, request).map(|_| HandsReply::Ack)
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
    ticked: Ticked,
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
        if let Err(e) = crate::sessions::hands::arm_hands_approval_off_lock(&target) {
            if let Ok(mut reg) = registry.lock() {
                crate::sessions::hands::retire_refused_card(&mut reg, &target.item, &e);
            }
            return Err(e);
        }
        let done = claim_armed(registry, &target, ticked.remember, |reg, now_ms| {
            let read_text = ticked.read_text;
            crate::sessions::hands::claim_hands_yes(reg, &target.item, origin, read_text, now_ms)
        });
        crate::team::wake_goals(registry);
        if done.is_err() {
            // The hotkey was armed for a Yes that gave nothing.
            crate::hands::lease::disarm_if_idle(&target.home);
        }
        return done;
    }
    crate::templates::dispatch::answer_owner_off_lock(registry, stopping, request)
}

/// Claims the Yes the kill-switch was armed for, with everything checked again that can have changed meanwhile.
fn claim_armed(
    registry: &Registry,
    target: &crate::sessions::hands::PendingYes,
    mut remember: bool,
    claim: impl FnOnce(&mut Sessions, u64) -> Result<Claimed, String>,
) -> crate::api::Response {
    let claimed = {
        let mut reg = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        check_still_hands(&reg, target)?;
        // A waiting helper marker, an in-progress global stop, or an unsaved stop shuts every Yes.
        if let crate::hands::latch::Standing::Shut(why) =
            crate::hands::latch::standing(&target.home)
        {
            return Err(why);
        }
        // The chat read the web or mail since the card was drawn: the Yes still counts, for this one time.
        remember &= crate::sessions::hands::hands_may_read(&reg, &target.session_id);
        claim(&mut reg, crate::queue::now_ms())?
    };
    match claimed {
        Claimed::Done(reply) => Ok(*reply),
        Claimed::Run(mut run) => {
            run.open.remember = remember;
            start_approved(registry, *run)
        }
    }
}

/// A session whose Hands Reach the owner took away while its card waited runs nothing on a Yes.
fn check_still_hands(
    reg: &Sessions,
    target: &crate::sessions::hands::PendingYes,
) -> Result<(), String> {
    if reg.session_meta(&target.session_id).is_err() {
        return Ok(());
    }
    let door = resolve_door(reg, &target.home, &target.session_id);
    if door == HandsDoor::Closed {
        return Err(HandsRefusalCode::ReachDenied
            .format("this chat may not use Mac apps any more, so nothing ran"));
    }
    let browser = crate::hands::verbs::mint_target_permit(&target.home, &target.bundle_id)
        .is_ok_and(|(_, allow_browser)| allow_browser);
    door.check_app(&target.bundle_id, browser)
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
            let outcome = crate::hands::verbs::run_approved(
                &run.home,
                run.open,
                &run.summary,
                &run.app,
                &outbox,
            );
            crate::hands::broker::for_home(&run.home).unpin_snapshot(&run.card_id);
            let heard =
                crate::hands::wait::hand_over(&run.home, &session_id, &run.card_id, outcome);
            if let Err(o) = heard {
                outbox.tell_session(&session_id, o.line);
            }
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

pub(crate) fn not_for_the_window() -> String {
    HandsRefusalCode::PermissionDenied.format(
        "the window only sends hands pane, card, Mac app list, saved sign-in, stop, resume, takeover, witness and live stream requests",
    )
}

/// Handles an authorized owner-window WebSocket `HandsReq` using the shared `RegistryOutbox`.
/// Restricted to `hands::is_owner_window_op`.
pub(crate) fn handle_owner_window_hands(
    sessions: &Registry,
    home: &Path,
    req: HandsReq,
) -> WireResponse<HandsReply> {
    if !crate::hands::is_owner_window_op(&req) {
        return Err(not_for_the_window());
    }
    let under = crate::peer::self_under_holder().unwrap_or(true);
    let caller = HandsCaller {
        owner: true,
        owner_window: true,
        under_holder: under,
        core_under_holder: under,
        session_id: None,
        reach: None,
        door: HandsDoor::Closed,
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
#[path = "hands_door_tests.rs"]
mod door_tests;

#[cfg(test)]
#[path = "hands_spawn_tests.rs"]
mod spawn_tests;

#[cfg(test)]
#[path = "hands_autonomy_tests.rs"]
mod autonomy_tests;
