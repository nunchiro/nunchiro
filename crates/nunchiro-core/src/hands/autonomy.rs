//! What the owner's standing decisions (`authority`) mean for one session now: which acts run without a card, when a
//! bot starts in an app on its own, and how work that nobody watches ends.
use super::allowlist::{AllowedAppRecord, AllowlistStore};
use super::authority::{self, AppKey, ControlId, Decisions, SafeControlRule, Standing};
use super::lease::{self, Auto, Terms};
use super::step::{HandsLeaseTarget, LiveElementWitness};
use super::{HandsCaller, OutboxBridge, latch, steer, step};
use crate::queue::receipt::HandsEnd;
use nunchiro_safety::{AppIdentity, AutonomyFacts, HandsControlFacts, is_personal_browser};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::{HandVerb, HandsReply};
use serde_json::{Value, json};
use std::path::Path;

/// The bot whose own session asks. Never the bot of a session it comes from: a grant is for the bot, not for what it
/// starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnBot {
    pub id: String,
    pub name: String,
}

/// Who the Digest names for a schedule's run in a chat that is no bot's.
pub(crate) const SCHEDULED: &str = "A scheduled run";

/// A page can draw any button it likes in these.
pub(crate) fn web_app(app: &AllowedAppRecord) -> bool {
    app.electron
        || app.allow_browser
        || is_personal_browser(&AppIdentity {
            bundle_id: Some(&app.bundle_id),
            ..AppIdentity::default()
        })
}

/// The profile a lease in `app` starts with.
pub(crate) fn profile_of(decisions: &Decisions, app: &AllowedAppRecord) -> HandsProfile {
    AutonomyFacts {
        stored: decisions.profile(app),
        web_app: web_app(app),
        ..AutonomyFacts::default()
    }
    .effective()
}

fn record_of(home: &Path, bundle_id: &str) -> Option<AllowedAppRecord> {
    AllowlistStore::with_lock(home, |store| Ok(store.known(bundle_id)?.cloned()))
        .ok()
        .flatten()
}

/// The profile of an app as it stands now, `Careful` for one that is not on the list.
pub(crate) fn profile_now(home: &Path, bundle_id: &str) -> HandsProfile {
    record_of(home, bundle_id)
        .map(|app| profile_of(&authority::read(home).decisions, &app))
        .unwrap_or_default()
}

/// What the owner calls the app.
pub(crate) fn app_name(home: &Path, bundle_id: &str) -> String {
    let name = record_of(home, bundle_id).and_then(|app| app.app_name);
    name.unwrap_or_else(|| bundle_id.to_string())
}

/// Whether "Read window text" starts ticked on the app's card, as far as the owner's settings say. Off while the
/// settings wait to be confirmed: an "off" may be among them. Off too for an app on the list when no setting can be
/// kept, since an "off" chosen for it later could not be. Without a choice it is what the owner read when they allowed
/// the app.
pub(crate) fn offers_text(home: &Path, bundle_id: &str) -> bool {
    let now = authority::read(home);
    if matches!(now.standing, Standing::Confirm(_)) {
        return false;
    }
    record_of(home, bundle_id).is_none_or(|app| {
        if now.standing == Standing::Unavailable {
            return false;
        }
        let chosen = now.decisions.setting(&app).and_then(|s| s.read_text);
        chosen.unwrap_or(!app.text_off)
    })
}

/// What the owner's decisions say about one classified act that would otherwise ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Ruling {
    pub unasked: bool,
    pub revision: Option<u64>,
    pub can_remember: bool,
}

