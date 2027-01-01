//! Owner card answers and 30-minute fail-closed expiry for Mac-app Hands `Lease`, `Step`, `Pay` `Handoff` and
//! sign-in cards.
use super::Sessions;
pub(crate) use super::memory::hands_may_read;
use crate::api::Reply;
use crate::browser::step::{PAY_NO_YES, STEP_EXPIRE_MS, STEP_NO_TEXT};
use crate::queue::{Answer, OwnerAsk};
use std::path::PathBuf;

/// Refusal for a Hands Yes that did not come from the window on this Mac.
pub(crate) const WINDOW_ONLY: &str =
    "hands_permission_denied: a Hands card is approved in the Nunchiro window on this Mac only";

const BY_HAND_NO_YES: &str = "hands_permission_denied: this card has no yes; press \"I'll do it\" in the Nunchiro window on this Mac";
const FILL_NO_YES: &str =
    "hands_permission_denied: pick the sign-in on this card in the Nunchiro window on this Mac";
const BY_HAND_NOW: &str =
    "hands_effect_blocked: you work in this app now; press \"Done, go on\" on its card first";

/// Which door an owner answer came through. Only a transport names it, from its own connection, never from a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerOrigin {
    /// The Nunchiro window on this Mac.
    LocalWindow,
    /// The owner socket, an SSH relay or a paired browser.
    Other,
}

/// Raises a Hands card for a session. A Lease card gets its "Read window text" box here, where the chat's outside
/// sources are known: a chat that read the web or mail, or whose reads the core cannot see, starts without it. One card for a new app at a time.
pub(crate) fn ask_card(
    sessions: &mut Sessions,
    session_id: &str,
    mut ask: OwnerAsk,
) -> Result<String, String> {
    if let OwnerAsk::Lease {
        hands: Some(target),
        ..
    } = &mut ask
    {
        target.wants_read = hands_may_read(sessions, session_id)
            && crate::hands::autonomy::offers_text(sessions.home(), &target.bundle_id);
        let other_new_app = |i: &crate::queue::Decision| {
            i.session_id == session_id
                && matches!(&i.owner, Some(OwnerAsk::Lease { hands: Some(t), .. })
                    if t.first_use && !t.bundle_id.eq_ignore_ascii_case(&target.bundle_id))
        };
        if target.first_use && sessions.queue.owner_items().iter().any(other_new_app) {
            return Err(nunchiro_wire::HandsRefusalCode::AppDenied.format(
                "this chat already asks the owner for another new app; wait for that answer first",
            ));
        }
    }
    sessions.queue.ask_owner(session_id, ask)
}

/// The card and the app a Hands Yes is for, read before the helper is armed off the registry lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingYes {
    pub(crate) item: String,
    pub(crate) home: PathBuf,
    pub(crate) session_id: String,
    pub(crate) bundle_id: String,
    pub(crate) team_id: String,
    pub(crate) is_step: bool,
    /// The card is for an app that is not on the owner's list yet.
    pub(crate) first_use: bool,
}

/// The owner's Yes on card `item`, as the request every other Hands answer is.
pub(crate) fn yes_request(item: String) -> crate::api::Request {
    crate::api::Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer: Answer::AllowOnce,
        confirmed: true,
    })
}

/// The `PendingYes` when `request` is an `AllowOnce` answer targeting a
/// waiting Hands `Lease` or `Step` card so transports can launch and arm the helper kill-switch
/// strictly OFF `Mutex<Sessions>`.
pub(crate) fn pending_hands_approval_for_request(
    sessions: &Sessions,
    request: &crate::api::Request,
) -> Option<PendingYes> {
    let crate::api::Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer: Answer::AllowOnce,
        confirmed: true,
    }) = request
    else {
        return None;
    };
    let decision = sessions.queue.owner_decision(item)?;
    let yes = |bundle_id: &str, team_id: &str, is_step: bool, first_use: bool| PendingYes {
        item: item.clone(),
        home: sessions.home().to_path_buf(),
        session_id: decision.session_id.clone(),
        bundle_id: bundle_id.into(),
        team_id: team_id.into(),
        is_step,
        first_use,
    };
    match decision.owner.as_ref() {
        Some(OwnerAsk::Lease {
            hands: Some(target),
            ..
        }) => Some(yes(
            &target.bundle_id,
            &target.team_id,
            false,
            target.first_use,
        )),
        Some(OwnerAsk::Step {
            hands: Some(witness),
            ..
        }) => Some(yes(&witness.bundle_id, &witness.team_id, true, false)),
        _ => None,
    }
}

