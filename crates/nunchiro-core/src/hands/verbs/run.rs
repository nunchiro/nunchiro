//! Helper verb dispatch, precheck/classify/execute pipeline, screenshot handling, and lease cleanup.
use super::facts::{
    control_facts, ingest_witness_png, is_valid_witness_hash, parse_precheck_witness,
    redact_json_reply, redact_snapshot_reply, update_live_cursor,
};
use super::{mint_target_permit, permit_for, verb_act};
use crate::hands::autonomy::{self, Ruling};
use crate::hands::broker::AppTicket;
use crate::hands::lease::{OpEnd, OpHold};
use crate::hands::wait::{How, Outcome};
use crate::hands::{
    HandsCaller, OutboxBridge, broker, fill, latch, lease, signin, stage, steer, step, taint,
    witness,
};
use crate::queue::receipt::HandsEnd;
use nunchiro_safety::{
    HandsAppPermit, HandsVerbKind, StepDecision, classify_hands_action, decide_hands_step,
};
use nunchiro_wire::{HandVerb, HandsRefusalCode, HandsReply};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

/// Protocol version required unconditionally for arming the kill-switch, for all Layer 2 AX verbs (`Snapshot`,
/// `Windows`, `precheck`, `Press`, `SetValue`, `Select`, `Menu`, `Scroll`) and for Layer 1 writes. v7: Pause and Esc end
/// the helper at once, with the stop marker on disk first. An older helper keeps running and writing after them, so it
/// is not used, and `stage` ends one that is idle. Floor `HANDS_PROTOCOL_VERSION = 2` remains for pixel witnesses and
/// Layer 1 reads only.
pub const HANDS_ACT_PROTOCOL: u32 = 7;

/// The time one request has in the core, launches and checks included: the CLI gives up after 70 s, and an answer the
/// core still has must reach it first.
const CALL_BUDGET: Duration = Duration::from_secs(60);
/// An act that starts with less time than this could lose its answer, so it does not start.
const ACT_MIN: Duration = Duration::from_secs(5);

/// One deadline for every wait of a request.
#[derive(Debug, Clone, Copy)]
pub(super) struct Deadline(Instant);

impl Deadline {
    pub(super) fn start() -> Self {
        Self(Instant::now())
    }

    /// What is left for the next helper wait.
    pub(super) fn left(self) -> Duration {
        CALL_BUDGET
            .saturating_sub(self.0.elapsed())
            .min(broker::BRIDGE_WAIT)
    }
}

struct HelperVerbOpts<'a> {
    snapshot_id: Option<&'a str>,
    precheck: bool,
    /// Set on the one job that acts: it shows the badge, names its epoch and carries the hash of what was decided on.
    run: Option<RunOpts<'a>>,
    steering_epoch: u64,
    min_protocol: u32,
    allow_picker: Option<bool>,
    read_text: Option<bool>,
    deadline: Deadline,
}

struct RunOpts<'a> {
    expected_witness_hash: Option<&'a str>,
    /// The owner said Yes to exactly this: that they left the app for the card a moment ago is no reason to wait.
    approved: bool,
}

impl HelperVerbOpts<'_> {
    fn new(deadline: Deadline) -> Self {
        Self {
            snapshot_id: None,
            precheck: false,
            run: None,
            steering_epoch: 0,
            min_protocol: HANDS_ACT_PROTOCOL,
            allow_picker: None,
            read_text: None,
            deadline,
        }
    }
}

/// Runs one verb job. `false`: the helper never saw it, so nothing ran.
fn run_helper_verb(
    home: &Path,
    caller: &HandsCaller,
    (permit, allow_browser): (HandsAppPermit, bool),
    ticket: &AppTicket,
    verb: &HandVerb,
    opts: HelperVerbOpts<'_>,
) -> (bool, Result<Value, String>) {
    let verb_json = match serde_json::to_value(verb) {
        Ok(v) => v,
        Err(e) => return (false, Err(e.to_string())),
    };
    let mut payload = json!({
        "expected_bundle_id": permit.bundle_id(),
        "expected_team_id": permit.team_id(),
        "electron": permit.electron(),
        "allow_browser": allow_browser,
        "caller_key": caller.caller_key(),
        "snapshot_id": opts.snapshot_id,
        "steering_epoch": opts.steering_epoch,
        "verb": verb_json,
    });
    if opts.precheck {
        payload["precheck"] = json!(true);
    }
    if let Some(run) = &opts.run {
        payload["badge"] = json!("run");
        payload["approved"] = json!(run.approved);
        if let Some(wh) = run.expected_witness_hash {
            payload["expected_witness_hash"] = json!(wh);
        }
    }
    if let Some(ap) = opts.allow_picker {
        payload["allow_picker"] = json!(ap);
    }
    if let Some(rt) = opts.read_text {
        payload["read_text"] = json!(rt);
    }
    if let Err(e) = may_launch(home, caller, permit.bundle_id(), opts.steering_epoch) {
        return (false, Err(e));
    }
    drop(permit);
    stage::ensure_helper_running(home);
    broker::for_home(home).run_verb(ticket, payload, opts.min_protocol, opts.deadline.left())
}

