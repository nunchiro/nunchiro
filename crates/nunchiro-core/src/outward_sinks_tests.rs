//! Proof tests for consuming `OutwardPermit` enforcement at all three outward sinks in
//! `nunchiro-core`: `OutboxEmit`, `SeatTextWrite`, and `SubprocessSpawn` (ADR 0003).
use nunchiro_safety::outward::{
    OutwardFacts, OutwardRefusal, OutwardSink, OutwardTarget, decide_outward,
};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

fn scratch_home(tag: &str) -> PathBuf {
    let id = crate::store::new_id().unwrap();
    let short = &id[..id.len().min(8)];
    let dir = std::env::temp_dir().join(format!("nh-os-{tag}-{short}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn outward_sink_outbox_emit_consumes_approved_permit_and_refuses_mismatches() {
    let home = scratch_home("outbox");
    let broker = crate::hands::broker::for_home(&home);
    let args = json!({"title": "Buy milk"});
    let op = "reminder_add";
    let args_hash = crate::approval::outward_call_hash(op, &args);

    // 1. Unapproved OutboxEmit fails closed at decide_outward.
    let err = decide_outward(&OutwardFacts {
        tool: op,
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::OutboxEmit,
            target_id: op.into(),
            payload_fingerprint: args_hash.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap_err();
    assert!(
        matches!(err, OutwardRefusal::ApprovalRequired { .. }),
        "{err}"
    );

    // 2. Wrong-sink permit (SeatTextWrite, NotRequired) fails closed at run_outbox_with_permit.
    let wrong_sink = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: op.into(),
            payload_fingerprint: args_hash.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    let (started, res) =
        broker.run_outbox_with_permit(wrong_sink, args.clone(), Duration::from_secs(1));
    assert!(!started);
    assert!(
        res.unwrap_err().contains("lacks owner approval"),
        "non-OwnerApproved permit must be refused at outbox sink"
    );

    // 3. OwnerApproved permit with wrong sink (SubprocessSpawn for an outward Bash publish) fails closed.
    let wrong_approved_sink = decide_outward(&OutwardFacts {
        tool: "Bash",
        command: Some("npm publish"),
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SubprocessSpawn,
            target_id: op.into(),
            payload_fingerprint: args_hash.clone(),
        },
        owner_approved_fingerprint: Some(&args_hash),
    })
    .unwrap();
    let (started, res) =
        broker.run_outbox_with_permit(wrong_approved_sink, args.clone(), Duration::from_secs(1));
    assert!(!started);
    assert!(
        res.unwrap_err().contains("requires an OutboxEmit permit"),
        "wrong sink permit must fail closed at outbox sink"
    );

    // 4. OwnerApproved OutboxEmit permit with swapped args fails closed at sink fingerprint check.
    let valid_for_milk = decide_outward(&OutwardFacts {
        tool: op,
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::OutboxEmit,
            target_id: op.into(),
            payload_fingerprint: args_hash.clone(),
        },
        owner_approved_fingerprint: Some(&args_hash),
    })
    .unwrap();
    let swapped = json!({"title": "Wire money"});
    let (started, res) =
        broker.run_outbox_with_permit(valid_for_milk, swapped, Duration::from_secs(1));
    assert!(!started);
    assert!(
        res.unwrap_err()
            .contains("does not match permit fingerprint"),
        "swapped args must fail closed at outbox sink"
    );

    // 5. Legitimate approved OutboxEmit permit succeeds with an attached helper.
    let helper_broker = broker.clone();
    let helper = std::thread::spawn(move || {
        let job = helper_broker
            .next(Some("0.1.0".into()), vec![], Duration::from_secs(2))
            .expect("helper receives job");
        assert_eq!(job.op, "reminder_add");
        helper_broker
            .done(job.id, Ok(json!({"created": true})))
            .unwrap();
    });
    assert!(broker.wait_until_attached(Duration::from_secs(2)));
    let valid = decide_outward(&OutwardFacts {
        tool: op,
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::OutboxEmit,
            target_id: op.into(),
            payload_fingerprint: args_hash.clone(),
        },
        owner_approved_fingerprint: Some(&args_hash),
    })
    .unwrap();
    let (started, res) = broker.run_outbox_with_permit(valid, args, Duration::from_secs(2));
    assert!(started);
    assert_eq!(res.unwrap(), json!({"created": true}));
    helper.join().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn outward_sink_subprocess_spawn_consumes_permit_and_refuses_swaps_and_empty_target() {
    // 1. Empty program target fails closed.
    let mut empty_cmd = crate::process::command("");
    let empty_err = crate::process::mint_spawn_permit(&empty_cmd).unwrap_err();
    assert!(empty_err.contains("outward_empty_target"), "{empty_err}");
    let _ = &mut empty_cmd;

    // 2. Wrong-sink permit fails closed at spawn_with_permit.
    let mut echo = crate::process::command("/bin/echo");
    echo.arg("hello");
    let fp = crate::process::command_fingerprint(&echo);
    let wrong_sink = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: "/bin/echo".into(),
            payload_fingerprint: fp.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    let err = crate::process::spawn_with_permit(&mut echo, wrong_sink).unwrap_err();
    assert!(err.contains("outward_sink_mismatch"), "{err}");

    // 3. Swapped arguments fail closed at spawn_with_permit.
    let permit_for_hello = crate::process::mint_spawn_permit(&echo).unwrap();
    let mut swapped_echo = crate::process::command("/bin/echo");
    swapped_echo.arg("tampered");
    let err = crate::process::spawn_with_permit(&mut swapped_echo, permit_for_hello).unwrap_err();
    assert!(err.contains("outward_target_mismatch"), "{err}");

    // 4. Legitimate process::output mints and consumes a SubprocessSpawn permit with zero false positives.
    let mut ok_cmd = crate::process::command("/bin/echo");
    ok_cmd.arg("permit-ok");
    let out = crate::process::output(ok_cmd, Duration::from_secs(5)).unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "permit-ok");
}

#[test]
fn outward_sink_seat_text_write_enforces_sink_target_and_payload_fingerprint() {
    let home = scratch_home("pty");
    let mut cmd = portable_pty::CommandBuilder::new("/bin/cat");
    cmd.cwd(&home);
    let mut pty = crate::pty::Pty::spawn(&home, "seat-1", cmd, &[]).expect("spawn cat PTY");

    let payload = b"hello-permit\n";
    let fp = crate::pty::payload_fingerprint(payload);

    // 1. Empty target_id fails closed at decide_outward.
    let empty_err = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: "   ".into(),
            payload_fingerprint: fp.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap_err();
    assert_eq!(empty_err, OutwardRefusal::EmptyTarget);

    // 2. Wrong-sink permit (SubprocessSpawn) fails closed at write_with_permit.
    let wrong_sink = decide_outward(&OutwardFacts {
        tool: "subprocess_spawn",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SubprocessSpawn,
            target_id: "seat-1".into(),
            payload_fingerprint: fp.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    let err = pty
        .write_with_permit("seat-1", wrong_sink, payload)
        .unwrap_err();
    assert!(err.contains("outward_sink_mismatch"), "{err}");

    // 3. Permit minted for another session fails closed.
    let wrong_session = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: "seat-other".into(),
            payload_fingerprint: fp.clone(),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    let err = pty
        .write_with_permit("seat-1", wrong_session, payload)
        .unwrap_err();
    assert!(err.contains("outward_target_mismatch"), "{err}");

    // 4. Permit minted for different payload bytes fails closed.
    let wrong_payload = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: "seat-1".into(),
            payload_fingerprint: crate::pty::payload_fingerprint(b"other"),
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    let err = pty
        .write_with_permit("seat-1", wrong_payload, payload)
        .unwrap_err();
    assert!(err.contains("outward_target_mismatch"), "{err}");

    // 5. Matching SeatTextWrite permit succeeds.
    let valid = decide_outward(&OutwardFacts {
        tool: "seat_text_write",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SeatTextWrite,
            target_id: "seat-1".into(),
            payload_fingerprint: fp,
        },
        owner_approved_fingerprint: None,
    })
    .unwrap();
    pty.write_with_permit("seat-1", valid, payload).unwrap();

    drop(pty);
    let _ = std::fs::remove_dir_all(&home);
}