pub(super) fn rule(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    (verb, live, facts): (&HandVerb, &LiveElementWitness, &HandsControlFacts<'_>),
    outbox: &impl OutboxBridge,
) -> Ruling {
    // Capture before reading either file so a concurrent change can only cancel the action.
    let revision = authority::revision(home);
    let Some(app) = record_of(home, bundle_id) else {
        return Ruling::default();
    };
    let web_app = web_app(&app);
    let control =
        ControlId::of(verb, live).filter(|_| nunchiro_safety::may_remember(facts, web_app));
    let now = authority::read(home);
    let leases = lease::for_home(home);
    let held = leases
        .list(Some(session_id), crate::queue::now_ms())
        .into_iter()
        .find(|l| l.bundle_id.eq_ignore_ascii_case(&app.bundle_id));
    let Some(held) = held else {
        return Ruling::default();
    };
    let remembered = control
        .as_ref()
        .is_some_and(|c| now.decisions.remembers(&app, c));
    let ask = AutonomyFacts {
        // The stricter of what the lease was given with and what the owner set since.
        stored: held.profile.min(now.decisions.profile(&app)),
        web_app,
        web_target: live.in_web_content,
        auto_lease: held.auto,
        outside_web: !outbox.reads_clean(),
        tripped: leases.tripped(session_id),
    };
    Ruling {
        unasked: ask.runs_unasked(facts, remembered),
        revision: Some(revision),
        can_remember: control.is_some() && !ask.outside_web && now.standing == Standing::Sealed,
    }
}

/// Adds the rule the owner ticked on the card of an act that ran, for the control as it was when it ran. The chat can
/// have read the web since the owner saw the card, so that is asked again here.
pub(super) fn remember(
    home: &Path,
    bundle_id: &str,
    verb: &HandVerb,
    live: &LiveElementWitness,
    facts: &HandsControlFacts<'_>,
    outbox: &impl OutboxBridge,
) -> Result<(), String> {
    const ALWAYS_ASKS: &str = "this control always asks";
    let app = record_of(home, bundle_id).ok_or(ALWAYS_ASKS)?;
    let control = ControlId::of(verb, live)
        .filter(|_| nunchiro_safety::may_remember(facts, web_app(&app)))
        .ok_or(ALWAYS_ASKS)?;
    if !outbox.reads_clean() {
        return Err("the chat read the web or mail meanwhile".into());
    }
    authority::change(home, |decisions, _| {
        if !decisions.remembers(&app, &control) {
            decisions.rules.push(SafeControlRule {
                id: crate::store::new_id()?,
                app: AppKey::of(&app),
                control,
                added_at_ms: crate::queue::now_ms(),
            });
        }
        Ok(())
    })
}

/// Whether nobody waits for the session's answer: its run came from a schedule.
pub(super) fn unattended(home: &Path, session_id: &str, outbox: &impl OutboxBridge) -> bool {
    lease::for_home(home)
        .run_unattended(session_id)
        .unwrap_or_else(|| outbox.unattended())
}

/// Ends the Mac app work of a run that nobody watches: its leases go, its open cards close, and the owner reads about
/// it in the Digest. It never waits on a card.
pub(super) fn end_unattended(
    home: &Path,
    session_id: &str,
    end: HandsEnd,
    outbox: &impl OutboxBridge,
) -> Value {
    let leases = lease::for_home(home);
    for bundle in leases.end_run(session_id, end) {
        step::invalidate_for(home, session_id, &bundle);
        outbox.retire_hands_cards_for_session_bundle(session_id, &bundle);
        lease::end_if_unused(home, &bundle);
    }
    // Also when it held nothing: its own request armed the helper.
    lease::disarm_if_idle(home);
    if let Some(log) = leases.take_log(session_id) {
        outbox.record_run(session_id, log);
    }
    json!({ "handoff": true, "reason": "needs_owner", "detail": lease::run_over() })
}

/// Closes the run when its budget ended it (`LeaseState::note_spent`): every app goes back and the Digest says so, once.
pub(super) fn end_if_over(home: &Path, session_id: &str, outbox: &impl OutboxBridge) {
    if lease::for_home(home).check_run(session_id).is_err() {
        end_unattended(home, session_id, HandsEnd::LimitReached, outbox);
    }
}

/// A run nobody watches asked for an app that only a card opens. Nobody is there to answer one, so the run ends here and
/// the Digest says where. Returns what the bot hears.
pub(super) fn keep_out(
    home: &Path,
    session_id: &str,
    target: &HandsLeaseTarget,
    outbox: &impl OutboxBridge,
) -> String {
    let who = outbox.own_bot().map_or(SCHEDULED.into(), |bot| bot.name);
    let (app, end) = (target.display_name(), HandsEnd::NeedsYou);
    let now_ms = crate::queue::now_ms();
    lease::for_home(home).note_kept_out(session_id, Some(who), &app, end, now_ms);
    end_unattended(home, session_id, end, outbox);
    lease::run_over()
}

/// Counts an act that came back without running, and tells the owner when the session falls back to `Careful`.
pub(super) fn strike(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    reply: &Value,
    outbox: &impl OutboxBridge,
) {
    if reply.get("handoff").and_then(Value::as_bool) != Some(true) {
        return;
    }
    let reason = reply.get("reason").and_then(Value::as_str).unwrap_or("");
    if lease::for_home(home).strike(session_id, reason, crate::queue::now_ms()) {
        outbox.breaker_tripped(session_id, bundle_id);
    }
}

/// Any stop of the owner holds until they take it back themselves, and so does one that is not saved yet. `grant_auto`
/// asks this under the lease lock, so it reads the stops themselves and not the gate, which asks the leases.
fn stopped(home: &Path, session_id: &str, bundle_id: &str) -> bool {
    matches!(latch::standing(home), latch::Standing::Shut(_))
        || latch::covers(home, session_id, bundle_id)
        || steer::fenced(home, session_id, bundle_id)
}

/// The app as it is on the owner's list, and what the session's bot starts with there. `None`: it does not start there
/// on its own.
fn own_terms(
    home: &Path,
    bundle_id: &str,
    outbox: &impl OutboxBridge,
) -> Option<(AllowedAppRecord, Terms)> {
    let app = record_of(home, bundle_id)?;
    let bot = outbox.own_bot()?;
    let now = authority::read(home);
    now.decisions.grant(&bot.id, &app).filter(|g| g.auto)?;
    let wants_text = now.decisions.setting(&app).and_then(|s| s.read_text);
    let terms = Terms {
        profile: profile_of(&now.decisions, &app),
        read_text: wants_text.unwrap_or(false) && outbox.reads_clean(),
        auto: true,
        bot: Some(bot.id),
        who: Some(bot.name),
        app_name: app.app_name.clone().unwrap_or(app.bundle_id.clone()),
    };
    Some((app, terms))
}

/// A lease without a card, for a bot the owner lets start in this app on its own. `None`: the usual card decides.
/// `stamp`: the moment the bot asked; what the owner stopped or took back since then counts.
pub(super) fn start_unasked(
    home: &Path,
    caller: &HandsCaller,
    session_id: &str,
    target: &HandsLeaseTarget,
    stamp: &steer::Stamp,
    outbox: &impl OutboxBridge,
) -> Result<Option<HandsReply>, String> {
    if target.first_use || stopped(home, session_id, &target.bundle_id) {
        return Ok(None);
    }
    // Before the terms are read: a change that comes after it was counted finds the lease, or the lease is not given.
    let revision = authority::revision(home);
    let Some((app, terms)) = own_terms(home, &target.bundle_id, outbox) else {
        return Ok(None);
    };
    caller.door.check_app(&app.bundle_id, app.allow_browser)?;
    let (bundle, team) = (&app.bundle_id, &app.team_id);
    let now_ms = crate::queue::now_ms();
    // Under the lease lock, before the lease is there for anyone to use. Any change of the owner's apps or settings
    // since the terms were read refuses it, also one that took nothing back: the bot asks again.
    let holds = || {
        steer::current(home, session_id, stamp)
            && !stopped(home, session_id, &app.bundle_id)
            && authority::revision(home) == revision
    };
    match lease::for_home(home).grant_auto(session_id, bundle, team, &terms, now_ms, holds)? {
        Auto::Given(view) => {
            let reads = match view.read_text {
                true => "Snapshots show the text in its windows",
                false => "Snapshots show labels only, not the text in its windows",
            };
            let line = format!(
                "The owner lets you start in {} on your own: {}. {} of {} actions are left in this run. {reads}.",
                target.display_name(),
                lease::lease_sentence(target, view.profile),
                view.ops_left,
                view.ops_total,
            );
            Ok(Some(HandsReply::VerbResult {
                verb: "use".into(),
                data: json!({ "started": true, "bundle_id": view.bundle_id, "line": line }),
            }))
        }
        Auto::Spent if unattended(home, session_id, outbox) => {
            end_unattended(home, session_id, HandsEnd::LimitReached, outbox);
            Err(lease::run_over())
        }
        Auto::Spent | Auto::NoRun => Ok(None),
    }
}

/// What a lease the owner gives by card starts with: never more than the card showed.
pub(crate) fn card_terms(
    home: &Path,
    target: &HandsLeaseTarget,
    read_text: bool,
    bot: Option<OwnBot>,
    who: Option<String>,
) -> Terms {
    Terms {
        profile: target.profile.min(profile_now(home, &target.bundle_id)),
        read_text,
        auto: false,
        who: bot.as_ref().map(|b| b.name.clone()).or(who),
        bot: bot.map(|b| b.id),
        app_name: target.app_name.clone().unwrap_or(target.bundle_id.clone()),
    }
}
