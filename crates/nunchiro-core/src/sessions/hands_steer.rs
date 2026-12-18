//! Where a session's life moves its Hands steering epoch (`hands::steer`): the owner's own requests, a schedule run, a
//! message from another session, and the end of a seat.
//!
//! The owner's moves are read from the request the owner's door brought, never from a sender's name: lines the core
//! itself types as the user ("go on" after a limit) steer nothing. Another agent's words end what the session knew too,
//! and neither it nor a schedule ever lifts a stop: only the owner does.
use super::{Sessions, deliver, send};
use crate::api::{AgentKind, Response};
use crate::hands::steer::{self, Steer};
use crate::queue::{self, Answer, OwnerAsk, Queue};

/// The agent process that runs the session now. An ACP agent is a child of the core, one for each connection, so its
/// pid names the connection.
pub(crate) fn incarnation(sessions: &Sessions, id: &str) -> String {
    let Some(entry) = sessions.entries.get(id) else {
        return String::new();
    };
    deliver::incarnation_of(entry)
        .or_else(|| {
            let acp = entry.acp.as_ref()?;
            let started = entry.meta.started_at.unwrap_or(0);
            Some(format!("acp:{started}:{}", acp.pid()))
        })
        .unwrap_or_default()
}

/// Reports the session's present agent process, so a resumed agent never acts for the one before it.
pub(crate) fn seen(sessions: &mut Sessions, id: &str) {
    let home = sessions.home().to_path_buf();
    let gone = steer::seen(&home, id, &incarnation(sessions, id));
    close_cards(sessions, &gone, true);
}

pub(crate) fn steered(sessions: &mut Sessions, id: &str, why: Steer) {
    let home = sessions.home().to_path_buf();
    // Before the leases go: a request that is on its way takes none in the epoch that is over.
    let mut gone = steer::advance(&home, id, why);
    match why {
        Steer::OwnerPrompt => begin_run(sessions, id, None),
        Steer::OwnerStop => crate::hands::lease::for_home(&home).stop_run(id),
        // A schedule's run begins where it fires (`Sessions::scheduled_run`). Nothing else asks for new work.
        Steer::Schedule | Steer::HandBack | Steer::Takeover | Steer::Moved => {}
    }
    if why == Steer::OwnerStop {
        // What a stopped session asked the owner to do by hand is over too, unless the owner is at it.
        gone.extend(sign_in_cards(sessions, |space, bundle| {
            space == id && steer::taken_by(&home, space, bundle).is_none()
        }));
    }
    // A session the owner just stopped is not woken to hear that its card closed.
    close_cards(sessions, &gone, why != Steer::OwnerStop);
}

/// Starts the session's next run, with whole budgets. `fire_ms`: the moment a schedule fired, which names its run.
pub(crate) fn begin_run(sessions: &mut Sessions, id: &str, fire_ms: Option<u64>) {
    let leases = crate::hands::lease::for_home(sessions.home());
    if let Some(log) = leases.begin_run(id, fire_ms, queue::now_ms()) {
        super::hands::record_run(sessions, log);
    }
}

/// Ends what started without a card once its turn is over, and reports the work that ended.
pub(super) fn settle_runs(sessions: &mut Sessions, now: u64) {
    let home = sessions.home().to_path_buf();
    let leases = crate::hands::lease::for_home(&home);
    let ended = leases.settle_runs(now, |id| sessions.queue.attention(id).working);
    for (_, log) in ended {
        super::hands::record_run(sessions, log);
    }
    // What ended above can have been the last lease: then the hotkey and the menu bar item go with it.
    crate::hands::lease::refresh_kill_switch_from_broker_at(&home, now);
}

/// The helper's menu bar item names who uses which app, also for an approved step whose lease is over while it runs.
pub(crate) fn show_in_menu_bar(sessions: &Sessions, now: u64) {
    let home = sessions.home();
    let broker = crate::hands::broker::for_home(home);
    if !broker.status().available {
        return;
    }
    let row = |(id, bundle): (String, String)| {
        serde_json::json!({
            "caller_key": id,
            "who": super::hands::named(sessions, &id),
            "app": crate::hands::autonomy::app_name(home, &bundle),
            "paused": steer::fenced(home, &id, &bundle),
        })
    };
    let all = crate::hands::lease::for_home(home);
    let leased = all.list(None, now).into_iter();
    let leased = leased.map(|l| (l.session_id, l.bundle_id));
    let rows: Vec<_> = leased.chain(all.running_off_lease()).map(row).collect();
    broker.show_in_menu(rows.into());
}