/// The fill card `item`: what its Yes needs, the place it is for and whether it still has a field to fill.
pub(crate) fn pending_fill(
    sessions: &Sessions,
    item: &str,
) -> Result<(PendingYes, nunchiro_vocab::VerifiedPlace), String> {
    let decision = sessions.queue.owner_decision(item);
    // Closed or answered since: the queue says so in its own words.
    let decision = match decision {
        Some(d) => d,
        None => sessions.queue.decision(item)?,
    };
    let Some(OwnerAsk::HandsFill { place, .. }) = decision.owner else {
        return Err(nunchiro_wire::HandsRefusalCode::UnsupportedOp
            .format("this card does not ask for a saved sign-in"));
    };
    let yes = PendingYes {
        item: item.to_string(),
        home: sessions.home().to_path_buf(),
        session_id: decision.session_id,
        bundle_id: place.bundle_id.clone(),
        team_id: place.team_id.clone(),
        is_step: true,
        first_use: false,
    };
    Ok((yes, place))
}

/// Launches the helper if needed and arms the global kill-switch strictly OFF `Mutex<Sessions>`
/// for a pending Hands `Lease` or `Step` approval. A card that a stop ended meanwhile starts nothing: the claim refuses
/// its Yes. The app check can take seconds, so the card and the helper's own stop are read again right before the arm.
pub(crate) fn arm_hands_approval_off_lock(yes: &PendingYes) -> Result<(), String> {
    let (home, bundle_id) = (yes.home.as_path(), yes.bundle_id.as_str());
    let holds = || match yes.is_step {
        true => crate::hands::step::is_open(home, &yes.item),
        false => crate::hands::steer::lease_card_holds(home, &yes.session_id, &yes.item),
    };
    // The owner's Yes: it arms also after a stop of everything, and never while a stop is not saved or the helper's
    // own stop waits to be taken in (`gate::refusal`).
    let yes_for = crate::hands::gate::Authority::Yes {
        session_id: yes.session_id.clone(),
        bundle_id: yes.bundle_id.clone(),
    };
    let arm = || match holds() {
        true => crate::hands::lease::ensure_kill_switch_armed(home, &yes_for),
        false => Ok(()),
    };
    if !holds() {
        return Ok(());
    }
    if yes.first_use && !crate::hands::first_use::listed(home, bundle_id) {
        crate::hands::first_use::same_app(home, bundle_id, &yes.team_id, &yes_for)?;
        return arm();
    }
    // If the app was revoked or team_id changed while the card was open, let locked
    // `answer_hands_card` observe `AppNotAllowed` and retire the card cleanly.
    let Ok((permit, _)) = crate::hands::verbs::mint_target_permit(home, bundle_id) else {
        return Ok(());
    };
    let team_matches = permit.team_id() == yes.team_id;
    drop(permit);
    if !team_matches {
        return Ok(());
    }
    arm()
}

/// The refusal the owner reads when another chat has the app. The card stays, so the owner can answer it again.
fn busy_for_owner(sessions: &Sessions, app: &str, other: &str) -> String {
    let chat = sessions
        .session_meta(other)
        .ok()
        .map(|m| m.label)
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| "another chat".into());
    format!(
        "app_busy_by_other_chat: {chat} uses {app} now. This card stays: end that chat's lease or wait for it, then answer again."
    )
}

fn approve_hands_lease(
    sessions: &mut Sessions,
    space: &str,
    target: &crate::hands::step::HandsLeaseTarget,
    read_text: bool,
    now: u64,
) -> Result<(String, String), String> {
    let home = sessions.home().to_path_buf();
    let home = home.as_path();
    // Instant in-memory check only under `Mutex<Sessions>` (off-lock arming runs before lock).
    crate::hands::lease::refresh_kill_switch_from_broker_at(home, now);
    let leases = crate::hands::lease::for_home(home);
    let added = target.first_use && {
        leases.check_kill_switch_ready()?;
        if let Some(other) = leases.held_by_other(space, &target.bundle_id, now) {
            return Err(busy_for_owner(sessions, &target.display_name(), &other));
        }
        crate::hands::first_use::allow(home, target, false, now)?
    };
    let given = give_lease(sessions, space, target, read_text, now);
    if added && given.is_err() {
        crate::hands::first_use::undo(home, &target.bundle_id, now);
    }
    given
}

