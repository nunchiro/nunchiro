//! The Mac's line for heavy work as the registry serves it (`sessions/mac.rs`, `crate::governor`).
use super::*;

/// Each call from its own subagent, so they run side by side (one agent's next call ends its last one).
fn mac(f: &mut Flood, event: &str, call: &str, command: &str) -> Response {
    f.core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: f.id.clone(),
        event: event.into(),
        payload: serde_json::json!({"tool_use_id": call, "agent_id": call, "tool_input": {"command": command}}),
    }))
}
fn decision(reply: Response) -> serde_json::Value {
    match reply {
        Ok(Reply::HookDecision { decision: Some(d) }) => d,
        other => panic!("{other:?}"),
    }
}

/// Every slot taken, the next heavy call waits; the seat then waits for the Mac and is not stalled, and the window
/// shows its place in line. A light call never waits; a freed slot lets the waiter go.
#[test]
fn a_heavy_call_waits_for_the_mac_and_the_seat_is_not_stalled() {
    let mut f = unobserved("mac-wait", b"ready\r\n");
    hook(&mut f, "UserPromptSubmit");
    let slots = crate::machines::heavy::slots(&f.core.home);
    for n in 0..slots {
        let d = decision(mac(&mut f, "MacWait", &format!("c{n}"), "cargo test"));
        assert_eq!(d["mac"], "go", "slot {n}");
    }
    assert_eq!(
        decision(mac(&mut f, "MacWait", "light", "git status"))["mac"],
        "go"
    );
    let waits = decision(mac(&mut f, "MacWait", "next", "pnpm build"));
    assert_eq!(waits, serde_json::json!({"mac": "wait", "place": 1}));
    assert!(
        f.core.seat_facts(&f.id).waits,
        "waiting for the Mac is no stall"
    );
    let shown = f.core.snapshot_session(&f.core.entries[&f.id].meta);
    assert_eq!(shown.attention.mac_wait, Some(1));
    mac(&mut f, "MacDone", "c0", "cargo test").unwrap();
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "pnpm build"))["mac"],
        "go"
    );
    assert!(!f.core.seat_facts(&f.id).waits);
}

/// Run now is the user's: a session is refused it, as a request and as its own hook event; the owner's lets the
/// waiting call go at once, whatever the slots.
#[test]
fn an_agent_cannot_run_now() {
    let mut f = unobserved("mac-now", b"ready\r\n");
    hook(&mut f, "UserPromptSubmit");
    for n in 0..crate::machines::heavy::slots(&f.core.home) {
        mac(&mut f, "MacWait", &format!("c{n}"), "cargo build").unwrap();
    }
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "wait"
    );
    let caller = crate::grants::Caller {
        id: f.id.clone(),
        project: f.core.entries[&f.id].meta.project.clone(),
    };
    let now = Request::Session(crate::api::SessionReq::MacRunNow { id: f.id.clone() });
    assert_eq!(
        f.core.check_agent(&caller, &now).unwrap_err(),
        "operation not granted"
    );
    assert_eq!(
        mac(&mut f, "MacRunNow", "next", "").unwrap_err(),
        "unknown Mac event"
    );
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "wait"
    );
    assert!(matches!(f.core.handle(now), Ok(Reply::Ack)));
    assert_eq!(
        decision(mac(&mut f, "MacWait", "next", "cargo build"))["mac"],
        "go"
    );
}

/// A Shell seat's pid is the user's own shell: a job it stopped (Ctrl-Z, kill -STOP) is a stopped child while the
/// shell still takes input. Such a seat is never stuck, and a send to it is delivered.
#[test]
fn a_shell_seat_with_a_stopped_job_is_not_stuck_and_takes_its_send() {
    let home = scratch("shell-stopped-job");
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.to_path_buf(),
            worktree: false,
            label: String::new(),
            args: ["/bin/sh", "-c", "sleep 61 & kill -STOP $!; exec cat"]
                .map(String::from)
                .to_vec(),
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let pid = core.entries[&id].pty.as_ref().unwrap().pid();
    let signal_kids = |pid: u32, sig: libc::c_int| {
        let mut kids = [0 as libc::pid_t; 4];
        let size = std::mem::size_of_val(&kids) as libc::c_int;
        let n = unsafe { libc::proc_listchildpids(pid as i32, kids.as_mut_ptr().cast(), size) };
        for &k in kids.iter().take(n.max(0) as usize).filter(|&&k| k > 0) {
            unsafe { libc::kill(k, sig) };
        }
    };
    // Ends the stopped job also when an assert fails.
    struct End<F: Fn(u32, libc::c_int)>(u32, F);
    impl<F: Fn(u32, libc::c_int)> Drop for End<F> {
        fn drop(&mut self) {
            (self.1)(self.0, libc::SIGKILL);
        }
    }
    let _end = End(pid, signal_kids);
    // Darwin can drop a SIGSTOP that reaches a child just after its exec (holder/stopped_tests.rs): sent again.
    wait_for("the job is stopped", &mut || {
        signal_kids(pid, libc::SIGSTOP);
        crate::peer::stopped(pid)
    });
    assert!(
        !core.seat_stuck(&id),
        "a Shell seat with a stopped job read as stuck"
    );
    core.prompt_as_user(&id, "echo hi".into()).unwrap();
    wait_for("the send reaches the shell", &mut || {
        screen_of(&core, &id).contains("echo hi")
    });
    let queued = core.entries[&id]
        .meta
        .send_queue
        .iter()
        .any(|q| q.status == "queued");
    assert!(!queued, "the send stayed queued");
    drop(_end);
    end(core, launch);
}
