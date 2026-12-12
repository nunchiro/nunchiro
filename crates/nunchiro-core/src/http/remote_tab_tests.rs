//! Queue-cap and pacing unit tests for `RemoteTab` (Q10 + REMOTE-CHAT-01).
use super::remote_tab::{BUSY, INBOX_TEST, held, test_tab_pair};
use crate::api::Request;
use std::sync::atomic::Ordering;

#[test]
fn a_window_that_falls_behind_holds_the_read() {
    let max = super::UNACKED_MAX;
    assert!(
        !held(max * 4, None),
        "a window that never acks is not paced"
    );
    assert!(!held(max, Some(0)));
    assert!(held(max + 1, Some(0)));
    assert!(!held(max + 1, Some(1)), "an ack lets the read go on");
    assert!(
        !held(10, Some(99)),
        "an ack past what was sent holds nothing"
    );
}

/// Security look 11-17: the queue of requests for a machine had no bound. Over the count or the bytes a request is
/// refused, and a refused one leaves nothing counted.
#[test]
fn requests_over_the_bound_are_refused_not_queued() {
    let h = test_tab_pair();
    for i in 0..INBOX_TEST {
        assert!(h.tab.unwatch(format!("s{i}")).is_ok(), "{i}");
    }
    let counted = h.queued.load(Ordering::SeqCst);
    assert_eq!(h.tab.unwatch("one more".into()).unwrap_err(), BUSY);
    assert_eq!(h.queued.load(Ordering::SeqCst), counted);

    let h = test_tab_pair();
    let text = |n: usize| Request::SendText {
        id: "s".into(),
        text: "x".repeat(n),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    for frame in 0..3 {
        assert!(h.tab.call(frame, "m".into(), text(1 << 20)).is_ok());
    }
    assert_eq!(h.tab.call(3, "m".into(), text(1 << 20)).unwrap_err(), BUSY);
    assert!(
        h.tab.call(4, "m".into(), text(16)).is_ok(),
        "a small one still fits"
    );
}

#[test]
fn remote_chat_requests_respect_inbox_count_and_byte_bounds() {
    let h = test_tab_pair();
    for i in 0..INBOX_TEST {
        assert!(
            h.tab
                .chat(i as u64, format!("s{i}"), "macbook".into(), None)
                .is_ok(),
            "chat {i} should fit within INBOX={INBOX_TEST}"
        );
    }
    let counted = h.queued.load(Ordering::SeqCst);
    assert_eq!(
        h.tab
            .chat(999, "overflow".into(), "macbook".into(), None)
            .unwrap_err(),
        BUSY
    );
    assert_eq!(
        h.queued.load(Ordering::SeqCst),
        counted,
        "refused chat request must not leak queued byte count"
    );

    let h = test_tab_pair();
    let big = || Request::SendText {
        id: "s".into(),
        text: "x".repeat(1 << 20),
        seen: vec![],
        composer: false,
        unheard: false,
    };
    for frame in 0..3 {
        assert!(h.tab.call(frame, "m".into(), big()).is_ok());
    }
    assert!(
        h.tab.chat(10, "s1".into(), "m".into(), None).is_ok(),
        "small chat request fits under 4 MiB byte bound"
    );
}