/// The bot whose own seat the session is, when its Reach file lets it use Mac apps. The session's own record only: the
/// bot of a session it came from gave it nothing.
pub(crate) fn own_bot(
    sessions: &Sessions,
    session_id: &str,
) -> Option<crate::hands::autonomy::OwnBot> {
    let id = sessions.session_meta(session_id).ok()?.teammate?;
    let home = sessions.home();
    crate::team::reach::load(home, &id)
        .ok()
        .flatten()
        .filter(|reach| reach.hands)?;
    let all = crate::team::Team::open(home).list().ok()?;
    let name = all.into_iter().find(|mate| mate.id == id)?.name;
    Some(crate::hands::autonomy::OwnBot { id, name })
}

/// How the Digest names a schedule's session that is no bot's.
fn scheduled(sessions: &Sessions, session_id: &str) -> Option<String> {
    let meta = sessions.session_meta(session_id).ok()?;
    meta.schedule
        .map(|_| crate::hands::autonomy::SCHEDULED.into())
}

/// Whose work the Digest tells of: a bot's or a schedule's. `None`: the owner's own chat, whose work they saw.
fn runner(sessions: &Sessions, session_id: &str) -> Option<String> {
    let bot = own_bot(sessions, session_id).map(|bot| bot.name);
    bot.or_else(|| scheduled(sessions, session_id))
}

/// What the owner calls a session: its bot, its schedule, or its title.
pub(super) fn named(sessions: &Sessions, session_id: &str) -> String {
    let label = || Some(sessions.session_meta(session_id).ok()?.label);
    runner(sessions, session_id)
        .or_else(label)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "A chat".into())
}

/// Puts a run's Mac app work into the owner's Digest.
pub(crate) fn record_run(sessions: &mut Sessions, log: crate::hands::lease::RunLog) {
    let now = crate::queue::now_ms();
    let kept = crate::store::new_id().and_then(|id| {
        let row = crate::queue::receipt::Receipt::hands_run(id, now, log);
        sessions.queue.record_receipt(row)
    });
    match kept {
        Ok(_) => sessions.changed(),
        Err(e) => crate::digest::faults::record(
            sessions.home(),
            crate::digest::faults::Place::Receipts,
            format_args!("hands: a run is not in the Digest: {e}"),
        ),
    }
}

/// Too many misses set the session's Mac app work back to `Careful`: a Digest row says so.
pub(crate) fn breaker_tripped(sessions: &mut Sessions, session_id: &str, bundle_id: &str) {
    let home = sessions.home().to_path_buf();
    let who = named(sessions, session_id);
    let now = crate::queue::now_ms();
    let log = crate::hands::lease::RunLog {
        who,
        apps: vec![crate::hands::autonomy::app_name(&home, bundle_id)],
        started_ms: now,
        ended_ms: now,
        ops: 0,
        end: crate::queue::receipt::HandsEnd::SetBack,
    };
    record_run(sessions, log);
}

/// Gives the lease for an app that is on the owner's list.
fn give_lease(
    sessions: &mut Sessions,
    space: &str,
    target: &crate::hands::step::HandsLeaseTarget,
    read_text: bool,
    now: u64,
) -> Result<(String, String), String> {
    let home = sessions.home().to_path_buf();
    let home = home.as_path();
    let (permit, _) = crate::hands::verbs::mint_target_permit(home, &target.bundle_id)?;
    if permit.team_id() != target.team_id {
        return Err(nunchiro_wire::HandsRefusalCode::AppNotAllowed
            .format("app team_id changed while Lease card was open; lease refused fail-closed"));
    }
    drop(permit);
    let leases = crate::hands::lease::for_home(home);
    leases.check_kill_switch_ready()?;
    if let Some(other) = leases.held_by_other(space, &target.bundle_id, now) {
        return Err(busy_for_owner(sessions, &target.display_name(), &other));
    }
    let (bot, who) = (own_bot(sessions, space), scheduled(sessions, space));
    let terms = crate::hands::autonomy::card_terms(home, target, read_text, bot, who);
    let (lease, replaced) =
        leases.replace(space, &target.bundle_id, &target.team_id, &terms, now)?;
    leases.owner_yes(space);
    if replaced {
        // What was decided under the old lease ends with it: its open Steps, and an act already on its way.
        super::hands_steer::steered(sessions, space, crate::hands::steer::Steer::Moved);
    }
    crate::hands::steer::free_app(home, space, &target.bundle_id);
    crate::hands::latch::allow_again(home, space, &target.bundle_id);
    let sentence = crate::hands::lease::lease_sentence(target, lease.profile);
    let reads = if read_text {
        "Snapshots show the text in its windows"
    } else {
        "Snapshots show labels only, not the text in its windows"
    };
    Ok((
        space.to_string(),
        format!(
            "The owner gave you a Hands lease ({}) for {}: {sentence}. {reads}.",
            lease.lease_id,
            target.display_name()
        ),
    ))
}