/// Whether a verb may still start the helper: not after the session moved on from `epoch` (0: a read, which belongs to
/// none), and not after the owner stopped everything. Under such a stop only the app of a lease the owner gave since
/// then works.
fn may_launch(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    epoch: u64,
) -> Result<(), String> {
    let Some(sid) = caller.session_id.as_deref() else {
        return latch::refuse_all_stopped(home);
    };
    if epoch != 0 && epoch != steer::stamp(home, sid).epoch {
        return Err(step::superseded());
    }
    let has_app = || {
        lease::for_home(home)
            .holders(bundle_id, crate::queue::now_ms())
            .iter()
            .any(|holder| holder == sid)
    };
    if latch::marker_waits(home) || (latch::all_stopped(home) && !has_app()) {
        return Err(latch::stopped());
    }
    Ok(())
}

/// A verb that does not run now, in the shape of the helper's own hand-offs.
fn held_reply(verb: &HandVerb, held: steer::Held) -> HandsReply {
    HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data: held_data(held),
    }
}

fn held_data(held: steer::Held) -> Value {
    json!({ "handoff": true, "reason": held.reason, "detail": held.detail })
}

/// How an act ended: `started` is whether the helper ever took it.
fn op_end(started: bool, reply: &Result<Value, String>) -> OpEnd {
    if started {
        OpEnd::of_reply(reply)
    } else {
        OpEnd::NotStarted
    }
}

