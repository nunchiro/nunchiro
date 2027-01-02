//! V2-1b: sessions after a core restart (reattach, restored waiting items, holders of other protocol versions).
use super::*;
use std::{
    io::{Read, Write},
    os::unix::{net::UnixListener, process::CommandExt},
    time::{Duration, Instant},
};

// Holder sockets bind under this home, so it is `ns-<tag>-<pid>-<n>` in the system temp dir (AGENTS.md storage
// exception), never the checkout's `.scratch/`, whose path may push `sun_path` past 103 bytes.
fn scratch(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("ns-ra-{name}-{}-0", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}
pub(super) fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < until, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn shell(core: &mut Sessions, home: &Path, args: &[&str]) -> Session {
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.into(),
            worktree: false,
            label: "fixture".into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let session = core.start(&launch).unwrap();
    launch.committed = true;
    session
}
fn snapshot(core: &mut Sessions, id: &str) -> Session {
    match core
        .handle(Request::Session(crate::api::SessionReq::Snapshot))
        .unwrap()
    {
        Reply::Snapshot { sessions, .. } => sessions.into_iter().find(|s| s.id == id).unwrap(),
        _ => panic!(),
    }
}
fn permission(core: &mut Sessions, id: &str, event: &str, command: &str) {
    core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: id.into(),
        event: "PermissionRequest".into(),
        payload: serde_json::json!({
            "tool_name": "Bash",
            "tool_input": {"command": command},
            "nunchiro_event_id": event,
        }),
    }))
    .unwrap();
    // As the server does while the hook process waits for its answer and a window is connected.
    core.queue.connect(queue::now_ms());
    assert!(core.queue.begin_hook(event, queue::now_ms()));
}

// Acceptance `stale_request_no_write` (spec V2-1 acceptance 6): the core crashes during request A; A is restored as
// "checking" and answering it writes nothing; A expires and request B replaces it; A's restored answer still writes
// nothing to the PTY and answers no hook (neither A's nor B's).
#[test]
fn stale_request_no_write() {
    let home = scratch("stale");
    let typed = home.join("typed");
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(
        &mut core,
        &home,
        &[
            "/bin/sh",
            "-c",
            r#"printf 'ready\n'; exec /bin/cat > "$0""#,
            typed.to_str().unwrap(),
        ],
    );
    wait("agent ready", || {
        String::from_utf8_lossy(&core.entries[&session.id].pty.as_ref().unwrap().snapshot())
            .contains("ready")
    });
    permission(&mut core, &session.id, "event-a", "echo A");
    let a = snapshot(&mut core, &session.id).pending.remove(0);
    assert!(a.actionable && !a.reconciled);
    let agent = session.pid.unwrap();
    // The core lets go (a crash after its last save keeps the same file): the holder and agent run on.
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    let back = snapshot(&mut core, &session.id);
    assert_eq!(back.state, SessionState::Running);
    assert_eq!(back.pid, Some(agent), "the same agent, reattached");
    // A is restored: still waiting (counted), marked checking (not actionable, reconciled), and not answerable.
    assert_eq!(back.pending.len(), 1);
    assert!(back.attention.waiting);
    let restored = &back.pending[0];
    assert_eq!(restored.id, a.id);
    assert!(!restored.actionable && restored.reconciled);
    for answer in [queue::Answer::AllowOnce, queue::Answer::Deny] {
        assert!(
            core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: a.id.clone(),
                answer,
                confirmed: false,
            }))
            .is_err()
        );
    }
    // A expired (its hook returned to the agent's own prompt); request B replaces it.
    permission(&mut core, &session.id, "event-b", "echo B");
    let b = snapshot(&mut core, &session.id).pending;
    assert_eq!(b.len(), 1, "B replaces A: {b:?}");
    assert_ne!(b[0].id, a.id, "B is never answered through A's id");
    assert!(b[0].text.contains("echo B"));
    for answer in [queue::Answer::AllowOnce, queue::Answer::Deny] {
        assert!(
            core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
                item: a.id.clone(),
                answer,
                confirmed: false,
            }))
            .is_err()
        );
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fs::read(&typed).unwrap(), b"", "0 PTY writes");
    assert_eq!(
        core.queue.hook_response("event-a"),
        None,
        "0 hook responses"
    );
    assert_eq!(
        core.queue.hook_response("event-b"),
        None,
        "0 hook responses"
    );
    // B itself, proved by its live hook, is answerable once.
    core.handle(Request::Approval(crate::api::ApprovalReq::Answer {
        item: b[0].id.clone(),
        answer: queue::Answer::Deny,
        confirmed: false,
    }))
    .unwrap();
    assert!(core.queue.hook_response("event-b").is_some());
    core.handle(Request::Stop).unwrap();
    assert!(!crate::peer::running_since(agent, None));
    drop(core);
    let _ = fs::remove_dir_all(home);
}