fn apply_hands_answer(
    sessions: &mut Sessions,
    ask: &OwnerAsk,
    yes: bool,
    read_text: bool,
    now: u64,
) -> Result<Option<(String, String)>, String> {
    match (ask, yes) {
        (
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            },
            true,
        ) => approve_hands_lease(sessions, space, target, read_text, now).map(Some),
        (
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            },
            false,
        ) => {
            crate::hands::lease::disarm_if_idle(sessions.home());
            Ok(Some((
                space.clone(),
                format!(
                    "The owner said no to your Hands lease for {}. Do not act in that app.",
                    target.display_name()
                ),
            )))
        }
        (
            OwnerAsk::Step {
                space,
                hands: Some(witness),
                ..
            },
            false,
        ) => Ok(Some((
            space.clone(),
            format!(
                "The owner said no to your Hands Step ({}) in {}. Do not trigger it another way.",
                witness.verb_summary,
                witness.display_app()
            ),
        ))),
        (
            OwnerAsk::Handoff {
                space,
                hands: Some(target),
                ..
            },
            false,
        ) => Ok(Some((
            space.clone(),
            format!(
                "The owner closed the payment hand-off for {}. Take a fresh snapshot before continuing; do not pay another way.",
                target.display_name()
            ),
        ))),
        (OwnerAsk::HandsHandoff { space, place, .. }, false) => Ok(Some((
            space.clone(),
            format!(
                "The owner does not do this in {} by hand now. Do not try it another way; ask them how to go on.",
                place.app_name
            ),
        ))),
        (OwnerAsk::HandsFill { space, place, .. }, false) => Ok(Some((
            space.clone(),
            format!(
                "The owner said no to a saved sign-in for {}. Do not ask for it again and do not type one; ask them how to go on.",
                place.app_name
            ),
        ))),
        _ => Ok(None),
    }
}

fn hands_card_target(ask: &OwnerAsk) -> Option<(&str, &str, String)> {
    match ask {
        OwnerAsk::Lease {
            space,
            hands: Some(t),
            ..
        }
        | OwnerAsk::Handoff {
            space,
            hands: Some(t),
            ..
        } => Some((space.as_str(), t.bundle_id.as_str(), t.display_name())),
        OwnerAsk::Step {
            space,
            hands: Some(w),
            ..
        } => Some((space.as_str(), w.bundle_id.as_str(), w.display_app())),
        OwnerAsk::HandsHandoff { space, place, .. } | OwnerAsk::HandsFill { space, place, .. } => {
            Some((
                space.as_str(),
                place.bundle_id.as_str(),
                place.app_name.clone(),
            ))
        }
        _ => None,
    }
}

/// Takes a Hands card away without a run: the op its Step holds goes back.
fn close_card(sessions: &mut Sessions, card_id: &str) -> bool {
    let closed = sessions.queue.answer_owner(|i| i.id == card_id).is_ok();
    if closed {
        crate::hands::step::close(sessions.home(), card_id);
    }
    closed
}

/// Immediately retires all pending Hands cards targeting `bundle_id` (e.g., on `AppRevoke`)
/// and wakes each waiting seat so revoked cards never stay stuck in `Needs you`.
pub(crate) fn retire_bundle_cards(sessions: &mut Sessions, bundle_id: &str) {
    let needle = bundle_id.trim();
    if needle.is_empty() {
        return;
    }
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, bid, app) = hands_card_target(ask)?;
            bid.eq_ignore_ascii_case(needle)
                .then(|| (item.id, space.to_string(), app))
        })
        .collect();
    for (card_id, space, app) in matching {
        if close_card(sessions, &card_id) {
            let _ = sessions.memory_line(
                &space,
                format!("Access to {app} was revoked, so your pending Hands request was closed."),
            );
        }
    }
}