pub(super) fn dispatch_targeted_verb(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    deadline: Deadline,
) -> Result<HandsReply, String> {
    let (permit, allow_browser) = permit_for(home, caller, bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let broker = broker::for_home(home);
    let ticket = broker.app_ticket(&verified_bundle);
    // The epoch from before the helper looks: a message that arrives meanwhile makes this snapshot an old one.
    let stamp = caller
        .session_id
        .as_deref()
        .map(|sid| (sid, steer::stamp(home, sid)));
    if stamp.is_some()
        && let Err(held) = steer::check_read(home, &verified_bundle)
    {
        return Ok(held_reply(verb, held));
    }
    // The owner's own list names the windows; a session's list does so only with "Read window text".
    let mut read_text = matches!(verb, HandVerb::Windows { .. }).then_some(true);
    if matches!(verb, HandVerb::Snapshot { .. } | HandVerb::Windows { .. })
        && let Some(sid) = caller.session_id.as_deref()
    {
        lease::refresh_kill_switch_from_broker(home);
        let now_ms = crate::queue::now_ms();
        let leases = lease::for_home(home);
        if !leases.is_kill_switch_ready()
            && leases.has_live_lease(sid, &verified_bundle, &verified_team, now_ms)
        {
            stage::ensure_helper_running(home);
            lease::ensure_kill_switch_armed(home)?;
        }
        // Read lease gate: session Snapshot and Windows require a live lease (0 op cost).
        let lease = leases.check_active(
            sid,
            &verified_bundle,
            &verified_team,
            crate::queue::now_ms(),
        )?;
        // The owner's choice on this lease's own card: another chat's lease for the same app says nothing here.
        read_text = Some(lease.read_text);
    }
    let hidden = signin::hides(home, &verified_bundle, deadline.left());
    if hidden {
        read_text = Some(false);
    }
    let (_, data) = run_helper_verb(
        home,
        caller,
        (permit, allow_browser),
        &ticket,
        verb,
        HelperVerbOpts {
            snapshot_id: snapshot_id.as_deref(),
            read_text,
            ..HelperVerbOpts::new(deadline)
        },
    );
    if !broker.is_open(&ticket) {
        return Ok(held_reply(verb, steer::SIGNED_IN));
    }
    let mut data = data?;
    // Strip any raw `png_b64` unconditionally so pixel payloads never leak to agent/caller replies.
    let _ = ingest_witness_png(home, &ticket, &mut data, None, crate::queue::now_ms());
    if hidden {
        signin::hide(&mut data);
        data["read"] = json!("hidden_after_sign_in");
    } else if taint::locked(home, &verified_bundle) {
        // The owner began to sign in while the helper read.
        return Ok(held_reply(verb, steer::SIGNED_IN));
    }
    if let Some((sid, stamp)) = &stamp {
        // What the helper read while the owner took the app over is the owner's own work: it goes nowhere.
        if let Err(held) = steer::check_read(home, &verified_bundle) {
            return Ok(held_reply(verb, held));
        }
        if matches!(verb, HandVerb::Snapshot { .. })
            && let Some(id) = data.get("snapshot_id").and_then(Value::as_str)
        {
            steer::note_snapshot(home, sid, id, stamp);
            data["steering_epoch"] = json!(stamp.epoch);
        }
    }
    if matches!(verb, HandVerb::Snapshot { .. }) {
        redact_snapshot_reply(&mut data);
    } else {
        redact_json_reply(&mut data);
    }
    Ok(HandsReply::VerbResult {
        verb: verb.verb_name().to_string(),
        data,
    })
}

fn screenshot_handoff(window: &str, detail: &str) -> HandsReply {
    HandsReply::VerbResult {
        verb: "screenshot".to_string(),
        data: json!({
            "handoff": true,
            "reason": "pixel_witness_unavailable",
            "window": window,
            "detail": detail,
        }),
    }
}

/// A session takes a picture only under its own live lease that lets it read the window, with the kill-switch armed: a
/// picture shows all of the window's text.
fn picture_allowed(home: &Path, sid: &str, bundle: &str, team: &str) -> Result<(), String> {
    lease::refresh_kill_switch_from_broker(home);
    let leases = lease::for_home(home);
    if !leases.is_kill_switch_ready()
        && leases.has_live_lease(sid, bundle, team, crate::queue::now_ms())
    {
        stage::ensure_helper_running(home);
        lease::ensure_kill_switch_armed(home)?;
    }
    let lease = leases.check_active(sid, bundle, team, crate::queue::now_ms())?;
    if !lease.read_text {
        return Err(HandsRefusalCode::AppDenied.format(
            "this lease is labels only: the owner did not tick \"Read window text\", so it gives no picture of the window",
        ));
    }
    Ok(())
}

pub(super) fn handle_screenshot(
    home: &Path,
    caller: &HandsCaller,
    target: Option<&str>,
    window: &str,
    deadline: Deadline,
) -> Result<HandsReply, String> {
    let Some(t) = target.filter(|s| !s.trim().is_empty()) else {
        return Ok(screenshot_handoff(
            window,
            "target bundle_id required for pixel witness screenshot",
        ));
    };
    let (permit, allow_browser) = permit_for(home, caller, t)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let broker = broker::for_home(home);
    let ticket = broker.app_ticket(&verified_bundle);
    let verb = HandVerb::Screenshot {
        window: window.to_string(),
    };
    if let Some(sid) = caller.session_id.as_deref() {
        if let Err(held) = steer::check_read(home, &verified_bundle) {
            return Ok(held_reply(&verb, held));
        }
        picture_allowed(home, sid, &verified_bundle, &verified_team)?;
    }
    if signin::hides(home, &verified_bundle, deadline.left()) {
        return Ok(held_reply(&verb, steer::SIGNED_IN));
    }
    if !broker.status().available {
        drop(permit);
        witness::clear_latest(home);
        return Ok(screenshot_handoff(
            window,
            "Nunchiro Hands helper is offline; pixel witness unavailable",
        ));
    }
    let (_, shot) = run_helper_verb(
        home,
        caller,
        (permit, allow_browser),
        &ticket,
        &verb,
        HelperVerbOpts {
            min_protocol: signin::picture_protocol(home, nunchiro_wire::HANDS_PROTOCOL_VERSION),
            allow_picker: Some(false),
            ..HelperVerbOpts::new(deadline)
        },
    );
    // A picture of the app from a Takeover is dropped before it is stored or sent.
    if caller.session_id.is_some()
        && let Err(held) = steer::check_read(home, &verified_bundle)
    {
        return Ok(held_reply(&verb, held));
    }
    if !broker.is_open(&ticket) || taint::locked(home, &verified_bundle) {
        return Ok(held_reply(&verb, steer::SIGNED_IN));
    }
    let mut data = match shot {
        Ok(d) => d,
        Err(e)
            if nunchiro_wire::CoreRefusalCode::parse(&e)
                == Some(nunchiro_wire::CoreRefusalCode::MayHaveRun) =>
        {
            return Err(e);
        }
        Err(e) => {
            witness::clear_latest(home);
            return Ok(screenshot_handoff(window, &e));
        }
    };
    // Witness integrity rule: missing/cancelled/expired pixel witness MUST become Handoff,
    // never silently substituted with an AX outline.
    if data.get("handoff").and_then(Value::as_bool) == Some(true) {
        witness::clear_latest(home);
        if let Some(obj) = data.as_object_mut() {
            obj.remove("png_b64");
            obj.remove("png_sha256");
            obj.remove("elements");
            obj.remove("tree");
            obj.entry("reason".to_string())
                .or_insert_with(|| json!("pixel_witness_unavailable"));
        }
        redact_json_reply(&mut data);
        return Ok(HandsReply::VerbResult {
            verb: "screenshot".to_string(),
            data,
        });
    }
    let now_ms = crate::queue::now_ms();
    let Some((sha, _)) = ingest_witness_png(home, &ticket, &mut data, None, now_ms) else {
        witness::clear_latest(home);
        return Ok(screenshot_handoff(
            window,
            "required pixel witness PNG was missing or invalid; AX outline never substitutes for pixel witness",
        ));
    };
    if let Some(obj) = data.as_object_mut() {
        obj.insert("ok".into(), json!(true));
        obj.insert("png_sha256".into(), json!(sha));
    }
    redact_json_reply(&mut data);
    Ok(HandsReply::VerbResult {
        verb: "screenshot".to_string(),
        data,
    })
}

/// One acting verb on its way to the app: who asked, what, and the moment it was decided in.
struct Act<'a> {
    home: &'a Path,
    caller: &'a HandsCaller,
    session_id: &'a str,
    bundle: String,
    team: String,
    snapshot_id: &'a str,
    kind: HandsVerbKind,
    verb: &'a HandVerb,
    stamp: steer::Stamp,
    ticket: AppTicket,
    deadline: Deadline,
}

