//! The one fixed line to the Lead, and the time that the Lead has.
use super::{Next, Question, Seat, act, closed, hears, judge, record, retry, say};
use crate::api::{AgentKind, Reply};
use crate::room::{Kind, Message};
use crate::sessions::{Entry, Sessions};
use record::{At, Right};
use std::path::Path;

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

/// `steer_now` stops the turn of every kind but Claude, so the others get a queued line. Its id, and the time when it
/// was delivered at once.
pub(super) fn tell(s: &mut Sessions, lead: &str) -> (Option<String>, Option<i64>) {
    let newest = |s: &Sessions| s.entries.get(lead)?.meta.send_log.last().cloned();
    let before = newest(s).map(|row| row.id);
    let steers = |e: &Entry| e.meta.kind == AgentKind::Claude && e.acp.is_none();
    let sent = if s.entries.get(lead).is_some_and(steers) {
        s.steer_now(lead, lead, LINE.into(), &[])
    } else {
        s.send_line(lead, lead, LINE.into())
    };
    let sent = match sent {
        Ok(Reply::Delivery { send }) => Some(send),
        // The line went in and only the save after it failed: it is not sent again.
        _ => newest(s).filter(|row| {
            row.content == LINE && row.status == "delivered" && Some(&row.id) != before.as_ref()
        }),
    };
    let delivered = sent.as_ref().is_some_and(|row| row.status == "delivered");
    (sent.map(|row| row.id), delivered.then(now))
}

/// `left_typed` lets the next submit clear the box: not over a person's words.
pub(super) fn take_back(s: &mut Sessions, lead: &str, right: &Right) {
    let Some(send) = &right.send else {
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

/// Whether the line of a right still waits to go in: also after the Lead read the question by itself.
fn queued(s: &Sessions, q: &Question) -> bool {
    let (
        At::Lead(Right {
            send: Some(send), ..
        }),
        Some(e),
    ) = (&q.at, s.entries.get(&q.lead))
    else {
        return false;
    };
    e.meta.send_queue.iter().any(|r| r.id == *send)
}
/// Directly before the queues are written: the line of a right that is over goes to nobody, also while its log is
/// stuck. A line that cannot go in now is left to the check of each second.
pub(in crate::sessions) fn before_delivery(s: &mut Sessions) {
    let list = s.room.lead.list.iter();
    let open: Vec<Question> = list.filter(|q| queued(s, q)).cloned().collect();
    for q in open {
        let At::Lead(right) = &q.at else { continue };
        let (Some(e), Some(send)) = (s.entries.get(&q.lead), &right.send) else {
            continue;
        };
        let works = match &e.acp {
            Some(acp) => !acp.ready(),
            None => s.queue.attention(&q.lead).working,
        };
        let pasted = (e.delivery.pending_enter.as_ref()).is_some_and(|p| p.send == *send);
        let steers = s.send_meta.steers.contains(send);
        let goes = !works || pasted || steers && s.steer_ready(&q.lead).unwrap_or(false);
        if goes && gone(s, &q, right) {
            take_back(s, &q.lead, right);
        }
    }
}
fn gone(s: &Sessions, q: &Question, right: &Right) -> bool {
    if let Some(next) = closed(s, q) {
        return !matches!(next, Next::Wait);
    }
    let same = |seat: Seat| {
        (&seat.lead, seat.number, seat.moves) == (&q.lead, right.number, q.moves)
            && seat.task.map(|t| t.id) == q.asked.task
    };
    let stays = match hears(s, &q.worker) {
        Ok(seat) => seat.is_some_and(same),
        // The task file cannot be read now: the numbers in memory still say whether the Lead or the task changed.
        Err(_) => {
            let number = |of: &str| crate::ledger::Ledger::open(&s.home).number(of);
            let place = q.asked.place.to_string_lossy();
            (number(&place), number(&q.worker)) == (right.number, q.moves)
        }
    };
    !stays || over(s, q, right).is_some()
}

pub(super) fn late(right: &Right) -> Option<&'static str> {
    match right.delivered {
        Some(at) => (now() - at >= ANSWER_MS).then_some("no answer in 3 minutes"),
        None => (now() - right.asked >= REACH_MS)
            .then_some("the Lead could not be reached for 10 minutes"),
    }
}
pub(super) fn over(s: &Sessions, q: &Question, right: &Right) -> Option<&'static str> {
    let by_hand = || right.delivered.is_none() && status(s, &q.lead, right) == Some("canceled");
    late(right).or_else(|| by_hand().then_some("the line to the Lead was taken back by hand"))
}

fn right_of(s: &Sessions, id: &str) -> Option<(String, Right)> {
    let q = s.room.lead.get(id)?;
    match &q.at {
        At::Lead(right) => Some((q.lead.clone(), right.clone())),
        _ => None,
    }
}
pub(super) fn follow(s: &mut Sessions, id: &str) {
    let Some((lead, right)) = right_of(s, id) else {
        return;
    };
    if right.delivered.is_some() {
        take_back(s, &lead, &right); // the Lead read it while the log could not be cut back
    } else if status(s, &lead, &right).is_none() {
        let (send, delivered) = tell(s, &lead);
        let told = Right {
            send,
            delivered,
            ..right
        };
        record::set(s, id, At::Lead(told));
    }
}
/// As a queued line is marked delivered, before that is saved: the save can fail, and the Mac may sleep before the next
/// check. A line after the ten minutes counts not.
pub(in crate::sessions) fn line_delivered(s: &mut Sessions, send: &str) {
    for q in &mut s.room.lead.list {
        if let At::Lead(right) = &mut q.at
            && right.send.as_deref() == Some(send)
            && right.delivered.is_none()
            && now() - right.asked < REACH_MS
        {
            right.delivered = Some(now());
        }
    }
}
fn arrived(s: &mut Sessions, id: &str, right: Right) {
    let delivered = Some(now());
    record::set(s, id, At::Lead(Right { delivered, ..right }));
}

/// `dir`: the room that was read. Another room can hold the same thread name and message id.
pub(in crate::sessions::room) fn read(s: &mut Sessions, dir: &Path, messages: &[Message]) {
    for m in messages.iter().filter(|m| m.kind == Kind::Ask) {
        let newest = |q: &&Question| q.message == m.id && q.dir == dir;
        let Some(q) = s.room.lead.get(&m.thread).filter(newest).cloned() else {
            continue;
        };
        let mended = q.log().mend().is_ok();
        match (judge(s, &q), &q.at) {
            (Next::Stay | Next::Wait, At::Lead(right)) if right.delivered.is_none() => {
                if mended {
                    take_back(s, &q.lead, right);
                }
                arrived(s, &q.id, right.clone());
            }
            (next, At::Lead(_)) if mended => retry(act(s, &q.id, next)),
            _ => {}
        }
    }
}