/// Takes the cards of ended Steps, and of leases asked for before a stop, away. `tell`: the sessions of the Steps hear
/// it.
pub(crate) fn close_cards(sessions: &mut Sessions, cards: &[String], tell: bool) {
    for card in cards {
        let Some(item) = sessions.queue.owner_decision(card) else {
            continue;
        };
        if let Err(e) = sessions.queue.answer_owner(|i| i.id == *card) {
            eprintln!("hands step: a superseded card stays: {e}");
            continue;
        }
        sessions.changed();
        if matches!(item.owner, Some(OwnerAsk::Lease { .. })) {
            crate::hands::lease::disarm_if_idle(sessions.home()); // nothing may be left that the hotkey stops
        }
        if tell
            && let Some(ask) = &item.owner
            && let Some((_, _, _, summary, app)) = super::hands::runs(ask)
        {
            let _ = sessions.memory_line(
                &item.session_id,
                format!(
                    "Your Hands Step ({summary}) in {app} no longer holds: this chat or the app moved on since. Its card is closed and nothing ran. Take a fresh snapshot and ask again if it is still needed."
                ),
            );
        }
    }
}

/// The open cards that ask the owner to do something by hand, of the `(session, app)` pairs `of` picks.
fn sign_in_cards(sessions: &Sessions, of: impl Fn(&str, &str) -> bool) -> Vec<String> {
    let picked = |i: &queue::Decision| {
        matches!(&i.owner, Some(OwnerAsk::HandsHandoff { space, place, .. })
            if of(space, &place.bundle_id))
    };
    let items = sessions.queue.owner_items();
    items.into_iter().filter(picked).map(|i| i.id).collect()
}

/// The owner's time in an app is over: its card closes, and the call that waits for it, or else the session, gets the
/// line.
pub(crate) fn done_by_hand(
    sessions: &mut Sessions,
    id: &str,
    bundle_id: &str,
    how: crate::hands::wait::How,
    line: String,
) {
    let home = sessions.home().to_path_buf();
    let cards = sign_in_cards(sessions, |space, bundle| {
        space == id && bundle.eq_ignore_ascii_case(bundle_id)
    });
    let mut left = Some(crate::hands::wait::Outcome { how, line });
    for card in &cards {
        left = left.and_then(|o| crate::hands::wait::hand_over(&home, id, card, o).err());
    }
    close_cards(sessions, &cards, false);
    if let Some(o) = left
        && let Err(e) = sessions.memory_line(id, o.line)
    {
        eprintln!("hands: a session did not hear that the owner is done: {e}");
    }
}

fn then(sessions: &mut Sessions, id: &str, why: Steer, reply: Response) -> Response {
    if reply.is_ok() {
        steered(sessions, id, why);
    }
    reply
}

/// An ACP agent has no box to type into: any words that reach it are one whole prompt, with or without an Enter.
fn no_box(sessions: &Sessions, id: &str) -> bool {
    sessions
        .entries
        .get(id)
        .is_some_and(|e| e.meta.kind == AgentKind::Acp)
}

/// The owner's text typed into the session without an Enter: the turn it was in is an old one, but nobody asked for a
/// new one yet, so a stop stays.
pub(super) fn owner_types(sessions: &mut Sessions, id: &str, text: String) -> Response {
    let why = if no_box(sessions, id) {
        Steer::OwnerPrompt
    } else {
        Steer::Moved
    };
    let reply = sessions.send("user", id, text, vec![], false);
    then(sessions, id, why, reply)
}

pub(super) fn owner_prompts(sessions: &mut Sessions, id: &str, text: String) -> Response {
    let reply = send::handle_agent_prompt(sessions, id, text);
    then(sessions, id, Steer::OwnerPrompt, reply)
}

pub(super) fn owner_steers(
    sessions: &mut Sessions,
    id: &str,
    text: String,
    seen: &[String],
) -> Response {
    let reply = sessions.steer_now("user", id, text, seen);
    then(sessions, id, Steer::OwnerPrompt, reply)
}

/// What keys or raw text from the owner mean for the session's Hands.
enum Keys {
    Stop,
    Submit,
    Other,
}

/// `run` sends the keys. A stop counts before they go and whatever becomes of them. An Enter counts as a prompt once it
/// went, unless it answers a question that is on the screen; when the screen cannot say, a stop stays.
fn keyed(
    sessions: &mut Sessions,
    id: &str,
    keys: Keys,
    run: impl FnOnce(&mut Sessions) -> Response,
) -> Response {
    match keys {
        Keys::Other => run(sessions),
        Keys::Stop => {
            steered(sessions, id, Steer::OwnerStop);
            run(sessions)
        }
        Keys::Submit => {
            let dialog = sessions.dialog_on_screen(id);
            let reply = run(sessions);
            match dialog {
                Ok(true) => reply,
                Ok(false) => then(sessions, id, Steer::OwnerPrompt, reply),
                Err(_) => then(sessions, id, Steer::Moved, reply),
            }
        }
    }
}