/// What the read-only check found.
enum Checked {
    /// The helper handed off, or the check failed: nothing ran.
    Off(Value),
    Decided(Box<Decided>),
}

struct Decided {
    witness: step::LiveElementWitness,
    decision: StepDecision,
    ruling: Ruling,
}

impl Act<'_> {
    fn reply(&self, data: Value) -> HandsReply {
        HandsReply::VerbResult {
            verb: self.verb.verb_name().to_string(),
            data,
        }
    }

    fn is_open(&self) -> bool {
        broker::for_home(self.home).is_open(&self.ticket)
    }

    fn opts(&self) -> HelperVerbOpts<'_> {
        HelperVerbOpts {
            snapshot_id: Some(self.snapshot_id),
            steering_epoch: self.stamp.epoch,
            ..HelperVerbOpts::new(self.deadline)
        }
    }

    fn permit(&self) -> Result<(HandsAppPermit, bool), String> {
        let (permit, allow_browser) = mint_target_permit(self.home, &self.bundle)?;
        if permit.team_id() != self.team {
            return Err(HandsRefusalCode::AppNotAllowed.format(
                "app team_id changed between precheck and execution; refused fail-closed",
            ));
        }
        Ok((permit, allow_browser))
    }

    /// Read-only helper check BEFORE a verb runs (never execute first), requiring `HANDS_ACT_PROTOCOL` so an older
    /// helper cannot bypass scoped facts or a stop. `approved`: the state the owner said Yes to.
    fn check(&self, approved: Option<&str>, outbox: &impl OutboxBridge) -> Result<Checked, String> {
        let permit = self.permit()?;
        let (_, inspect) = run_helper_verb(
            self.home,
            self.caller,
            permit,
            &self.ticket,
            self.verb,
            HelperVerbOpts {
                precheck: true,
                ..self.opts()
            },
        );
        // What the helper read while the owner began to sign in goes on no card.
        if !self.is_open() || taint::locked(self.home, &self.bundle) {
            return Ok(Checked::Off(held_data(steer::SIGNED_IN)));
        }
        let mut inspect = match inspect {
            // A check only reads, so its lost reply is no lost action.
            Err(e) if e == broker::MAY_HAVE_RUN => return Err(broker::NOT_STARTED.into()),
            other => other?,
        };
        if inspect.get("handoff").and_then(Value::as_bool) == Some(true) {
            let now_ms = crate::queue::now_ms();
            let _ = ingest_witness_png(self.home, &self.ticket, &mut inspect, None, now_ms);
            redact_json_reply(&mut inspect);
            return Ok(Checked::Off(inspect));
        }
        let witness = parse_precheck_witness(self.home, &self.ticket, inspect)?;
        let menu_refs: Vec<&str> = match self.verb {
            HandVerb::Menu { path } => path.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        };
        let facts = control_facts(self.kind, self.verb, &witness, &menu_refs);
        let state_hash = step::witness_state_hash_for_class(
            &self.bundle,
            &self.team,
            self.verb,
            &witness,
            Some(classify_hands_action(&facts)),
        );
        let decision = decide_hands_step(&facts, &state_hash, approved);
        let ruling = match decision {
            StepDecision::Step(_) => autonomy::rule(
                self.home,
                self.session_id,
                &self.bundle,
                (self.verb, &witness, &facts),
                outbox,
            ),
            _ => Ruling::default(),
        };
        Ok(Checked::Decided(Box::new(Decided {
            witness,
            decision,
            ruling,
        })))
    }

    /// Runs the verb under its held op, once, and settles the op. The steering epoch, the lease and the app lock are
    /// checked here for the last time in the core; the helper checks the epoch again right before its write.
    fn run(
        &self,
        hold: OpHold,
        witness: Option<&step::LiveElementWitness>,
        approved: bool,
    ) -> (OpEnd, Result<Value, String>) {
        let leases = lease::for_home(self.home);
        let (started, mut res) = match self.ready(&hold, witness) {
            Ok(permit) => {
                if let Some(w) = witness
                    && let Some(ring) = &w.element_ring
                {
                    update_live_cursor(
                        self.home,
                        self.caller,
                        &self.bundle,
                        ring,
                        Some(w.label.as_str()),
                        self.verb,
                        crate::queue::now_ms(),
                    );
                }
                run_helper_verb(
                    self.home,
                    self.caller,
                    permit,
                    &self.ticket,
                    self.verb,
                    HelperVerbOpts {
                        run: Some(RunOpts {
                            expected_witness_hash: witness
                                .and_then(|w| w.helper_witness_hash.as_deref()),
                            approved,
                        }),
                        ..self.opts()
                    },
                )
            }
            Err(e) => (false, Err(e)),
        };
        let end = op_end(started, &res);
        let ended = leases.settle_op(hold, end);
        if let Ok(data) = &mut res {
            // Do NOT attach the stale pre-action `witness.element_ring` onto a post-action PNG.
            let now_ms = crate::queue::now_ms();
            let _ = ingest_witness_png(self.home, &self.ticket, data, None, now_ms);
            if !self.is_open() || taint::locked(self.home, &self.bundle) {
                signin::hide(data);
            }
        }
        if ended
            && lease::end_if_unused(self.home, &self.bundle)
            && let Ok(Value::Object(obj)) = &mut res
        {
            obj.remove("png_sha256");
        }
        if let Ok(data) = &mut res {
            redact_json_reply(data);
        }
        (end, res)
    }

    /// Runs the verb without a card, on one op of the lease.
    fn run_unasked(
        &self,
        witness: Option<&step::LiveElementWitness>,
        outbox: &impl OutboxBridge,
    ) -> Result<HandsReply, String> {
        let (_, res) = self.run(self.reserve()?, witness, false);
        autonomy::end_if_over(self.home, self.session_id, outbox);
        Ok(self.reply(res?))
    }

    fn ready(
        &self,
        hold: &OpHold,
        witness: Option<&step::LiveElementWitness>,
    ) -> Result<(HandsAppPermit, bool), String> {
        if witness.is_some_and(|w| {
            !w.helper_witness_hash
                .as_deref()
                .is_some_and(is_valid_witness_hash)
        }) {
            return Err(HandsRefusalCode::EffectBlocked.format(
                "helper precheck witness_hash missing or invalid; mutating verb refused fail-closed",
            ));
        }
        lease::refresh_kill_switch_from_broker(self.home);
        let permit = self.permit()?;
        // The owner can have taken the app over from any session since the check.
        let locked =
            !matches!(self.kind, HandsVerbKind::Scroll) && taint::locked(self.home, &self.bundle);
        steer::check_read(self.home, &self.bundle)
            .and({
                if locked {
                    Err(steer::SIGNED_IN)
                } else {
                    Ok(())
                }
            })
            .map_err(|held| {
                HandsRefusalCode::Handoff.format(&format!("{}: {}", held.reason, held.detail))
            })?;
        if !steer::current(self.home, self.session_id, &self.stamp) {
            return Err(step::superseded());
        }
        if self.deadline.left() < ACT_MIN {
            return Err(broker::NOT_STARTED.into());
        }
        lease::for_home(self.home)
            .start_op(hold, crate::queue::now_ms())
            .map_err(|e| e.told())?;
        Ok(permit)
    }

    fn pay_handoff(
        &self,
        witness: &step::LiveElementWitness,
        outbox: &impl OutboxBridge,
    ) -> Result<(String, String), String> {
        let fallback = match self.verb {
            HandVerb::Menu { path } => path.join(" ▸ "),
            HandVerb::Select { option, .. } => option.clone(),
            _ => self.verb.verb_name().to_string(),
        };
        let card = step::build_pay_handoff_card(
            self.session_id,
            &self.bundle,
            &self.team,
            witness,
            &fallback,
        );
        let card_id = outbox.ask_hands_card(card)?;
        let app = witness.app_name.as_deref().unwrap_or(&self.bundle);
        Ok((card_id, step::told_pay(app)))
    }

    fn reserve(&self) -> Result<OpHold, String> {
        lease::for_home(self.home).reserve_op(
            self.session_id,
            &self.bundle,
            &self.team,
            crate::queue::now_ms(),
        )
    }

    fn ask_step(
        &self,
        witness: &step::LiveElementWitness,
        state: String,
        can_remember: bool,
        outbox: &impl OutboxBridge,
    ) -> Result<HandsReply, String> {
        let mut card = step::build_step_card(
            self.session_id,
            &self.bundle,
            &self.team,
            Some(self.snapshot_id.to_string()),
            self.verb,
            witness,
            state.clone(),
            None,
        );
        let summary = match &mut card {
            crate::queue::OwnerAsk::Step { hands: Some(h), .. } => {
                h.can_remember = can_remember;
                h.verb_summary.clone()
            }
            _ => self.verb.verb_name().to_string(),
        };
        let card_id = outbox.ask_hands_step(
            card,
            step::NewStep {
                session_id: self.session_id.to_string(),
                bundle_id: self.bundle.clone(),
                team_id: self.team.clone(),
                snapshot_id: self.snapshot_id.to_string(),
                act: step::StepAct::Verb(self.verb.clone()),
                state_hash: state.clone(),
                stamp: self.stamp.clone(),
            },
        )?;
        Ok(self.reply(json!({
            "waiting": step::told_step(&summary, &self.bundle, &card_id),
            "card": card_id,
            "step": true,
            "state": state,
        })))
    }
}