// The reattached session's scrollback and cursors carry on, and output written while no core ran is in it.
#[test]
fn reattach_keeps_scrollback_and_writes() {
    let home = scratch("ring");
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(&mut core, &home, &["/bin/cat"]);
    core.handle(Request::Chat(crate::api::ChatReq::SendText {
        id: session.id.clone(),
        text: "before\r".into(),
        composer: false,
        unheard: false,
        seen: vec![],
    }))
    .unwrap();
    let text = |core: &Sessions| -> String {
        String::from_utf8_lossy(&core.entries[&session.id].pty.as_ref().unwrap().snapshot()).into()
    };
    // The terminal's echo and cat's own line.
    wait("before echoed", || {
        text(&core).matches("before").count() == 2
    });
    let end = core.entries[&session.id].pty.as_ref().unwrap().end();
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert!(text(&core).contains("before"), "{}", text(&core));
    assert_eq!(
        core.entries[&session.id].pty.as_ref().unwrap().end(),
        end,
        "same cursor"
    );
    core.handle(Request::Chat(crate::api::ChatReq::SendText {
        id: session.id.clone(),
        text: "after\r".into(),
        composer: false,
        unheard: false,
        seen: vec![],
    }))
    .unwrap();
    wait("after echoed", || text(&core).contains("after"));
    core.handle(Request::Session(crate::api::SessionReq::Close {
        id: session.id.clone(),
    }))
    .unwrap();
    // Closed: its token hash is gone (revoked) and its agent ended.
    assert!(
        !fs::read_to_string(home.join("sessions.json"))
            .unwrap()
            .contains("token_sha256")
    );
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// The delivery record: a core restart with 4 running sessions writes 4 before and 4 back; a first start, with none
/// running before, writes no restart row.
#[test]
fn a_restart_with_four_sessions_records_four_before_and_four_after() {
    let home = scratch("record");
    let mut core = Sessions::open(&home).unwrap();
    assert!(
        crate::record::read(&home).restarts.is_empty(),
        "a first start is no restart"
    );
    for _ in 0..4 {
        shell(&mut core, &home, &["/bin/cat"]);
    }
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    let restarts = crate::record::read(&home).restarts;
    assert_eq!(restarts.len(), 1, "{restarts:?}");
    assert_eq!((restarts[0].before, restarts[0].after), (4, 4));
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

fn restarts(home: &Path) -> Vec<(usize, usize)> {
    crate::record::read(home)
        .restarts
        .iter()
        .map(|r| (r.before, r.after))
        .collect()
}
/// The delivery record: a session whose agent ended while the core ran was not running when the core went down.
#[test]
fn a_session_that_ended_earlier_is_not_counted_at_the_restart() {
    let home = scratch("record-ended");
    let mut core = Sessions::open(&home).unwrap();
    let ids: Vec<String> = (0..4)
        .map(|_| shell(&mut core, &home, &["/bin/cat"]).id)
        .collect();
    let pid = core.entries[&ids[0]].meta.pid.unwrap();
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    wait("the agent's end seen", || {
        core.tick().unwrap();
        core.entries[&ids[0]].meta.state != SessionState::Running
    });
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(restarts(&home), vec![(3, 3)]);
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}
/// The delivery record: a session lost at one restart is not lost again at the next. The core that lost it ended
/// before any save (a kill -9), so sessions.json still names it running.
#[test]
fn a_session_lost_once_is_not_counted_again() {
    let home = scratch("record-lost");
    let mut core = Sessions::open(&home).unwrap();
    let ids: Vec<String> = (0..4)
        .map(|_| shell(&mut core, &home, &["/bin/cat"]).id)
        .collect();
    core.leave().unwrap();
    drop(core);
    // Its holder ended while no core ran (as `a_holder_gone_while_no_core_ran_is_not_running` makes it).
    let mut store: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("sessions.json")).unwrap()).unwrap();
    let socket = store["live"][&ids[0]]["holder"]["socket"]
        .as_str()
        .unwrap()
        .to_string();
    fs::remove_file(socket).unwrap();
    let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let started = crate::peer::started(pid).unwrap_or(1);
    gone.wait().unwrap();
    store["live"][&ids[0]]["holder"]["pid"] = pid.into();
    store["live"][&ids[0]]["holder"]["started"] = started.into();
    let crashed = serde_json::to_vec(&store).unwrap();
    fs::write(home.join("sessions.json"), &crashed).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(restarts(&home), vec![(4, 3)]);
    core.leave().unwrap();
    drop(core);
    fs::write(home.join("sessions.json"), &crashed).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(restarts(&home), vec![(4, 3), (3, 3)]);
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// Ticket 512 (505 review): where this run's output starts survives a core restart, so a resumed session's card
/// never reads the earlier run's end mark from its seed. The seed here is a stand-in: `run_start` set as a resume's
/// seed length sets it.
#[test]
fn reattach_keeps_run_start() {
    let home = scratch("runstart");
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(&mut core, &home, &["/bin/cat"]);
    let seed = 7;
    core.entries
        .get_mut(&session.id)
        .unwrap()
        .pty
        .as_mut()
        .unwrap()
        .set_run_start(seed);
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(
        core.entries[&session.id].pty.as_ref().unwrap().run_start(),
        seed
    );
    // A reattached session stores it again for the next restart.
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(
        core.entries[&session.id].pty.as_ref().unwrap().run_start(),
        seed
    );
    core.handle(Request::Session(crate::api::SessionReq::Close {
        id: session.id.clone(),
    }))
    .unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A session past its start is still past it after a core restart, and after the next one: a start dialog's rows on
/// its screen (a transcript view the restart found standing) make no card. One still at its start stays there.
#[test]
fn reattach_keeps_a_start_that_is_over() {
    let home = scratch("pastart");
    let mut core = Sessions::open(&home).unwrap();
    let past = shell(&mut core, &home, &["/bin/cat"]);
    let fresh = shell(&mut core, &home, &["/bin/cat"]);
    core.entries[&past.id].observer.screen.mark_started();
    for _ in 0..2 {
        core.leave().unwrap();
        drop(core);
        core = Sessions::open(&home).unwrap();
        assert!(core.entries[&past.id].pty.is_some(), "reattached");
        assert!(core.entries[&past.id].observer.screen.started());
        assert!(!core.entries[&fresh.id].observer.screen.started());
    }
    for id in [past.id, fresh.id] {
        core.handle(Request::Session(crate::api::SessionReq::Close { id }))
            .unwrap();
    }
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A holder of another protocol: it answers only the frozen hello (with `version`) and `stop`, which it records and
/// answers by ending `agent`.
pub(super) struct Fake {
    stops: std::sync::mpsc::Receiver<Vec<u8>>,
}
fn fake_holder(socket: &Path, version: u16, agent: u32) -> Fake {
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, stops) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut hello = crate::holder::frame::hello();
            hello[8..10].copy_from_slice(&version.to_be_bytes());
            let _ = stream.write_all(&hello);
            // A core that read the hello and left already makes this fail (EINVAL): the reads below then end.
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut got = vec![];
            let mut buf = [0; 64];
            while let Ok(n) = stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend(&buf[..n]);
                if got.len() >= 12 + 5 && got[12..17] == [0, 0, 0, 1, crate::holder::frame::STOP] {
                    unsafe { libc::killpg(agent as i32, libc::SIGKILL) };
                    let _ = crate::holder::frame::write_frame(
                        &mut stream,
                        crate::holder::frame::OK,
                        &[],
                    );
                    break;
                }
            }
            let _ = tx.send(got);
        }
    });
    Fake { stops }
}
/// A data folder whose sessions.json names a running shell session held by a holder of protocol `version` at
/// `holders/old.sock` (this test process stands in for the holder process).
pub(super) fn recorded(name: &str, version: u16) -> (PathBuf, std::process::Child, Fake, String) {
    let home = scratch(name);
    let mut agent = std::process::Command::new("/bin/sleep");
    agent.arg("300").process_group(0);
    let agent = agent.spawn().unwrap();
    let started = crate::peer::started(agent.id()).unwrap();
    fs::create_dir_all(home.join("holders")).unwrap();
    let socket = home.join("holders/old.sock");
    let fake = fake_holder(&socket, version, agent.id());
    let id = store::new_id().unwrap();
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id": id, "kind": "shell", "project": home, "cwd": home, "label": "old", "state": "running",
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": agent.id(),
    }))
    .unwrap();
    row.state = SessionState::Running;
    let me = std::process::id();
    let live = store::Live {
        remote_name: None,
        user_mode: None,
        token_sha256: store::token_sha256("agent-token"),
        holder: Some(crate::holder::Record {
            socket,
            protocol: version,
            pid: me,
            started: crate::peer::started(me).unwrap(),
        }),
        agent_started: Some(started),
        run_start: 0,
        launch_args: None,
        past_start: false,
        agent_pid: None,
        proc_id: None,
        hook_hold_ms: None,
    };
    store::save(&home, vec![row], BTreeMap::from([(id.clone(), live)])).unwrap();
    (home, agent, fake, id)
}

