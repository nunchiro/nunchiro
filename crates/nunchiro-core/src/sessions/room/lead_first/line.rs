//! The one fixed line to the Lead, and the time that the Lead has.
use super::{Next, Question, act, judge, record, retry, say};
use crate::api::{AgentKind, Reply};
use crate::room::{Kind, Message};
use crate::sessions::{Entry, Sessions};
use record::{At, Right};

const LINE: &str = "a question of a worker waits for you: run nunchiro agent check";
const ANSWER_MS: i64 = 3 * 60_000;
pub(super) const REACH_MS: i64 = 10 * 60_000;

/// `Instant` stops while a Mac sleeps; this clock does not, and nobody can set it.
pub(super) fn now() -> i64 {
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

/// `steer_now` stops the turn of every kind but Claude, so the others get a queued line.
pub(super) fn tell(s: &mut Sessions, lead: &str) -> Option<String> {
    let steers = |e: &Entry| e.meta.kind == AgentKind::Claude && e.acp.is_none();
    let sent = if s.entries.get(lead).is_some_and(steers) {
        s.steer_now(lead, lead, LINE.into(), &[])
    } else {
        s.send_line(lead, lead, LINE.into())
    };
    match sent {
        Ok(Reply::Delivery { send }) => Some(send.id),
        _ => None,
    }
}

/// `left_typed` lets the next submit clear the box: not over a person's words.
pub(super) fn take_back(s: &mut Sessions, lead: &str, right: &Right) {
    let (Some(send), None) = (&right.send, right.delivered) else {
        return;
    };
    let edited = s.box_edited(lead);
    let Some(e) = s.entries.get_mut(lead) else {
        return;
    };
    let waits = |p: &mut crate::sessions::PendingEnter| p.send == *send;
    if e.delivery.pending_enter.take_if(waits).is_some() && !edited {
        e.delivery.left_typed = true;
    }
    if e.meta.send_queue.iter().any(|r| r.id == *send)
        && let Err(e) = s.finish_send(lead, send, "canceled")
    {
        say(format!(
            "the line for a question that left the Lead was not canceled: {e}"
        ));
    }
}

fn status<'a>(s: &'a Sessions, lead: &str, right: &Right) -> Option<&'a str> {
    let send = right.send.as_ref()?;
    let meta = &s.entries.get(lead)?.meta;
    let mut rows = meta.send_queue.iter().chain(meta.send_log.iter());
    rows.find(|r| r.id == *send).map(|r| r.status.as_str())
}

pub(super) fn over(s: &Sessions, q: &Question, right: &Right) -> Option<&'static str> {
    match right.delivered {
        Some(at) => (now() - at >= ANSWER_MS).then_some("no answer in 3 minutes"),
        None if status(s, &q.lead, right) == Some("canceled") => {
            Some("the line to the Lead was taken back by hand")
        }
        None => (now() - right.asked >= REACH_MS)
            .then_some("the Lead could not be reached for 10 minutes"),
    }
}

pub(super) fn follow(s: &mut Sessions, id: &str) {
    let Some(q) = s.room.lead.get(id) else {
        return;
    };
    let (lead, At::Lead(right)) = (q.lead.clone(), q.at.clone()) else {
        return;
    };
    if right.delivered.is_none() {
        match status(s, &lead, &right) {
            Some("delivered") => arrived(s, id, right),
            Some(_) => {}
            None => {
                let send = tell(s, &lead);
                record::set(s, id, At::Lead(Right { send, ..right }));
            }
        }
    }
}
fn arrived(s: &mut Sessions, id: &str, right: Right) {
    let delivered = Some(now());
    record::set(s, id, At::Lead(Right { delivered, ..right }));
}

pub(in crate::sessions::room) fn read(s: &mut Sessions, messages: &[Message]) {
    for m in messages.iter().filter(|m| m.kind == Kind::Ask) {
        let newest = |q: &&Question| q.message == m.id;
        let Some(q) = s.room.lead.get(&m.thread).filter(newest).cloned() else {
            continue;
        };
        match (judge(s, &q), &q.at) {
            (Next::Stay, At::Lead(right)) if right.delivered.is_none() => {
                take_back(s, &q.lead, right);
                arrived(s, &q.id, right.clone());
            }
            (next, At::Lead(_)) => retry(act(s, &q.id, next)),
            _ => {}
        }
    }
}