fn ref_stale(detail: &str) -> Value {
    json!({ "handoff": true, "reason": "ref_stale", "detail": detail })
}

pub(in crate::hands) fn ensure_kill_switch_for_session_action(
    home: &Path,
    session_id: &str,
    verified_bundle: &str,
    verified_team: &str,
) -> Result<(), String> {
    lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let leases = lease::for_home(home);
    if !leases.is_kill_switch_ready()
        && leases.has_live_lease(session_id, verified_bundle, verified_team, now_ms)
    {
        stage::ensure_helper_running(home);
        lease::ensure_kill_switch_armed(home)?;
    }
    leases.check_kill_switch_ready()
}

fn dispatch_agent_mutating_verb(
    act: Act<'_>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let held = steer::check_act(act.home, act.session_id, &act.bundle, act.snapshot_id).err();
    // The owner's stop comes before anything that could arm the helper; a missing lease is told before an old snapshot.
    if let Some(held) = held.filter(|h| *h != steer::STALE) {
        return Ok(held_reply(act.verb, held));
    }
    ensure_kill_switch_for_session_action(act.home, act.session_id, &act.bundle, &act.team)?;
    lease::for_home(act.home).check_active(
        act.session_id,
        &act.bundle,
        &act.team,
        crate::queue::now_ms(),
    )?;
    if let Some(held) = held {
        return Ok(held_reply(act.verb, held));
    }
    if matches!(act.kind, HandsVerbKind::Scroll) {
        return act.run_unasked(None, outbox);
    }
    if signin::hides(act.home, &act.bundle, act.deadline.left()) {
        return Ok(held_reply(act.verb, steer::SIGNED_IN));
    }
    let Decided {
        witness,
        decision,
        ruling,
    } = match act.check(None, outbox)? {
        Checked::Off(data) => return Ok(act.reply(data)),
        Checked::Decided(decided) => *decided,
    };
    let asks = match decision {
        StepDecision::Pay => true,
        StepDecision::Step(_) => !ruling.unasked,
        _ => false,
    };
    if asks && autonomy::unattended(act.home, act.session_id, outbox) {
        let end = HandsEnd::NeedsYou;
        let data = autonomy::end_unattended(act.home, act.session_id, end, outbox);
        return Ok(act.reply(data));
    }
    match decision {
        StepDecision::Pay => {
            let (card_id, told) = act.pay_handoff(&witness, outbox)?;
            Ok(act.reply(json!({
                "handoff": true,
                "reason": "pay",
                "card": card_id,
                "waiting": told,
            })))
        }
        StepDecision::Step(state) if !ruling.unasked => {
            act.ask_step(&witness, state, ruling.can_remember, outbox)
        }
        StepDecision::Refuse(detail) => Ok(act.reply(ref_stale(&detail))),
        StepDecision::Press(_) | StepDecision::Step(_) => act.run_unasked(Some(&witness), outbox),
    }
}