// Acceptance `older_holder_status_line` (spec V2-1 acceptance 4): the agent keeps running, the session shows the
// restart line, the agent's token still works; Restart session (close, then start) stops it through the frozen stop.
#[test]
fn older_holder_status_line() {
    let (home, mut agent, fake, id) = recorded("older", 1);
    let mut core = Sessions::open(&home).unwrap();
    let s = snapshot(&mut core, &id);
    assert_eq!(s.state, SessionState::Running);
    assert_eq!(s.pid, Some(agent.id()));
    assert_eq!(s.holder_status, Some(HolderStatus::NeedsRestart));
    // Not attached: the core read the hello and sent nothing back.
    assert_eq!(
        fake.stops.recv_timeout(Duration::from_secs(5)).unwrap(),
        Vec::<u8>::new()
    );
    core.tick().unwrap();
    assert!(
        crate::peer::running_since(agent.id(), None),
        "nothing ends the agent on its own"
    );
    assert_eq!(snapshot(&mut core, &id).state, SessionState::Running);
    assert_eq!(
        core.agent_caller("agent-token").unwrap().id,
        id,
        "its token, by hash"
    );
    assert!(core.agent_caller("another-token").is_err());
    core.handle(Request::Session(crate::api::SessionReq::Close {
        id: id.clone(),
    }))
    .unwrap();
    let stop = fake.stops.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(&stop[12..17], &[0, 0, 0, 1, crate::holder::frame::STOP]);
    let _ = agent.wait();
    assert!(
        core.agent_caller("agent-token").is_err(),
        "revoked on close"
    );
    drop(core);
    let _ = fs::remove_dir_all(home);
}

// Acceptance `newer_holder_not_attached` (spec V2-1 acceptance 4): not attached, "Update Nunchiro", agent untouched.
#[test]
fn newer_holder_not_attached() {
    let (home, mut agent, fake, id) = recorded("newer", crate::holder::frame::PROTOCOL + 1);
    let mut core = Sessions::open(&home).unwrap();
    let s = snapshot(&mut core, &id);
    assert_eq!(s.state, SessionState::Running);
    assert_eq!(s.holder_status, Some(HolderStatus::UpdateNunchiro));
    assert_eq!(
        fake.stops.recv_timeout(Duration::from_secs(5)).unwrap(),
        Vec::<u8>::new(),
        "no byte sent"
    );
    for _ in 0..3 {
        core.tick().unwrap();
    }
    assert!(
        crate::peer::running_since(agent.id(), None),
        "nothing ends the agent on its own"
    );
    // A newer core will attach it: the record is kept.
    assert!(
        fs::read_to_string(home.join("sessions.json"))
            .unwrap()
            .contains("old.sock")
    );
    drop(core);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

// Acceptance `unknown_holder_not_adopted` (spec V2-1 data rules): the data folder lost its sessions.json while a holder
// lives; the new core lists no session for it and leaves the holder and its agent running.
#[test]
fn unknown_holder_not_adopted() {
    let home = scratch("unknown");
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(&mut core, &home, &["/bin/cat"]);
    let agent = session.pid.unwrap();
    let socket = core.entries[&session.id]
        .pty
        .as_ref()
        .unwrap()
        .holder()
        .socket
        .clone();
    core.leave().unwrap();
    drop(core);
    fs::remove_file(home.join("sessions.json")).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    match core
        .handle(Request::Session(crate::api::SessionReq::Snapshot))
        .unwrap()
    {
        Reply::Snapshot { sessions, .. } => assert!(sessions.is_empty(), "{sessions:?}"),
        _ => panic!(),
    }
    assert!(socket.exists(), "its socket stays");
    assert!(crate::peer::running_since(agent, None), "its agent runs on");
    // A full quit still finds it by socket scan and ends it.
    core.handle(Request::Stop).unwrap();
    wait("unknown holder's agent ends", || {
        !crate::peer::running_since(agent, None)
    });
    drop(core);
    let _ = fs::remove_dir_all(home);
}

// Spec V2-1: a holder that died took its agent; the session is never left running.
#[test]
fn a_holder_gone_while_no_core_ran_is_not_running() {
    let (home, mut agent, _fake, id) = recorded("gone", crate::holder::frame::PROTOCOL);
    // The recorded socket answers as another process would: nothing listens there now.
    fs::remove_file(home.join("holders/old.sock")).unwrap();
    let mut store: serde_json::Value =
        serde_json::from_slice(&fs::read(home.join("sessions.json")).unwrap()).unwrap();
    // The recorded holder is a process that has ended.
    let mut gone = std::process::Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    let started = crate::peer::started(pid).unwrap_or(1);
    gone.wait().unwrap();
    store["live"][&id]["holder"]["pid"] = pid.into();
    store["live"][&id]["holder"]["started"] = started.into();
    fs::write(
        home.join("sessions.json"),
        serde_json::to_vec(&store).unwrap(),
    )
    .unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let s = snapshot(&mut core, &id);
    assert_ne!(s.state, SessionState::Running);
    // Its agent (the recorded process, same start time) was ended as its holder would have.
    assert!(agent.try_wait().unwrap().is_some() || !crate::peer::running_since(agent.id(), None));
    let _ = agent.wait();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

// V1A-79: a core reopened right after `leave()` finds the holder's core flag still set for a moment (the holder frees
// it when it notices the closed link); the open waits that out instead of leaving the session stale for 5 s, and the
// same agent is reattached, never a second one.
#[test]
fn reopen_right_after_leave_attaches_without_waiting() {
    let home = scratch("reopen");
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(&mut core, &home, &["/bin/cat"]);
    let agent = session.pid.unwrap();
    core.leave().unwrap();
    drop(core);
    let began = Instant::now();
    let mut core = Sessions::open(&home).unwrap();
    let entry = &core.entries[&session.id];
    assert!(
        entry.pty.is_some() && entry.stale.is_none(),
        "stale after {:?}",
        began.elapsed()
    );
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(entry.pty.as_ref().unwrap().pid(), agent, "the same agent");
    assert!(crate::peer::running_since(
        agent,
        entry.pty.as_ref().unwrap().agent_started()
    ));
    core.handle(Request::Stop).unwrap();
    wait("the agent ends", || {
        !crate::peer::running_since(agent, None)
    });
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A holder at `socket` that refuses every attach as a holder with a core does, counting the connections.
fn refusing_holder(socket: &Path) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = stream.write_all(&crate::holder::frame::hello());
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut hello = [0; 12];
            if stream.read_exact(&mut hello).is_ok()
                && crate::holder::frame::read_frame(&mut stream).is_ok()
            {
                let _ = crate::holder::frame::write_frame(
                    &mut stream,
                    crate::holder::frame::ERR,
                    b"holder already has its core",
                );
            }
        }
    });
    count
}