/// Immediately retires pending Hands Lease/Step/Handoff cards for `(session_id, bundle_id)`
/// (called on targeted `LeaseRevoke`) and wakes the waiting seat.
pub(crate) fn retire_session_bundle_cards(
    sessions: &mut Sessions,
    session_id: &str,
    bundle_id: &str,
) -> u32 {
    let needle = bundle_id.trim();
    if session_id.is_empty() || needle.is_empty() {
        return 0;
    }
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, bid, app) = hands_card_target(ask)?;
            (space == session_id && bid.eq_ignore_ascii_case(needle))
                .then(|| (item.id, space.to_string(), app))
        })
        .collect();
    let mut retired = 0u32;
    for (card_id, space, app) in matching {
        if close_card(sessions, &card_id) {
            retired = retired.saturating_add(1);
            let _ = sessions.memory_line(
                &space,
                format!("Your Hands lease for {app} was revoked, so your pending Hands request was closed."),
            );
        }
    }
    retired
}

/// Immediately retires all pending Hands cards across every session (called on global
/// `LeaseRevoke` or Kill-Switch) and wakes each waiting seat.
pub(crate) fn retire_all_hands_cards(sessions: &mut Sessions, reason: &str) -> u32 {
    let matching: Vec<(String, String, String)> = sessions
        .queue
        .owner_items()
        .into_iter()
        .filter_map(|item| {
            let ask = item.owner.as_ref()?;
            let (space, _, app) = hands_card_target(ask)?;
            Some((item.id, space.to_string(), app))
        })
        .collect();
    let mut retired = 0u32;
    let msg = if reason == "kill_switch" {
        "Nunchiro Hands was stopped by the kill-switch, so your pending Hands request was closed."
    } else {
        "All Hands leases were revoked, so your pending Hands request was closed."
    };
    for (card_id, space, app) in matching {
        if close_card(sessions, &card_id) {
            retired = retired.saturating_add(1);
            let _ = sessions.memory_line(&space, format!("{msg} ({app})"));
        }
    }
    retired
}

/// `core.sock` and a verified relay give a Hands card a No only: its Yes lets an agent act in a Mac app, so it is the
/// click in the window on this Mac.
pub(crate) fn refuse_yes_off_window(
    sessions: &Sessions,
    request: &crate::api::Request,
) -> Result<(), String> {
    let crate::api::Request::Approval(
        crate::api::ApprovalReq::Answer { item, answer, .. }
        | crate::api::ApprovalReq::WindowAnswer { item, answer, .. },
    ) = request
    else {
        return Ok(());
    };
    let no = matches!(answer, Answer::Deny | Answer::DenyWith { .. });
    let hands = || {
        sessions
            .queue
            .owner_decision(item)
            .and_then(|d| d.owner)
            .is_some_and(|ask| crate::hands::step::is_hands_card(&ask))
    };
    if !no && hands() {
        return Err(WINDOW_ONLY.into());
    }
    Ok(())
}

/// A Step the owner said Yes to, taken from its card: it runs once, off the registry lock (`hands::verbs::run_approved`).
#[derive(Debug)]
pub(crate) struct ApprovedRun {
    pub(crate) home: PathBuf,
    pub(crate) card_id: String,
    pub(crate) open: crate::hands::step::OpenStep,
    pub(crate) summary: String,
    pub(crate) app: String,
}

/// What a Yes did: a lease is granted at once, a Step is handed over to run.
#[derive(Debug)]
pub(crate) enum Claimed {
    Done(Box<Reply>),
    Run(Box<ApprovedRun>),
}

/// The owner's Yes on a Hands card. The origin is checked again here, under the lock that spends the card. `read_text` is
/// the owner's choice on a Lease card: may the chat read the text in the app's windows.
pub(crate) fn claim_hands_yes(
    sessions: &mut Sessions,
    id: &str,
    origin: AnswerOrigin,
    read_text: bool,
    now: u64,
) -> Result<Claimed, String> {
    if origin != AnswerOrigin::LocalWindow {
        return Err(WINDOW_ONLY.into());
    }
    sessions.changed();
    let step = sessions
        .queue
        .owner_decision(id)
        .and_then(|i| i.owner)
        .filter(|ask| matches!(ask, OwnerAsk::Step { hands: Some(_), .. }));
    if let Some(ask) = step {
        return claim_step(sessions, id, &ask, now).map(|run| Claimed::Run(Box::new(run)));
    }
    match settle_hands_card(sessions, id, &Answer::AllowOnce, read_text, now)? {
        Some(reply) => Ok(Claimed::Done(Box::new(reply))),
        // Closed or answered since the request was read: the queue says so in its own words.
        None => Err(sessions
            .queue
            .decision(id)
            .err()
            .unwrap_or_else(|| WINDOW_ONLY.into())),
    }
}