/// The owner said Yes: the core runs the stored verb itself, once, off the registry lock, with every check done again.
/// There is no second try. Returns how it went and the one line the session hears.
pub(crate) fn run_approved(
    home: &Path,
    open: step::OpenStep,
    summary: &str,
    app: &str,
    outbox: &impl OutboxBridge,
) -> Outcome {
    let step::OpenStep {
        step: s,
        hold,
        remember,
    } = open;
    let verb = match &s.act {
        step::StepAct::Verb(verb) => verb,
        step::StepAct::Fill(target) => return fill::run_approved(home, &s, target, hold),
    };
    let caller = HandsCaller::for_session(&s.session_id);
    let Some(kind) = verb_act(verb) else {
        lease::for_home(home).settle_op(hold, OpEnd::NotStarted);
        let line = format!("Your Hands Step ({summary}) in {app} is not an action. Nothing ran.");
        return Outcome { how: How::No, line };
    };
    let act = Act {
        home,
        caller: &caller,
        session_id: &s.session_id,
        bundle: s.bundle_id.clone(),
        team: s.team_id.clone(),
        snapshot_id: &s.snapshot_id,
        kind,
        verb,
        stamp: s.stamp.clone(),
        ticket: broker::for_home(home).app_ticket(&s.bundle_id),
        deadline: Deadline::start(),
    };
    let (end, res) = act.run_checked(hold, &s.state_hash, remember, outbox);
    let reply = res.map(|data| act.reply(data));
    super::record_verb_outcome(home, &caller, &s.bundle_id, verb, &reply, None);
    let yes = format!("The owner said yes to your Hands Step ({summary}) in {app}");
    let why = || match &reply {
        Ok(HandsReply::VerbResult { data, .. }) => ["waiting", "detail", "reason"]
            .iter()
            .find_map(|k| data.get(*k).and_then(Value::as_str))
            .unwrap_or("the app did not take it")
            .to_string(),
        Ok(_) => String::new(),
        Err(e) => e.clone(),
    };
    let (how, line) = match (end, reply.is_ok()) {
        (OpEnd::Ran, true) => (
            How::Yes,
            format!(
                "{yes}, and Nunchiro ran it once. Do not run it again. Take a fresh snapshot to see the result."
            ),
        ),
        (OpEnd::NotStarted, _) => (
            How::No,
            format!(
                "{yes}, but it did not run: {}. Nothing was done in the app. Take a fresh snapshot and ask again if it is still needed.",
                why()
            ),
        ),
        (OpEnd::Ran | OpEnd::MayHaveRun, _) => (
            How::Unsure,
            format!(
                "{yes}, and Nunchiro tried it once. It may have run: {}. Do not run it again. Take a fresh snapshot and look first.",
                why()
            ),
        ),
    };
    Outcome { how, line }
}

