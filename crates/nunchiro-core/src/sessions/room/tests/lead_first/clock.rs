//! The deadlines, a restart, and the line to the Lead.
use super::*;
use crate::room::faults::{self, Fail};

#[test]
fn a_line_delivered_after_ten_minutes_starts_no_new_time() {
    for by_check in [false, true] {
        let (mut f, lead, worker, _) = led(&format!("lf-late-line-{by_check}"));
        f.core.queue.acp_turn(&lead, true).unwrap();
        let ask = asks(&mut f, &worker);
        older(&mut f, 10 * MINUTE);
        if by_check {
            check(&mut f, &lead);
        } else {
            let row = f.core.entries[&lead].meta.send_queue[0].id.clone();
            f.core.finish_send(&lead, &row, "delivered").unwrap();
            pass(&mut f);
        }
        assert_eq!(cards(&f).len(), 1);
        assert!(reply(&mut f, &lead, &ask, "8080").is_err());
    }
}
#[test]
fn a_restart_sends_one_new_line_and_only_after_the_checks() {
    let (mut f, lead, worker, _) = led("lf-resend");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    restart(&mut f);
    for _ in 0..3 {
        pass(&mut f);
    }
    let sent = lines(&f, &lead);
    assert_eq!((sent.len(), &*sent[0]), (2, "canceled"), "{sent:?}");

    let (mut f, lead, worker, task) = led("lf-resend-moved");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    change(&f, &task, |t| t.custody.holder = CustodyHolder::Owner);
    restart(&mut f);
    for _ in 0..3 {
        pass(&mut f);
    }
    assert_eq!(
        lines(&f, &lead),
        ["canceled"],
        "no line for a moved question"
    );
    assert_eq!(cards(&f).len(), 1);
}
#[test]
fn a_line_canceled_by_hand_is_not_sent_again() {
    let (mut f, lead, worker, _) = led("lf-by-hand");
    f.core.queue.acp_turn(&lead, true).unwrap();
    asks(&mut f, &worker);
    let row = f.core.entries[&lead].meta.send_queue[0].id.clone();
    f.core.finish_send(&lead, &row, "canceled").unwrap();
    for _ in 0..3 {
        pass(&mut f);
    }
    assert_eq!(lines(&f, &lead), ["canceled"]);
    assert_eq!(cards(&f).len(), 1);
}
#[test]
fn what_the_owner_typed_is_never_the_cores_words() {
    let (mut f, lead, _) = pasted("lf-typed");
    key(&mut f, &lead, "mine");
    assert!(f.core.entries[&lead].delivery.pending_enter.is_some());
    pass(&mut f);
    assert_eq!(cards(&f).len(), 1, "the box holds the owner's words");
    let left = &f.core.entries[&lead].delivery;
    assert!(left.pending_enter.is_none() && !left.left_typed);
}
#[test]
fn a_failed_write_does_not_lose_the_time_of_the_move() {
    let (mut f, lead, worker, _) = led("lf-move-later");
    let ask = asks(&mut f, &worker);
    older(&mut f, 13 * MINUTE);
    faults::fail(0, usize::MAX, Fail::Sync);
    pass(&mut f);
    assert!(cards(&f).is_empty() && reply(&mut f, &lead, &ask, "8080").is_err());
    faults::heal();
    pass(&mut f);
    assert_eq!(cards(&f).len(), 1);
}