/// Whether an open fill or sign-in card of this session is for this app.
pub(crate) fn sign_in_card_is_open(sessions: &Sessions, session_id: &str, bundle: &str) -> bool {
    let cards = sessions.queue.owner_items();
    cards.iter().any(|c| match &c.owner {
        Some(
            OwnerAsk::HandsFill { space, place, .. } | OwnerAsk::HandsHandoff { space, place, .. },
        ) => space == session_id && place.bundle_id.eq_ignore_ascii_case(bundle.trim()),
        _ => false,
    })
}

/// The owner's pick on a fill card: the fill is taken from its card for its one run, with that sign-in.
pub(crate) fn claim_fill(
    sessions: &mut Sessions,
    id: &str,
    click: crate::hands::fill::Click,
    now: u64,
) -> Result<Claimed, String> {
    use crate::hands::step::{StepAct, superseded};
    sessions.changed();
    let ask = sessions.queue.owner_decision(id).and_then(|i| i.owner);
    let ask = ask.ok_or_else(superseded)?;
    let mut run = claim_step(sessions, id, &ask, now)?;
    if let StepAct::Fill(target) = &mut run.open.step.act {
        target.click = Some(click);
    }
    Ok(Claimed::Run(Box::new(run)))
}

/// The session, the app and its maker of a card that a Yes runs, with the words for what it does and for the app.
pub(super) fn runs(ask: &OwnerAsk) -> Option<(&str, &str, &str, String, String)> {
    match ask {
        OwnerAsk::Step {
            space,
            hands: Some(w),
            ..
        } => Some((
            space,
            &w.bundle_id,
            &w.team_id,
            w.verb_summary.clone(),
            w.display_app(),
        )),
        OwnerAsk::HandsFill {
            space, kind, place, ..
        } => Some((
            space,
            &place.bundle_id,
            &place.team_id,
            crate::hands::fill::what(*kind).to_string(),
            place.app_name.clone(),
        )),
        _ => None,
    }
}

/// Takes a Step from its card for its one run, with everything checked again that can have changed while the card
/// waited: the app's permission, the session's process and steering epoch, the lease behind it, and who has the app.
fn claim_step(
    sessions: &mut Sessions,
    id: &str,
    ask: &OwnerAsk,
    now: u64,
) -> Result<ApprovedRun, String> {
    use crate::hands::{lease, step};
    let Some((space, bundle_id, team_id, summary, app)) = runs(ask) else {
        return Err(step::superseded());
    };
    let home = sessions.home().to_path_buf();
    let allowed = crate::hands::verbs::mint_target_permit(&home, bundle_id)
        .and_then(|(permit, _)| {
            (permit.team_id() == team_id).then_some(()).ok_or_else(|| {
                nunchiro_wire::HandsRefusalCode::AppNotAllowed.format(
                    "app team_id changed while Step card was open; step approval refused fail-closed",
                )
            })
        });
    if let Err(err) = allowed {
        retire_if_not_allowed(sessions, id, ask, &err);
        return Err(err);
    }
    lease::refresh_kill_switch_from_broker_at(&home, now);
    super::hands_steer::seen(sessions, space);
    let open = match step::claim(&home, id, now) {
        Ok(open) => open,
        Err(step::NotNow::Busy(other)) => {
            return Err(busy_for_owner(sessions, &app, &other));
        }
        Err(step::NotNow::NotReady) => return Err(lease::StartRefused::NotReady.told()),
        Err(step::NotNow::Superseded) => {
            super::hands_steer::close_cards(sessions, &[id.to_string()], true);
            step::close(&home, id);
            return Err(step::superseded());
        }
    };
    if let Err(e) = sessions.queue.answer_owner(|i| i.id == id) {
        step::give_back(&home, id, open);
        return Err(e);
    }
    Ok(ApprovedRun {
        home,
        card_id: id.to_string(),
        open,
        summary,
        app,
    })
}