impl Act<'_> {
    fn run_checked(
        &self,
        hold: OpHold,
        approved_state: &str,
        remember: bool,
        outbox: &impl OutboxBridge,
    ) -> (OpEnd, Result<Value, String>) {
        let nothing = |hold: OpHold, res: Result<Value, String>| {
            if lease::for_home(self.home).settle_op(hold, OpEnd::NotStarted) {
                lease::end_if_unused(self.home, &self.bundle);
            }
            (OpEnd::NotStarted, res)
        };
        if let Err(held) = steer::check_read(self.home, &self.bundle) {
            return nothing(hold, Ok(held_data(held)));
        }
        if signin::hides(self.home, &self.bundle, self.deadline.left()) {
            return nothing(hold, Ok(held_data(steer::SIGNED_IN)));
        }
        let Decided {
            witness, decision, ..
        } = match self.check(Some(approved_state), outbox) {
            Ok(Checked::Decided(decided)) => *decided,
            Ok(Checked::Off(data)) => return nothing(hold, Ok(data)),
            Err(e) => return nothing(hold, Err(e)),
        };
        match decision {
            StepDecision::Press(_) => {
                let (end, res) = self.run(hold, Some(&witness), true);
                if remember && end == OpEnd::Ran {
                    self.remember(&witness, outbox);
                }
                (end, res)
            }
            // The control can move money now: a Yes given before that is worth nothing.
            StepDecision::Pay => {
                let told = self.pay_handoff(&witness, outbox).map(|(card_id, told)| {
                    json!({ "handoff": true, "reason": "pay", "card": card_id, "waiting": told })
                });
                nothing(hold, told)
            }
            StepDecision::Refuse(detail) => nothing(hold, Ok(ref_stale(&detail))),
            StepDecision::Step(_) => {
                nothing(hold, Ok(ref_stale("the window changed since the card")))
            }
        }
    }
}