// V1A-79 (threat 2): `open` tries a refusing holder 5 times; the registry's refresh then tries once per STALE_RETRY and
// returns at once (it runs under the registry lock).
#[test]
fn refresh_attach_stays_single_shot() {
    let (home, mut agent, _unused, id) = recorded("single", crate::holder::frame::PROTOCOL);
    let count = refusing_holder(&home.join("holders/old.sock"));
    let tries = || count.load(std::sync::atomic::Ordering::SeqCst);
    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(tries(), 5, "open retries");
    assert!(core.entries[&id].pty.is_none() && core.entries[&id].stale.is_some());
    // Not yet due: nothing is tried.
    core.tick().unwrap();
    assert_eq!(tries(), 5);
    core.entries
        .get_mut(&id)
        .unwrap()
        .stale
        .as_mut()
        .unwrap()
        .retry = Instant::now();
    let began = Instant::now();
    core.tick().unwrap();
    assert_eq!(tries(), 6, "one attempt per due retry");
    assert!(
        began.elapsed() < Duration::from_millis(200),
        "{:?}",
        began.elapsed()
    );
    drop(core);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

// V1A-79 / V1A-72 / V1A-68: a Close the silent holder refuses leaves the closed-view list and the session's view alone;
// once the holder's agent is gone (as when a stopped holder runs again and stops it), the same Close succeeds and the
// session is the newest closed view. The holder here is unit-test scale: a socket that answers hello and refuses
// attach, never the stop; the real SIGSTOPped holder is `a_refused_close_of_a_shell_leaves_its_scrollback_alone`.
#[test]
fn refused_close_leaves_closed_views_untouched() {
    let (home, mut agent, _unused, id) = recorded("refused", crate::holder::frame::PROTOCOL);
    let _count = refusing_holder(&home.join("holders/old.sock"));
    // A closed shell's view already held, and this session's own saved scrollback.
    let other = "other-closed";
    let mut core = Sessions::open(&home).unwrap();
    assert!(core.entries[&id].stale.is_some());
    core.entries.get_mut(&id).unwrap().saved =
        Some(crate::pty::Saved::new(b"kept".to_vec())).into();
    core.close_hold.closed_views.push_back(other.into());
    let views = |core: &Sessions| {
        core.close_hold
            .closed_views
            .iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    let saved = |core: &Sessions| {
        core.entries[&id]
            .saved
            .get()
            .map(|view| view.as_ref().map(|s| s.bytes()))
    };
    let (before_views, before_saved) = (views(&core), saved(&core));
    assert!(
        core.close(&id, false, false).is_err(),
        "a silent holder's Close was taken"
    );
    assert_eq!(views(&core), before_views);
    assert_eq!(saved(&core), before_saved);
    assert_eq!(core.entries[&id].meta.state, SessionState::Running);
    assert!(crate::peer::running_since(agent.id(), None));
    let _ = agent.kill();
    let _ = agent.wait();
    core.close(&id, false, false).unwrap();
    assert_eq!(views(&core), [other.to_string(), id.clone()]);
    assert_eq!(saved(&core), Some(Some(b"kept".to_vec())));
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// Ticket 286 S2: a restarted core over a session whose agent quit (its wrapper wrote the ended marker) and whose
/// holder is not attached. No refresh reads the marker for it, so `agent_caller` must, from the first request.
fn restarted_caller(name: &str, marker: impl FnOnce(&Path)) -> Result<String, String> {
    let (home, mut agent, fake, id) = recorded(name, 1);
    marker(&ended_marker(&home, &id));
    let mut core = Sessions::open(&home).unwrap();
    let caller = core.agent_caller("agent-token").map(|c| c.id);
    core.handle(Request::Session(crate::api::SessionReq::Close {
        id: id.clone(),
    }))
    .unwrap();
    fake.stops.recv_timeout(Duration::from_secs(5)).unwrap();
    let _ = agent.wait();
    drop(core);
    let _ = fs::remove_dir_all(home);
    caller.map(|caller| {
        assert_eq!(caller, id, "its own session");
        caller
    })
}

#[test]
fn agent_caller_refuses_ended_token_after_restart() {
    let refused = restarted_caller("ended-tok", |m| fs::write(m, "seen 0\n").unwrap()).unwrap_err();
    assert!(refused.contains("unauthorized"), "{refused}");
}

#[test]
fn agent_caller_accepts_live_token_after_restart() {
    assert!(
        restarted_caller("live-tok", |_| {}).is_ok(),
        "a live agent keeps its token"
    );
}

/// Fail closed: a marker whose state cannot be read (here a symlink loop) refuses the token.
#[test]
fn agent_caller_refuses_unreadable_marker() {
    let refused =
        restarted_caller("loop-tok", |m| std::os::unix::fs::symlink(m, m).unwrap()).unwrap_err();
    assert!(refused.contains("unauthorized"), "{refused}");
}

/// Ticket 286 S3, review round: a parent whose holder is not attached never gets the ended latch from `refresh`, so the
/// side-chat start reads the marker too.
#[test]
fn side_chat_refused_for_unattached_ended_parent() {
    super::tests::fake_agents(); // never the user's own `claude`
    let (home, mut agent, fake, id) = recorded("side-unatt", 1);
    fs::write(ended_marker(&home, &id), "seen 0\n").unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Claude,
            project: home.clone(),
            worktree: false,
            label: "side".into(),
            args: vec![
                "--permission-mode".into(),
                "plan".into(),
                SIDE_CHAT_ARG.into(),
                id.clone(),
            ],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let started = core.start(&launch).map(|s| s.id);
    if let Ok(side) = &started {
        core.handle(Request::Session(crate::api::SessionReq::Close {
            id: side.clone(),
        }))
        .unwrap();
    }
    core.handle(Request::Session(crate::api::SessionReq::Close { id }))
        .unwrap();
    fake.stops.recv_timeout(Duration::from_secs(5)).unwrap();
    let _ = agent.wait();
    drop(core);
    let _ = fs::remove_dir_all(home);
    let refused = started.unwrap_err();
    assert!(refused.contains("parent is not running"), "{refused}");
}

/// Ticket 1002 lane 1 (Fable round 3 review M1): a Home seat from before the lock that came back running is ended at
/// core start, its conversation resumable, and the next start of it is locked.
#[test]
fn a_pre_lock_home_seat_is_ended_at_start_and_resumes_locked() {
    use std::os::unix::fs::PermissionsExt;
    let home = scratch("prelock");
    let claude = home.join("fake-claude");
    fs::write(
        &claude,
        "#!/bin/sh\n[ \"$1\" = --version ] && { echo '2.1.310 (Claude Code)'; exit 0; }\nexec cat\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let check = crate::approval::command_check(
        &home,
        AgentKind::Claude,
        claude.display().to_string(),
        vec![],
        vec![],
    )
    .unwrap();
    crate::approval::command_grant(&home, AgentKind::Claude, check.hash.as_deref().unwrap())
        .unwrap();
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat_dir = crate::team::Team::open(&home).home();
    let start = |resume: Option<String>| StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: seat_dir.clone(),
        worktree: false,
        label: "Chief".into(),
        args: vec![],
        model: None,
        effort: None,
        resume,
        permission_mode: None,
    };
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core.launch(start(None)).owner_start().prepare().unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    drop(launch);
    // The record as a core from before the lock left it, its agent still running.
    let meta = &mut core.entries.get_mut(&id).unwrap().meta;
    (meta.home_lock, meta.home_mode) = (false, None);
    let conversation = meta.agent_session_id.clone().unwrap();
    core.save().unwrap();
    core.leave().unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    let back = snapshot(&mut core, &id);
    assert_eq!(back.state, SessionState::Resumable, "ended, not reattached");
    assert!(core.entries[&id].pty.is_none());
    let resumed = core
        .launch(start(Some(conversation)))
        .owner_start()
        .prepare()
        .unwrap();
    assert!(crate::home_lock::locked(&resumed.permission));
    drop(resumed);
    let _ = core.handle(Request::Stop);
    let _ = fs::remove_dir_all(home);
}

/// Ticket 1002 lane 1 (Fable round 4 review M1-r4): a pre-lock Home Claude seat whose holder refuses every attach (as a
/// slow or busy one does at `open`) is not left for `refresh` to attach later: its recorded agent ends at core start and
/// the row is not Running.
#[test]
fn a_pre_lock_home_seat_behind_a_refusing_holder_ends_at_start() {
    let home = scratch("prelock-stale");
    fs::create_dir_all(home.join("team/home")).unwrap();
    let seat = crate::team::Team::open(&home).home();
    let mut agent = std::process::Command::new("/bin/sleep");
    agent.arg("300").process_group(0);
    let mut agent = agent.spawn().unwrap();
    let started = crate::peer::started(agent.id()).unwrap();
    fs::create_dir_all(home.join("holders")).unwrap();
    let socket = home.join("holders/old.sock");
    let _count = refusing_holder(&socket);
    let id = store::new_id().unwrap();
    // A record from before the lock: no `home_lock`, no `home_mode`.
    let row: Session = serde_json::from_value(serde_json::json!({
        "id": id, "kind": "claude", "project": seat, "cwd": seat, "label": "Chief", "state": "running",
        "agent_session_id": "c0ffee00-0000-4000-8000-000000000001", "agent_version": null, "untested": false,
        "pid": agent.id(),
    }))
    .unwrap();
    let me = std::process::id();
    let live = store::Live {
        remote_name: None,
        user_mode: None,
        token_sha256: store::token_sha256("agent-token"),
        holder: Some(crate::holder::Record {
            socket,
            protocol: crate::holder::frame::PROTOCOL,
            pid: me,
            started: crate::peer::started(me).unwrap(),
        }),
        agent_started: Some(started),
        run_start: 0,
        launch_args: None,
        past_start: false,
        agent_pid: None,
        proc_id: None,
        hook_hold_ms: None,
    };
    store::save(&home, vec![row], BTreeMap::from([(id.clone(), live)])).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    assert!(core.entries[&id].pty.is_none() && core.entries[&id].stale.is_none());
    assert_ne!(core.entries[&id].meta.state, SessionState::Running);
    wait("the pre-lock agent ends", || {
        !crate::peer::running_since(agent.id(), Some(started))
    });
    // A later refresh finds nothing to attach.
    core.tick().unwrap();
    assert_ne!(snapshot(&mut core, &id).state, SessionState::Running);
    drop(core);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

// VC1: a canary turn a stopped core left comes back as a live row with no thread to close it. The next core's open
// closes it before the canary cleans its folder, and the gone folder files no project in the tree.
#[test]
fn a_canary_turn_left_by_a_stopped_core_is_closed_at_open() {
    let home = scratch("canary");
    let dir = home.join("canary").join("turn-claude-left");
    fs::create_dir_all(&dir).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let session = shell(&mut core, &dir, &["/bin/sh", "-c", "exec /bin/cat"]);
    core.leave().unwrap();
    drop(core);
    fs::remove_dir_all(&dir).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let back = snapshot(&mut core, &session.id);
    assert_ne!(back.state, SessionState::Running, "closed at open");
    let added = &core.tree.as_ref().unwrap().added;
    assert!(added.is_empty(), "no project filed: {added:?}");
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// ORCH-2 U4 (K8), MF-3: the startup pause runs inside `Sessions::open`, before any event is observed. A scheduled
/// run whose row was saved running and did not come back (read `exited`: no conversation to resume), or whose row is
/// gone, enters its pause; a run whose session closed before the restart does not. The first tick after the start
/// (`observe_events`, a first state of `exited`) neither lifts the pause nor marks the run failed first.
#[test]
fn policy_mf3_startup_pauses_lost_scheduled_runs_before_any_event() {
    let home = scratch("mf3");
    // A row saved running names its pid (a gone one here: nothing comes back).
    let row = |id: &str, state: &str| -> Session {
        let pid = (state == "running").then_some(999_999);
        serde_json::from_value(serde_json::json!({
            "id": id, "kind": "claude", "project": home, "cwd": home, "label": "run", "state": state,
            "agent_session_id": null, "agent_version": null, "untested": false, "pid": pid,
        }))
        .unwrap()
    };
    let (crashed, closed) = (store::new_id().unwrap(), store::new_id().unwrap());
    let live = store::Live {
        remote_name: None,
        user_mode: None,
        token_sha256: store::token_sha256("t"),
        holder: None,
        agent_started: None,
        run_start: 0,
        launch_args: None,
        past_start: false,
        agent_pid: None,
        proc_id: None,
        hook_hold_ms: None,
    };
    store::save(
        &home,
        vec![row(&crashed, "running"), row(&closed, "closed")],
        BTreeMap::from([(crashed.clone(), live)]),
    )
    .unwrap();
    let mut all = crate::schedule::Schedules::load(&home);
    let known = std::collections::BTreeSet::from([home.to_string_lossy().into_owned()]);
    let mut ids = vec![];
    for session in [crashed.as_str(), "gone-session", closed.as_str()] {
        let run = crate::schedule::Run {
            kind: AgentKind::Claude,
            project: home.clone(),
            label: session.into(),
            model: None,
            effort: None,
            task: None,
            teammate: None,
            level: None,
        };
        let e = all
            .add(run, "09:00".into(), true, None, &known, 0, &|_| 0)
            .unwrap();
        let last = crate::schedule::Last {
            session: Some(session.into()),
            at: 1,
            result: None,
            reason: None,
        };
        all.record(&e, last);
        ids.push(e.id);
    }
    let mut core = Sessions::open(&home).unwrap();
    let paused = |core: &Sessions| -> Vec<bool> {
        let list = core.schedules.list().unwrap();
        ids.iter()
            .map(|id| {
                list.iter()
                    .find(|e| e.id == *id)
                    .unwrap()
                    .pause_for_unknown
                    .is_some()
            })
            .collect()
    };
    assert_eq!(paused(&core), vec![true, true, false]);
    core.tick().unwrap();
    assert_eq!(
        paused(&core),
        vec![true, true, false],
        "a first state is no receipt"
    );
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// HOLD-CAP-01 R1 MF1: a Codex session started by an older core keeps `timeout=1810` for its whole life. When a newer
/// core reattaches it from a `sessions.json` `Live` record without `hook_hold_ms`, the core must clamp its hook hold
/// to `LEGACY_HOLD_MS` (30 min) so the core ends the hold and the hook denies before Codex's 1,810 s timeout lets an
/// unanswered outward call run. A session started by this build persists `HOLD_MS` (12 h) across a core restart.
#[test]
fn reattached_legacy_codex_session_caps_hook_hold_at_thirty_minutes() {
    let home = scratch("lhold");
    let id = store::new_id().unwrap();
    let mut agent = std::process::Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let started = crate::peer::started(agent.id()).unwrap();
    fs::create_dir_all(home.join("holders")).unwrap();
    let socket = home.join("holders/old.sock");
    let fake = fake_holder(&socket, crate::holder::frame::PROTOCOL, agent.id());
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id": id, "kind": "codex", "project": home, "cwd": home, "label": "old-codex", "state": "running",
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": agent.id(),
    }))
    .unwrap();
    row.state = SessionState::Running;
    let me = std::process::id();
    // Simulate a pre-HOLD-CAP-01 `sessions.json` whose `Live` JSON has no `hook_hold_ms` field.
    let raw_live: store::Live = serde_json::from_value(serde_json::json!({
        "token_sha256": store::token_sha256("agent-token"),
        "holder": {
            "socket": socket,
            "protocol": crate::holder::frame::PROTOCOL,
            "pid": me,
            "started": crate::peer::started(me).unwrap(),
        },
        "agent_started": started,
        "run_start": 0,
        "launch_args": null,
        "past_start": false,
    }))
    .unwrap();
    assert_eq!(raw_live.hook_hold_ms, None);
    store::save(&home, vec![row], BTreeMap::from([(id.clone(), raw_live)])).unwrap();

    let mut core = Sessions::open(&home).unwrap();
    assert_eq!(core.queue.hold_cap(&id), queue::LEGACY_HOLD_MS);
    let t0 = 10_000;
    let ask = serde_json::json!({
        "tool_name": "Bash",
        "tool_use_id": "tu-legacy",
        "tool_input": {"command": "npm publish"},
        "nunchiro_event_id": "ev-legacy"
    });
    core.queue
        .observe(&id, "PermissionRequest", &ask, "hook", t0)
        .unwrap();
    core.queue.connect(t0);
    assert!(core.queue.begin_hook("ev-legacy", t0));
    assert!(core.queue.hold_hook_for(Some(&id), "ev-legacy", t0));
    // Still held right before 30 min, ended at exactly 30 min (10 s before Codex's 1,810 s timeout).
    let before = t0 + queue::LEGACY_HOLD_MS - 1;
    core.queue.connect(before - 1_000);
    assert!(core.queue.hook_waits("ev-legacy", before));
    let at_legacy_cap = t0 + queue::LEGACY_HOLD_MS;
    core.queue.connect(at_legacy_cap - 1_000);
    assert!(
        !core.queue.hook_waits("ev-legacy", at_legacy_cap),
        "reattached legacy Codex session must not hold past 30 minutes"
    );

    // A fresh session started by this build gets HOLD_MS (12 h) and keeps it across core restart.
    let fresh = shell(&mut core, &home, &["/bin/sh", "-c", "exec /bin/cat"]);
    assert_eq!(core.queue.hold_cap(&fresh.id), queue::HOLD_MS);
    core.leave().unwrap();
    drop(core);
    let mut core2 = Sessions::open(&home).unwrap();
    assert_eq!(core2.queue.hold_cap(&fresh.id), queue::HOLD_MS);
    assert_eq!(core2.queue.hold_cap(&id), queue::LEGACY_HOLD_MS);
    let _ = core2.handle(Request::Stop);
    drop(core2);
    drop(fake);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}

/// What a core does that hands its sessions to the next one while a request still waited on its lock: the caller of
/// that request is looked up after the terminals are gone.
fn wind_down(core: &mut Sessions) {
    core.leave().unwrap();
    core.live_leaders(None)
        .expect("the caller is still looked up");
}
/// As the wind-down of a core before this repair left it in queue.json.
fn false_mark(core: &mut Sessions, id: &str) {
    core.queue.close(id, true).unwrap();
}
fn failed(core: &Sessions, id: &str) -> bool {
    core.queue.attention(id).failed
}
/// As a start leaves a session whose holder was busy: the agent runs, the next try to attach is a minute away.
pub(super) fn unattach(core: &mut Sessions, id: &str) {
    let entry = core.entries.get_mut(id).unwrap();
    let pty = entry.pty.take().unwrap();
    entry.stale = Some(Stale {
        record: pty.holder().clone(),
        pid: pty.pid(),
        started: pty.agent_started(),
        run_start: 0,
        retry: Instant::now() + Duration::from_secs(60),
        busy: 0,
    });
    pty.leave();
}

/// A replaced core marks none of the sessions it hands over: not failed, their turn goes on, a side chat stays open,
/// and a seat with no turn yet gets no start strike on its task.
#[test]
fn a_request_in_the_wind_down_marks_no_session_failed() {
    let home = scratch("wind-down");
    let mut core = Sessions::open(&home).unwrap();
    let ids: Vec<String> = (0..3)
        .map(|_| shell(&mut core, &home, &["/bin/cat"]).id)
        .collect();
    let (busy, fresh, side) = (&ids[0], &ids[1], &ids[2]);
    core.queue.acp_turn(busy, true).unwrap();
    let meta = &mut core.entries.get_mut(side).unwrap().meta;
    (meta.side_chat, meta.side_parent) = (true, Some(busy.clone()));
    let ledger = crate::ledger::Ledger::open(&home);
    let task = ledger.make(&home, None, "Port", &[], false, 1).unwrap().0;
    ledger
        .seat_on(&task.id, fresh, "w1", None, 1, &|_| true)
        .unwrap();
    wind_down(&mut core);
    for id in &ids {
        assert!(!failed(&core, id), "marked failed in the wind-down");
        assert_eq!(core.entries[id].meta.state, SessionState::Running);
    }
    let strikes = ledger.standing(fresh).unwrap().unwrap().watch.breaker;
    assert_eq!(strikes, 0, "a start strike for a seat that runs on");
    assert!(core.refresh().is_err(), "a late request is refused");
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    for id in &ids {
        let s = snapshot(&mut core, id);
        assert_eq!(s.listed_state(), SessionState::Running);
        assert!(!s.attention.failed && s.problem.is_none());
    }
    assert!(core.queue.attention(busy).working, "its turn goes on");
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A session that really failed says so after the core is replaced, whether it ended before or while no core ran.
#[test]
fn a_session_that_failed_around_a_swap_still_says_so() {
    let home = scratch("swap-real");
    let mut core = Sessions::open(&home).unwrap();
    let before = shell(&mut core, &home, &["/bin/cat"]);
    let during = shell(&mut core, &home, &["/bin/cat"]);
    for id in [&before.id, &during.id] {
        // A shell gets no card for its exit code.
        core.entries.get_mut(id).unwrap().meta.kind = AgentKind::Claude;
    }
    let end = |s: &Session| unsafe { libc::kill(s.pid.unwrap() as i32, libc::SIGKILL) };
    let ended = |core: &mut Sessions, id: &str| {
        wait("its end seen", || {
            core.tick().unwrap();
            core.entries[id].meta.state != SessionState::Running
        });
    };
    end(&before);
    ended(&mut core, &before.id);
    assert!(core.entries[&before.id].meta.problem.is_some());
    wind_down(&mut core);
    end(&during);
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    ended(&mut core, &during.id);
    for id in [&before.id, &during.id] {
        assert!(snapshot(&mut core, id).problem.is_some(), "its card");
    }
    // A core that serves on still marks a session whose terminal is gone.
    let lost = shell(&mut core, &home, &["/bin/cat"]);
    core.entries.get_mut(&lost.id).unwrap().pty = None;
    core.refresh().unwrap();
    assert!(failed(&core, &lost.id));
    assert_eq!(core.entries[&lost.id].meta.state, SessionState::Failed);
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A mark an older core stored in its wind-down goes at the start of the next one, or when a holder that was busy then
/// is attached.
#[test]
fn a_stored_false_mark_goes_once_the_program_is_seen_to_run() {
    let home = scratch("false-mark");
    let mut core = Sessions::open(&home).unwrap();
    let id = shell(&mut core, &home, &["/bin/cat"]).id;
    core.leave().unwrap();
    false_mark(&mut core, &id);
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    assert!(!failed(&core, &id), "at the start");
    assert_eq!(
        snapshot(&mut core, &id).listed_state(),
        SessionState::Running
    );
    false_mark(&mut core, &id);
    unattach(&mut core, &id);
    core.tick().unwrap();
    assert!(failed(&core, &id), "not attached: not certain");
    wait("attached", || {
        if let Some(stale) = core.entries.get_mut(&id).unwrap().stale.as_mut() {
            stale.retry = Instant::now();
        }
        core.tick().unwrap();
        core.entries[&id].pty.is_some()
    });
    assert!(!failed(&core, &id), "once attached");
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A stored mark with a real failure behind it stays: the agent ended in its shell, or its card says why it ended.
#[test]
fn a_stored_real_mark_stays_after_a_start() {
    let home = scratch("real-mark");
    let mut core = Sessions::open(&home).unwrap();
    let ids: Vec<String> = (0..2)
        .map(|_| shell(&mut core, &home, &["/bin/cat"]).id)
        .collect();
    for id in &ids {
        core.entries.get_mut(id).unwrap().meta.kind = AgentKind::Claude;
    }
    core.entries.get_mut(&ids[1]).unwrap().meta.problem =
        crate::problems::ended(AgentKind::Claude, b"", Some(1), true);
    assert!(core.entries[&ids[1]].meta.problem.is_some());
    core.leave().unwrap();
    for id in &ids {
        false_mark(&mut core, id);
    }
    fs::write(home.join(format!("agent-ended-{}", ids[0])), "1\n").unwrap();
    drop(core);
    let mut core = Sessions::open(&home).unwrap();
    for id in &ids {
        assert!(core.entries[id].pty.is_some(), "its shell runs");
        assert!(failed(&core, id));
    }
    core.handle(Request::Stop).unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A queue file with no room for one more byte: the mark cannot be cleared on disk, and the core starts all the same.
#[test]
fn a_full_queue_file_keeps_the_mark_and_stops_no_start() {
    let home = scratch("full-queue");
    let mut core = Sessions::open(&home).unwrap();
    let id = shell(&mut core, &home, &["/bin/cat"]).id;
    core.leave().unwrap();
    false_mark(&mut core, &id);
    drop(core);
    // One start settles the file, so the next one has nothing else to write.
    let mut core = Sessions::open(&home).unwrap();
    core.leave().unwrap();
    false_mark(&mut core, &id);
    drop(core);
    let path = home.join("queue.json");
    let mut stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let room = 8 * 1024 * 1024 - stored.to_string().len();
    let key = &mut stored["sessions"][&id]["transcript_key"];
    *key = format!("{}{}", key.as_str().unwrap(), "x".repeat(room)).into();
    fs::write(&path, stored.to_string()).unwrap();
    let mut core = Sessions::open(&home).expect("the core starts");
    assert!(core.entries[&id].pty.is_some(), "attached");
    assert!(failed(&core, &id), "as the file says");
    assert_eq!(fs::metadata(&path).unwrap().len(), 8 * 1024 * 1024);
    core.entries
        .get_mut(&id)
        .unwrap()
        .pty
        .as_mut()
        .unwrap()
        .stop()
        .unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// One byte of room, a session that runs on and one that is gone: the row of the gone one must be written, so it gets the
/// byte and the mark waits. The other order stopped the start, and the running session with it.
#[test]
fn a_nearly_full_queue_file_leaves_its_room_to_the_writes_a_start_needs() {
    let home = scratch("nearly-full-queue");
    let mut core = Sessions::open(&home).unwrap();
    let runs = shell(&mut core, &home, &["/bin/cat"]).id;
    let gone = shell(&mut core, &home, &["/bin/cat"]);
    let pty = core.entries[&gone.id].pty.as_ref().unwrap();
    let (socket, pid) = (pty.holder().socket.clone(), pty.pid());
    let started = pty.agent_started().unwrap();
    core.leave().unwrap();
    drop(core);
    // One start settles the file, so the next one writes only what this test is about.
    let mut core = Sessions::open(&home).unwrap();
    core.leave().unwrap();
    for id in [&runs, &gone.id] {
        false_mark(&mut core, id);
    }
    drop(core);
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    wait("the other one is gone", || {
        !crate::peer::is_same(pid, started)
    });
    fs::remove_file(socket).unwrap();
    let path = home.join("queue.json");
    let mut stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let room = 8 * 1024 * 1024 - 1 - stored.to_string().len();
    let key = &mut stored["sessions"][&runs]["transcript_key"];
    *key = format!("{}{}", key.as_str().unwrap(), "x".repeat(room)).into();
    fs::write(&path, stored.to_string()).unwrap();
    let mut core = Sessions::open(&home).expect("the core starts");
    assert!(core.entries[&runs].pty.is_some(), "it runs on");
    assert!(core.entries[&gone.id].pty.is_none());
    assert!(!failed(&core, &gone.id), "the needed write is done");
    assert!(failed(&core, &runs), "the mark waits");
    core.entries
        .get_mut(&runs)
        .unwrap()
        .pty
        .as_mut()
        .unwrap()
        .stop()
        .unwrap();
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A holder at `socket` that answers the attach for `agent` and nothing after it; it tells each request it gets.
pub(super) fn silent_holder(socket: &Path, agent: u32) -> std::sync::mpsc::Receiver<u8> {
    use crate::holder::frame;
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    let (tx, asked) = std::sync::mpsc::channel();
    let mut ring = agent.to_be_bytes().to_vec();
    ring.extend(crate::peer::started(agent).unwrap().to_be_bytes());
    ring.extend([0; 10]); // no paste mode, not ended, an empty ring
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.write_all(&frame::hello());
            if stream.read_exact(&mut [0; 12]).is_err() {
                continue;
            }
            while let Ok((op, _)) = frame::read_frame(&mut stream) {
                let _ = tx.send(op);
                if op == frame::ATTACH {
                    let _ = frame::write_frame(&mut stream, frame::OK, &ring);
                }
            }
        }
    });
    asked
}

/// The answer to the attach is the proof: a holder that says nothing after it is asked nothing more, at the start and
/// at a later attach, so no mark costs a wait under the registry lock.
#[test]
fn a_holder_that_goes_silent_costs_no_wait_for_its_mark() {
    use crate::holder::frame;
    let (home, mut agent, _unused, id) = recorded("silent-mark", frame::PROTOCOL);
    let asked = silent_holder(&home.join("holders/old.sock"), agent.id());
    let requests = || asked.try_iter().collect::<Vec<u8>>();
    let mut core = Sessions::open(&home).unwrap();
    core.leave().unwrap();
    false_mark(&mut core, &id);
    drop(core);
    requests();
    let mut core = Sessions::open(&home).unwrap();
    assert!(!failed(&core, &id), "at the start");
    assert_eq!(requests(), [frame::ATTACH]);
    false_mark(&mut core, &id);
    unattach(&mut core, &id);
    core.entries
        .get_mut(&id)
        .unwrap()
        .stale
        .as_mut()
        .unwrap()
        .retry = Instant::now();
    core.refresh().unwrap();
    assert!(core.entries[&id].pty.is_some(), "attached");
    assert!(!failed(&core, &id), "once attached");
    assert_eq!(requests(), [frame::ATTACH]);
    drop(core);
    let _ = agent.kill();
    let _ = agent.wait();
    let _ = fs::remove_dir_all(home);
}
