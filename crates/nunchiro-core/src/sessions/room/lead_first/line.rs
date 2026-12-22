//! The one fixed line to the Lead, and the time that the Lead has.
use super::{Assigned, At, blocked, commit, moves, say};
use crate::api::{AgentKind, Reply};
use crate::queue::{self};
use crate::room::{Kind, Message};
use crate::sessions::{Entry, Sessions};

const LINE: &str = "a question of a worker waits for you: run nunchiro agent check";
const ANSWER_MS: u64 = 3 * 60_000;
const REACH_MS: u64 = 10 * 60_000;

#[derive(Debug, Default)]
pub(in crate::sessions::room) struct Line {
    ours: bool,
    pub(in crate::sessions::room) asked: i64,
    pub(in crate::sessions::room) delivered: Option<i64>,
    pub(in crate::sessions::room) send: Option<String>,
}

/// `Instant` stops while a Mac sleeps; this clock does not, and nobody can set it.
fn steady() -> i64 {
    #[cfg(target_os = "linux")]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    #[cfg(not(target_os = "linux"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(CLOCK, &mut now) };
    now.tv_sec * 1000 + now.tv_nsec / 1_000_000
}

pub(super) fn start(s: &mut Sessions, id: &str) {
    let line = Line {
        ours: true,
        asked: steady(),
        ..Line::default()
    };
    s.room.lead.lines.insert(id.into(), line);
}
pub(super) fn ours(s: &Sessions, id: &str) -> bool {
    s.room.lead.lines.get(id).is_some_and(|line| line.ours)
}
/// No line when a stored time lies ahead: the clock was set back, and `late` then ends the Lead's time.
pub(super) fn restore(s: &mut Sessions, id: &str) {
    if s.room.lead.lines.contains_key(id) {
        return;
    }
    let Some(a) = s.room.lead.get(id) else {
        return;
    };
    let (now, here) = (queue::now_ms(), steady());
    let since = |at: u64| now.checked_sub(at).map(|gone| here - gone as i64);
    if let Some(asked) = since(a.ask.at)
        && let Some(delivered) = a.delivered.map(since).map_or(Some(None), |at| at.map(Some))
    {
        let line = Line {
            ours: false,
            asked,
            delivered,
            send: None,
        };
        s.room.lead.lines.insert(id.into(), line);
    }
}

pub(super) fn late(s: &Sessions, a: &Assigned) -> Option<&'static str> {
    let Some(line) = s.room.lead.lines.get(&a.ask.id) else {
        return Some("the clock was set back");
    };
    let (now, here) = (queue::now_ms(), steady());
    let gone = |wall: u64, own: i64| now.saturating_sub(wall).max((here - own).max(0) as u64);
    let asked = gone(a.ask.at, line.asked);
    match a.delivered {
        Some(at) if gone(at, line.delivered.unwrap_or(here)) >= ANSWER_MS => {
            Some("no answer in 3 minutes")
        }
        Some(_) => (asked >= REACH_MS + ANSWER_MS).then_some("no answer in 13 minutes"),
        None => (asked >= REACH_MS).then_some("the Lead could not be reached for 10 minutes"),
    }
}

/// `steer_now` stops the turn of every kind but Claude, so the others get a queued line.
pub(super) fn tell(s: &mut Sessions, id: &str) {
    let Some(lead) = s.room.lead.get(id).map(|a| a.lead.clone()) else {
        return;
    };
    let steers = |e: &Entry| e.meta.kind == AgentKind::Claude && e.acp.is_none();
    let sent = if s.entries.get(&lead).is_some_and(steers) {
        s.steer_now(&lead, &lead, LINE.into(), &[])
    } else {
        s.send_line(&lead, &lead, LINE.into())
    };
    if let Ok(Reply::Delivery { send }) = sent
        && let Some(line) = s.room.lead.lines.get_mut(id)
    {
        line.send = Some(send.id);
    }
}

/// `left_typed` lets the next submit clear the box: not over a person's words.
pub(super) fn cancel(s: &mut Sessions, a: &Assigned) {
    let line = s.room.lead.lines.get_mut(&a.ask.id);
    let Some(send) = line.and_then(|l| l.send.take()) else {
        return;
    };
    if a.delivered.is_some() {
        return;
    }
    let lead = &a.lead;
    let edited = s.box_edited(lead);
    let Some(e) = s.entries.get_mut(lead) else {
        return;
    };
    let waits = |p: &mut crate::sessions::PendingEnter| p.send == send;
    if e.delivery.pending_enter.take_if(waits).is_some() && !edited {
        e.delivery.left_typed = true;
    }
    if e.meta.send_queue.iter().any(|r| r.id == send)
        && let Err(e) = s.finish_send(lead, &send, "canceled")
    {
        say(format!(
            "the line for a question that left the Lead was not canceled: {e}"
        ));
    }
}

/// `Some`: the question leaves the Lead.
pub(super) fn deliver(s: &mut Sessions, a: &Assigned) -> Option<&'static str> {
    if a.delivered.is_some() {
        return None;
    }
    let send = s.room.lead.lines.get(&a.ask.id)?.send.clone();
    let status = send.and_then(|send| {
        let meta = &s.entries.get(&a.lead)?.meta;
        let mut rows = meta.send_queue.iter().chain(meta.send_log.iter());
        rows.find(|r| r.id == send).map(|r| r.status.clone())
    });
    match status.as_deref() {
        Some("delivered") => arrived(s, &a.ask.id),
        Some("canceled") => return Some("the line to the Lead was taken back by hand"),
        Some(_) => {}
        None => tell(s, &a.ask.id),
    }
    None
}
fn arrived(s: &mut Sessions, id: &str) {
    let now = queue::now_ms();
    let saved = commit(s, |list| {
        if let Some(a) = list.iter_mut().find(|a| a.ask.id == id) {
            a.delivered = Some(now);
        }
    });
    if saved.is_ok()
        && let Some(line) = s.room.lead.lines.get_mut(id)
    {
        line.delivered = Some(steady());
    }
}

pub(in crate::sessions::room) fn read(s: &mut Sessions, messages: &[Message]) {
    for m in messages.iter().filter(|m| m.kind == Kind::Ask) {
        let open = |a: &&Assigned| a.at == At::Lead && a.delivered.is_none();
        let Some(a) = s.room.lead.get(&m.thread).filter(open).cloned() else {
            continue;
        };
        if let Some(why) = blocked(s, &a) {
            moves::retry(moves::to_owner(s, &a.ask.id, why));
            continue;
        }
        cancel(s, &a);
        arrived(s, &a.ask.id);
    }
}
