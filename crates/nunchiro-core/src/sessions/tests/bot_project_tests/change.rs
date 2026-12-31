use super::*;
use crate::team::turnover::{self, How};
use std::time::Duration;

fn finish(s: &mut Sessions, id: &str) {
    let seq = s.queue.attention(id).completion_seq;
    if let Some(send) = s.entries[id].meta.send_queue.first().map(|q| q.id.clone()) {
        s.finish_send(id, &send, "delivered").unwrap();
    }
    let row = s.entries.get_mut(id).unwrap();
    row.delivery = Default::default();
    row.delivery.touched = Some(seq);
    s.queue.acp_turn(id, true).unwrap();
    s.queue.acp_turn(id, false).unwrap();
    assert!(s.seat_idle(id));
}

fn held(c: &Chats, error: Option<String>) {
    let s = c.reg.lock().unwrap();
    assert_eq!(s.seat_in(&c.bot, &c.place).as_ref(), Some(&c.here));
    assert!(s.seat_busy(&c.old));
    let reason = error.expect("the change waits");
    for part in ["north", "south", "still at work in another project"] {
        assert!(reason.contains(part), "{reason}");
    }
}

fn busy_before(change: impl Fn(&Chats) -> Option<String>) {
    for first in [true, false] {
        moved(first, true, |c| {
            {
                let mut s = c.reg.lock().unwrap();
                finish(&mut s, &c.here);
                s.queue.acp_turn(&c.old, true).unwrap();
            }
            let result = change(c);
            assert!(handed(&c.reg, &c.here).is_empty());
            held(c, result);
        });
    }
}

#[test]
fn close_keeps_the_local_chat_while_another_turn_runs() {
    busy_before(|c| team::fresh_lead(&c.reg, &c.bot, team::Fresh::Close, Duration::ZERO).err());
}

#[test]
fn new_conversation_waits_before_asking_for_a_note() {
    busy_before(|c| team::fresh_lead(&c.reg, &c.bot, team::Fresh::Handover, Duration::ZERO).err());
}

#[test]
fn turnover_waits_before_asking_for_a_note() {
    busy_before(|c| turnover::run(&c.reg, &c.place, How::Now, Duration::ZERO).err());
}

fn busy_during(change: impl Fn(&Chats) -> Option<String> + Sync) {
    for first in [true, false] {
        moved(first, true, |c| {
            {
                let mut s = c.reg.lock().unwrap();
                finish(&mut s, &c.old);
                finish(&mut s, &c.here);
            }
            std::thread::scope(|scope| {
                let run = scope.spawn(|| change(c));
                wait_for("the handover prompt", &mut || {
                    !handed(&c.reg, &c.here).is_empty()
                });
                let note = c.place.join(turnover::NOTE);
                fs::create_dir_all(note.parent().unwrap()).unwrap();
                fs::write(note, "Work complete.").unwrap();
                {
                    let mut s = c.reg.lock().unwrap();
                    s.queue.acp_turn(&c.old, true).unwrap();
                    finish(&mut s, &c.here);
                }
                held(c, run.join().unwrap());
                assert_eq!(handed(&c.reg, &c.here).len(), 1);
            });
        });
    }
}

#[test]
fn new_conversation_rechecks_after_the_handover_turn() {
    busy_during(|c| {
        team::fresh_lead(
            &c.reg,
            &c.bot,
            team::Fresh::Handover,
            Duration::from_secs(15),
        )
        .err()
    });
}

#[test]
fn turnover_rechecks_after_the_note_is_ready() {
    busy_during(|c| turnover::run(&c.reg, &c.place, How::Now, Duration::from_secs(15)).err());
}