/// An answer that reached the registry without an origin: a Hands card takes a No this way, never a Yes
/// (`claim_hands_yes`). Returns `Ok(None)` for non-Hands cards.
pub(crate) fn answer_hands_card(
    sessions: &mut Sessions,
    id: &str,
    answer: &Answer,
    now: u64,
) -> Result<Option<Reply>, String> {
    if *answer == Answer::AllowOnce
        && sessions
            .queue
            .owner_decision(id)
            .and_then(|i| i.owner)
            .is_some_and(|a| {
                crate::hands::step::is_hands_card(&a) && !matches!(a, OwnerAsk::Handoff { .. })
            })
    {
        return Err(WINDOW_ONLY.into());
    }
    settle_hands_card(sessions, id, answer, false, now)
}

/// Applies the owner's answer to a Hands `Lease`, `Step`, or `Pay` `Handoff` card, waking the waiting seat with the
/// outcome. Returns `Ok(None)` for non-Hands cards.
fn settle_hands_card(
    sessions: &mut Sessions,
    id: &str,
    answer: &Answer,
    read_text: bool,
    now: u64,
) -> Result<Option<Reply>, String> {
    let Some(item) = sessions.queue.owner_decision(id) else {
        return Ok(None);
    };
    let Some(ask) = item
        .owner
        .as_ref()
        .filter(|a| crate::hands::step::is_hands_card(a))
    else {
        return Ok(None);
    };
    let yes = match answer {
        Answer::AllowOnce => true,
        Answer::DenyWith { text } if !text.trim().is_empty() => return Err(STEP_NO_TEXT.into()),
        Answer::Deny | Answer::DenyWith { .. } => false,
        _ => return Err("this card takes allow_once or deny".into()),
    };
    if yes && matches!(ask, OwnerAsk::Handoff { .. }) {
        return Err(PAY_NO_YES.into());
    }
    let home = sessions.home().to_path_buf();
    if yes && matches!(ask, OwnerAsk::HandsFill { .. }) {
        return Err(FILL_NO_YES.into());
    }
    if let OwnerAsk::HandsHandoff { space, place, .. } = ask {
        // It starts and ends with the window's own requests, which fence the app off first.
        if yes {
            return Err(BY_HAND_NO_YES.into());
        }
        if crate::hands::steer::taken_by(&home, space, &place.bundle_id).is_some() {
            return Err(BY_HAND_NOW.into());
        }
    }
    if yes && !crate::hands::steer::lease_card_holds(&home, &item.session_id, id) {
        super::hands_steer::close_cards(sessions, &[id.to_string()], true);
        return Err(crate::hands::step::superseded());
    }
    let outcome = match apply_hands_answer(sessions, ask, yes, read_text, now) {
        Ok(Some(v)) => v,
        Ok(None) => return Ok(None),
        Err(err) => {
            retire_if_not_allowed(sessions, id, ask, &err);
            return Err(err);
        }
    };
    let (space, said) = outcome;
    sessions.queue.answer_owner(|i| i.id == id)?;
    use crate::hands::wait;
    let how = if yes { wait::How::Yes } else { wait::How::No };
    let outcome = wait::Outcome { how, line: said };
    let unheard = wait::hand_over(&home, &space, id, outcome).err();
    crate::hands::step::close(&home, id);
    if let Some(o) = unheard
        && let Err(e) = sessions.memory_line(&space, o.line)
    {
        eprintln!("hands step: the seat did not hear the answer: {e}");
    }
    Ok(Some(Reply::Ack))
}

/// `retire_if_not_allowed` for a Yes that was refused before it reached the registry lock.
pub(crate) fn retire_refused_card(sessions: &mut Sessions, id: &str, err: &str) {
    if let Some(ask) = sessions.queue.owner_decision(id).and_then(|i| i.owner) {
        retire_if_not_allowed(sessions, id, &ask, err);
    }
}

/// If the app was revoked or its team_id changed while the card was open, retires the card immediately so it never
/// stays stuck in Needs you.
fn retire_if_not_allowed(sessions: &mut Sessions, id: &str, ask: &OwnerAsk, err: &str) {
    if nunchiro_wire::HandsRefusalCode::parse(err)
        != Some(nunchiro_wire::HandsRefusalCode::AppNotAllowed)
    {
        return;
    }
    let Some((space, _, app)) = hands_card_target(ask) else {
        return;
    };
    close_card(sessions, id);
    let _ = sessions.memory_line(
        space,
        format!("Access to {app} is no longer allowed, so your pending Hands request was closed."),
    );
    crate::hands::lease::disarm_if_idle(sessions.home());
}