impl Act<'_> {
    /// The act ran already, so a rule that cannot be kept only means that the next one asks again.
    fn remember(&self, witness: &step::LiveElementWitness, outbox: &impl OutboxBridge) {
        let menu_refs: Vec<&str> = match self.verb {
            HandVerb::Menu { path } => path.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        };
        let facts = control_facts(self.kind, self.verb, witness, &menu_refs);
        let kept = autonomy::remember(self.home, &self.bundle, self.verb, witness, &facts, outbox);
        if let Err(e) = kept {
            eprintln!("hands: the button is not remembered: {e}");
        }
    }
}

pub(super) fn dispatch_for_caller(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    snapshot_id: Option<String>,
    verb: &HandVerb,
    deadline: Deadline,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let Some(kind) = verb_act(verb) else {
        return dispatch_targeted_verb(home, caller, bundle_id, snapshot_id, verb, deadline);
    };
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::PermissionDenied.format(
            "mutating Hands verbs require a session caller so precheck and safety classification always run",
        ));
    };
    let stamp = steer::stamp(home, session_id);
    let (permit, _) = permit_for(home, caller, bundle_id)?;
    let bundle = permit.bundle_id().to_string();
    let reply = dispatch_agent_mutating_verb(
        Act {
            home,
            caller,
            session_id,
            bundle: bundle.clone(),
            team: permit.team_id().to_string(),
            snapshot_id: snapshot_id.as_deref().unwrap_or_default(),
            kind,
            verb,
            stamp,
            ticket: broker::for_home(home).app_ticket(permit.bundle_id()),
            deadline,
        },
        outbox,
    )?;
    if let HandsReply::VerbResult { data, .. } = &reply {
        autonomy::strike(home, session_id, &bundle, data, outbox);
    }
    Ok(reply)
}