fn key_meaning(keys: &[String]) -> Keys {
    let enter = keys.last().is_some_and(|k| k.eq_ignore_ascii_case("enter"));
    if send::interrupt_key(keys) {
        Keys::Stop
    } else if enter {
        Keys::Submit
    } else {
        Keys::Other
    }
}

pub(super) fn owner_keys(sessions: &mut Sessions, id: &str, keys: Vec<String>) -> Response {
    let meaning = key_meaning(&keys);
    keyed(sessions, id, meaning, |s| {
        s.agent_keys("user", id, keys, true)
    })
}

pub(super) fn window_keys(
    sessions: &mut Sessions,
    id: String,
    keys: Vec<String>,
    seen: Vec<String>,
    composer: bool,
) -> Response {
    let meaning = match key_meaning(&keys) {
        // The words before it were the prompt already.
        Keys::Submit if no_box(sessions, &id) => Keys::Other,
        meaning => meaning,
    };
    keyed(sessions, &id.clone(), meaning, |s| {
        send::handle_send_keys(s, id, keys, seen, composer)
    })
}

pub(super) fn window_text(
    sessions: &mut Sessions,
    id: String,
    text: String,
    seen: Vec<String>,
    composer: bool,
) -> Response {
    let meaning = match text.as_str() {
        "\x1b" | "\x03" => Keys::Stop,
        t if send::terminal_report(t) => Keys::Other,
        t if t.ends_with('\r') || no_box(sessions, &id) => Keys::Submit,
        _ => Keys::Other,
    };
    keyed(sessions, &id.clone(), meaning, |s| {
        send::handle_send_text(s, id, text, seen, composer)
    })
}

/// Whether this answer reaches the session that asked as a message: a No with words, or the choice of a question that
/// is answered by the next prompt.
pub(super) fn writes(item: &queue::Decision, answer: &Answer) -> bool {
    match answer {
        Answer::DenyWith { text } => !text.trim().is_empty(),
        Answer::Choose { .. } => queue::answered_by_message(item),
        _ => false,
    }
}

/// The owner's answer to an item.
pub(super) fn owner_answers(
    sessions: &mut Sessions,
    item: &str,
    answer: Answer,
    confirmed: bool,
) -> Response {
    let asked = sessions.queue.decision(item).ok();
    let asked = asked.filter(|d| writes(d, &answer)).map(|d| d.session_id);
    let reply = sessions.answer(item, answer, confirmed);
    match asked {
        Some(id) => then(sessions, &id, Steer::OwnerPrompt, reply),
        None => reply,
    }
}

/// Another session wrote to this one: what it decided before that ends, and a stop of the owner stays.
pub(super) fn agent_wrote(sessions: &mut Sessions, id: &str, reply: Response) -> Response {
    then(sessions, id, Steer::Moved, reply)
}

/// Takeovers nobody handed back for 30 minutes end, and their sessions hear it.
pub(super) fn expire_takeovers(sessions: &mut Sessions, now: u64) {
    let home = sessions.home().to_path_buf();
    for (id, app) in steer::expire_takeovers(&home, now) {
        let line = format!(
            "The owner's time in {app} ended after 30 minutes without a hand-back. The app is free again, but do not act in it before the owner's next message. Its text stays hidden until the sign-in form is gone."
        );
        done_by_hand(sessions, &id, &app, crate::hands::wait::How::Unsure, line);
    }
}

/// The seat is over: it closed, or another session or agent took its place. Its leases, held ops, app locks, snapshots
/// and Hands cards go at once, so nothing of it can run later or keep an app.
pub(super) fn release(queue: &mut Queue, id: &str) {
    let home = queue.home().to_path_buf();
    let revoked = crate::hands::lease::for_home(&home).revoke_session(id);
    let leases = crate::hands::lease::for_home(&home);
    if let Some(log) = leases.take_log(id)
        && let Err(e) = crate::store::new_id().and_then(|row| {
            queue.record_receipt(queue::receipt::Receipt::hands_run(
                row,
                queue::now_ms(),
                log,
            ))
        })
    {
        eprintln!("hands: a run is not in the Digest: {e}");
    }
    leases.forget_seat(id);
    steer::forget(&home, id, queue::now_ms());
    crate::hands::latch::forget_session(&home, id);
    for bundle_id in revoked {
        crate::hands::lease::end_if_unused(&home, &bundle_id);
    }
    let hands = |i: &queue::Decision| {
        i.session_id == id
            && i.owner
                .as_ref()
                .is_some_and(crate::hands::step::is_hands_card)
    };
    if queue.owner_items().iter().any(hands)
        && let Err(e) = queue.answer_owner(hands)
    {
        eprintln!("hands: the cards of an ended seat stay: {e}");
    }
}