/// Runs all periodic owner-card expiry sweeps (skills, browser Steps/Leases, and Hands cards).
pub(crate) fn expire_cards(sessions: &mut Sessions, now: u64) {
    crate::team::skills::expire_cards(sessions, now);
    crate::browser::step::expire_cards(sessions, now);
    expire_hands_cards(sessions, now);
    super::hands_steer::expire_takeovers(sessions, now);
    super::hands_steer::settle_runs(sessions, now);
    super::hands_steer::show_in_menu_bar(sessions, now);
    crate::hands::step::sweep(&sessions.queue);
    let dead = crate::hands::step::dead_cards(&sessions.queue);
    super::hands_steer::close_cards(sessions, &dead, true);
}

/// A bot or a schedule waited for nothing: the Digest says so, also when it never got into the app.
fn note_unanswered(sessions: &Sessions, session_id: &str, ask: &OwnerAsk, now: u64) {
    let end = crate::queue::receipt::HandsEnd::NoAnswer;
    let (OwnerAsk::Lease {
        hands: Some(app), ..
    }
    | OwnerAsk::Handoff {
        hands: Some(app), ..
    }) = ask
    else {
        let leases = crate::hands::lease::for_home(sessions.home());
        return leases.note_end(session_id, end);
    };
    let who = runner(sessions, session_id);
    let leases = crate::hands::lease::for_home(sessions.home());
    leases.note_kept_out(session_id, who, &app.display_name(), end, now);
}

/// Hands `Lease`, `Step`, and `Pay` `Handoff` cards unanswered for `STEP_EXPIRE_MS` (30 min)
/// expire fail-closed as No and wake each resting seat.
pub(crate) fn expire_hands_cards(sessions: &mut Sessions, now: u64) {
    let taken = crate::hands::steer::taken(sessions.home());
    // While the owner is at it, the Takeover's own 30 minutes count.
    let at_it = |ask: &OwnerAsk| {
        matches!(ask, OwnerAsk::HandsHandoff { space, place, .. } if taken.iter().any(|t| {
            t.session_id == *space && t.bundle_id.eq_ignore_ascii_case(&place.bundle_id)
        }))
    };
    let gone = match sessions.queue.expire_owner(now, STEP_EXPIRE_MS, |i| {
        i.owner
            .as_ref()
            .is_some_and(|ask| crate::hands::step::is_hands_card(ask) && !at_it(ask))
    }) {
        Ok(gone) => gone,
        Err(e) => return eprintln!("hands step: expired cards not dropped: {e}"),
    };
    let mut expired_lease = false;
    for item in gone {
        crate::hands::step::close(sessions.home(), &item.id);
        let Some(ask) = item.owner.as_ref() else {
            continue;
        };
        note_unanswered(sessions, &item.session_id, ask, now);
        let (space, said) = match ask {
            OwnerAsk::Step {
                space,
                hands: Some(w),
                ..
            } => (
                space.as_str(),
                format!(
                    "The owner did not answer your Hands Step ({}) in {} within 30 minutes: it counts as No. Do not trigger it another way.",
                    w.verb_summary,
                    w.display_app()
                ),
            ),
            OwnerAsk::Lease {
                space,
                hands: Some(target),
                ..
            } => {
                expired_lease = true;
                (
                    space.as_str(),
                    format!(
                        "The owner did not answer your Hands lease for {} within 30 minutes: it counts as No.",
                        target.display_name()
                    ),
                )
            }
            OwnerAsk::Handoff {
                space,
                hands: Some(target),
                ..
            } => (
                space.as_str(),
                format!(
                    "The payment hand-off card for {} closed after 30 minutes without an answer. Do not pay another way; ask the user how to go on.",
                    target.display_name()
                ),
            ),
            OwnerAsk::HandsHandoff { space, place, .. } => (
                space.as_str(),
                format!(
                    "The owner did not do this in {} by hand within 30 minutes: it counts as No. Ask them how to go on.",
                    place.app_name
                ),
            ),
            OwnerAsk::HandsFill { space, place, .. } => (
                space.as_str(),
                format!(
                    "The owner did not pick a saved sign-in for {} within 30 minutes: it counts as No. Ask them how to go on.",
                    place.app_name
                ),
            ),
            _ => continue,
        };
        let _ = sessions.memory_line(space, said);
    }
    if expired_lease {
        crate::hands::lease::disarm_if_idle(sessions.home());
    }
}

#[cfg(test)]
#[path = "hands_tests.rs"]
pub(crate) mod tests;
