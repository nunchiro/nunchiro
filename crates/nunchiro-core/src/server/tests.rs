use super::wait::REPLY_WAIT;
use super::*;
use std::time::Instant;

/// Q9 en-a-J5-1: a connection thread that panics leaves no count behind, so a stop's wait still ends.
#[test]
fn a_panicking_connection_leaves_no_count() {
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ran = counted(&active, || panic!("handler panic")).unwrap();
    assert!(ran.join().is_err());
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

/// Q9 en-a-J5-3: a session that ended within the last tick before a SIGTERM has its scrollback on disk after the
/// signal's exit, not left in the queue.
#[test]
fn exit_on_signal_writes_queued_scrollback() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-signal-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.clone(),
            worktree: false,
            label: String::new(),
            args: vec!["/bin/sh".into(), "-c".into(), "printf hello".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    drop(launch);
    let sessions = Mutex::new(core);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !sessions.lock().unwrap().scrollback_pending() {
        sessions
            .lock()
            .unwrap()
            .handle(Request::Session(crate::api::SessionReq::Snapshot))
            .unwrap();
        assert!(std::time::Instant::now() < until, "the shell never exited");
        thread::sleep(Duration::from_millis(20));
    }
    exit_on_signal(&home, &sessions);
    assert!(crate::scrollback::load(&home, &id).unwrap().is_some());
    assert!(home.join(STOPPED).exists());
    drop(sessions);
    let _ = fs::remove_dir_all(&home);
}

/// Ticket 305: a request that waited on the registry lock while a Stop or Exit ran has not run. It gets the
/// wind-down refusal (NOT_SERVED after an exit or a signal, which the CLI reruns on the next core;
/// NOT_SERVED_QUIT after a full stop), never the bare "core is stopping", which the CLI does not retry.
#[test]
fn a_request_queued_behind_a_stop_or_exit_is_not_served() {
    for (quit, expected) in [(false, NOT_SERVED), (true, NOT_SERVED_QUIT)] {
        let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("srv-queued-{quit}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
        // The Stop or Exit has run and released the lock: both flags are set when this request takes it.
        let (stopping, quitting) = (Arc::new(AtomicBool::new(true)), AtomicBool::new(quit));
        let (mut client, mut server) = UnixStream::pair().unwrap();
        writeln!(
            client,
            "{}",
            serde_json::json!({"token": "t", "request": {"op": "list"}})
        )
        .unwrap();
        let window = (0, String::new());
        connection(
            &mut server,
            "t",
            &sessions,
            &stopping,
            &quitting,
            &home,
            &window,
            None,
        )
        .unwrap();
        drop(server);
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line).unwrap();
        let reply: Response = serde_json::from_str(&line).unwrap();
        assert_eq!(reply.unwrap_err(), expected, "quit: {quit}");
        let _ = fs::remove_dir_all(&home);
    }
}

/// Q9 en-b-J6-2, owner-socket path: an added folder is checked on disk before `connection` takes the registry
/// lock. While the check stalls (as on a hung mount), a snapshot from another thread is still answered.
#[test]
fn owner_socket_tree_add_checks_the_folder_off_the_registry_lock() {
    use std::sync::mpsc;
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-tree-add-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let request = serde_json::json!({ "op": "tree_edit", "edit": { "op": "add", "project": home, "added": true } });
    writeln!(
        client,
        "{}",
        serde_json::json!({ "token": "t", "request": request })
    )
    .unwrap();
    let (stalled, in_check) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let answered = thread::scope(|s| {
        let release = release; // dropped if a wait below fails, so the stalled check ends
        let (sessions, stopping, quitting, home) = (&sessions, &stopping, &quitting, &home);
        let serving = s.spawn(move || {
            crate::tree::IN_DISK_CHECK.set(Some(Box::new(move || {
                stalled.send(()).unwrap();
                let _ = gate.recv();
            })));
            connection(
                &mut server,
                "t",
                sessions,
                stopping,
                quitting,
                home,
                &(0, String::new()),
                None,
            )
        });
        in_check
            .recv_timeout(Duration::from_secs(30))
            .expect("the request reached its folder check");
        let (tx, rx) = mpsc::channel();
        s.spawn(move || {
            tx.send(
                sessions
                    .lock()
                    .unwrap()
                    .handle(Request::Session(crate::api::SessionReq::Snapshot))
                    .is_ok(),
            )
        });
        let answered = rx.recv_timeout(Duration::from_secs(30)) == Ok(true);
        release.send(()).unwrap();
        serving.join().unwrap().unwrap();
        answered
    });
    assert!(answered, "a snapshot waited on the folder check");
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let reply: Response = serde_json::from_str(&line).unwrap();
    assert!(reply.is_ok(), "{line}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn flock_failure_names_a_non_contention_errno() {
    let busy = std::io::Error::from_raw_os_error(libc::EWOULDBLOCK);
    assert_eq!(flock_failure(busy), "core already running");
    let other = flock_failure(std::io::Error::from_raw_os_error(libc::ENOLCK));
    assert!(
        other.contains("core.lock")
            && other.ends_with(&std::io::Error::from_raw_os_error(libc::ENOLCK).to_string()),
        "{other}"
    );
}

/// A core that writes its reply and hangs up before the client's first read: macOS refuses SO_RCVTIMEO on that
/// socket with EINVAL, and the reply must still be read, not turned into a refusal.
#[test]
fn reply_is_read_after_the_core_hung_up() {
    let (client, core) = UnixStream::pair().unwrap();
    (&core).write_all(b"{\"ok\":true}\n").unwrap();
    core.shutdown(std::net::Shutdown::Both).unwrap();
    drop(core);
    let until = Some(Instant::now() + Duration::from_secs(5));
    let mut line = String::new();
    BufReader::new(Until {
        stream: client,
        until,
        wait: REPLY_WAIT,
    })
    .read_line(&mut line)
    .unwrap();
    assert_eq!(line, "{\"ok\":true}\n");
}

#[test]
fn reply_wait_for_close_exceeds_stop_budget() {
    let close = Request::Session(crate::api::SessionReq::Close { id: "s1".into() });
    let tidy = Request::Session(crate::api::SessionReq::SessionTidy {
        id: "s1".into(),
        why: "done".into(),
    });
    let remote_close = Request::Machine(crate::api::MachineReq::Remote {
        machine: "other".into(),
        user: None,
        request: Box::new(close.clone()),
    });
    let stop_budget = crate::pty::QUICK_WAIT + crate::pty::SLOW_WAIT;

    assert_eq!(wait::reply_wait(&close), wait::CLOSE_REPLY_WAIT);
    assert_eq!(wait::reply_wait(&tidy), wait::CLOSE_REPLY_WAIT);
    assert_eq!(wait::reply_wait(&remote_close), wait::CLOSE_REPLY_WAIT);
    assert!(
        wait::reply_wait(&close) > stop_budget,
        "close reply_wait ({:?}) must exceed QUICK_WAIT + SLOW_WAIT ({:?})",
        wait::reply_wait(&close),
        stop_budget
    );

    let close_ssh = crate::machines::ssh_limit(&close);
    let tidy_ssh = crate::machines::ssh_limit(&tidy);
    assert!(
        close_ssh > stop_budget,
        "remote close ssh_limit ({close_ssh:?}) must exceed stop budget ({stop_budget:?})"
    );
    assert!(
        close_ssh < wait::CLOSE_REPLY_WAIT,
        "remote close ssh_limit ({close_ssh:?}) must stay below CLOSE_REPLY_WAIT ({:?}) so the local core answers its caller",
        wait::CLOSE_REPLY_WAIT
    );
    assert_eq!(tidy_ssh, close_ssh);
}

/// A Lead's core may ask the other Mac before the command itself: the caller waits for both, by id alone too.
#[test]
fn a_caller_waits_for_the_question_and_the_command_after_it() {
    let ask = crate::sessions::remote_lead::ASK_WAIT;
    let close = Request::Session(crate::api::SessionReq::Close { id: "s1".into() });
    let read: Request = serde_json::from_value(
        serde_json::json!({"op":"agent_read","id":"s1","source":"screen","lines":1}),
    )
    .unwrap();
    for inner in [close, read] {
        let named = Request::Machine(crate::api::MachineReq::Remote {
            machine: "other".into(),
            user: None,
            request: Box::new(inner.clone()),
        });
        let ssh = crate::machines::ssh_limit(&inner);
        for request in [inner, named] {
            assert_eq!(
                wait::caller_wait(&request),
                wait::reply_wait(&request) + ask
            );
            assert!(wait::caller_wait(&request) > ask + ssh, "{request:?}");
        }
    }
    // The bound of the command's own ssh did not grow, and a request that names no worker waits no longer.
    assert_eq!(
        crate::machines::ssh_limit(&Request::Session(crate::api::SessionReq::Close {
            id: "s1".into()
        })),
        Duration::from_secs(25)
    );
    let list = Request::Session(crate::api::SessionReq::List);
    assert_eq!(wait::caller_wait(&list), wait::reply_wait(&list));
}

/// A silent core socket turns read timeouts into readable words instead of leaking raw OS errors,
/// while stop requests keep their dedicated wording.
#[test]
fn silent_socket_timeout_uses_readable_error_without_os_error() {
    let short_wait = Duration::from_millis(50);

    for request in [
        Request::Session(crate::api::SessionReq::Close { id: "s1".into() }),
        Request::Session(crate::api::SessionReq::List),
    ] {
        let (client, _silent_core) = UnixStream::pair().unwrap();
        let err = client::call_on_with_wait(client, "t", request, None, short_wait).unwrap_err();
        assert_eq!(
            err,
            "core did not answer in 0 s; the request may still finish"
        );
        assert!(!err.contains("os error"), "{err}");
        assert!(!err.contains("Resource temporarily unavailable"), "{err}");
    }

    for request in [
        Request::Stop,
        Request::Exit,
        Request::ExitIfIdle { holder_floor: 0 },
    ] {
        let (client, _silent_core) = UnixStream::pair().unwrap();
        let err = client::call_on_with_wait(client, "t", request, None, short_wait).unwrap_err();
        assert_eq!(err, "core did not answer stop");
    }

    for kind in [std::io::ErrorKind::WouldBlock, std::io::ErrorKind::TimedOut] {
        assert_eq!(
            client::read_error(std::io::Error::from(kind), false, wait::CLOSE_REPLY_WAIT),
            "core did not answer in 30 s; the request may still finish"
        );
        assert_eq!(
            client::read_error(std::io::Error::from(kind), false, REPLY_WAIT),
            "core did not answer in 15 s; the request may still finish"
        );
        assert_eq!(
            client::read_error(std::io::Error::from(kind), true, REPLY_WAIT),
            "core did not answer stop"
        );
    }
    let broken = std::io::Error::from(std::io::ErrorKind::BrokenPipe);
    assert_eq!(
        client::read_error(
            std::io::Error::from(std::io::ErrorKind::BrokenPipe),
            false,
            REPLY_WAIT
        ),
        broken.to_string()
    );
}

/// The second guard on the judge (judge.rs): a process inside a judge run is never the owner. A child of this process
/// listed as a judge run connects; the owner check refuses it, while the same check outside any run lets the owner by.
#[test]
fn a_call_from_inside_a_judge_run_is_never_the_owner() {
    // A short folder: a socket path has a small limit.
    let dir = std::path::PathBuf::from("/tmp")
        .join(format!("njg-{}", &crate::store::new_id().unwrap()[..8]));
    fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("s.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let sessions = Mutex::new(Sessions::open(&dir.join("home")).unwrap());
    let connect = format!(
        "import socket,time; s=socket.socket(socket.AF_UNIX); s.connect({:?}); time.sleep(5)",
        sock.to_string_lossy()
    );
    let mut child = std::process::Command::new("python3")
        .args(["-c", &connect])
        .spawn()
        .unwrap();
    let (stream, _) = listener.accept().unwrap();
    let peer = crate::peer::of(&stream);
    let inside = || inside_token(&peer, &sessions, None).map(|(token, _)| token);
    assert_eq!(inside(), Ok(None), "outside a run: the owner");
    crate::judge::hold(child.id(), true);
    let refused = inside();
    crate::judge::hold(child.id(), false);
    let _ = child.kill();
    let _ = child.wait();
    assert!(refused.is_err(), "{refused:?}");
    let _ = fs::remove_dir_all(dir);
}

/// Ticket 1190 (needs 230): a folder-trust Yes on the core socket (the CLI with the owner token) is refused; only the
/// owner's window sends it.
#[test]
fn owner_socket_refuses_a_folder_trust_yes() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-trust-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let choice = |label: &str, changes_settings| crate::queue::Choice {
        label: label.into(),
        keys: vec![],
        changes_settings,
    };
    let id = {
        let mut s = sessions.lock().unwrap();
        let now = crate::queue::now_ms();
        (s.queue)
            .register("some-session", crate::api::AgentKind::Claude, now)
            .unwrap();
        let rows = vec![
            choice("No, exit", false),
            choice(crate::queue::TRUST_YES, true),
        ];
        (s.queue)
            .screen(
                "some-session",
                crate::queue::Kind::Dialog,
                "x".into(),
                rows,
                now,
            )
            .unwrap();
        s.queue.items_of("some-session")[0].id.clone()
    };
    let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let request = serde_json::json!({ "op": "answer", "item": id, "answer": { "type": "choose", "index": 1 }, "confirmed": false });
    writeln!(
        client,
        "{}",
        serde_json::json!({ "token": "t", "request": request })
    )
    .unwrap();
    connection(
        &mut server,
        "t",
        &sessions,
        &stopping,
        &quitting,
        &home,
        &(0, String::new()),
        None,
    )
    .unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let reply: Response = serde_json::from_str(&line).unwrap();
    assert_eq!(
        reply.err().as_deref(),
        Some("trust this folder in the Nunchiro window")
    );
    assert!(
        sessions.lock().unwrap().queue.decision(&id).is_ok(),
        "the card stays"
    );
    let _ = fs::remove_dir_all(&home);
}

/// DF-02: `Request::WindowAnswer` on `core.sock` from any non-relay peer (such as this test process or a CLI) is
/// refused with `TRUST_WINDOW_ONLY` (or the Outbox refusal for Outbox cards) and leaves the pending card intact.
#[test]
fn owner_socket_refuses_window_answer_from_non_relay_peer() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-win-ans-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let choice = |label: &str, changes_settings| crate::queue::Choice {
        label: label.into(),
        keys: vec![],
        changes_settings,
    };
    let id = {
        let mut s = sessions.lock().unwrap();
        let now = crate::queue::now_ms();
        (s.queue)
            .register("some-session", crate::api::AgentKind::Claude, now)
            .unwrap();
        let rows = vec![
            choice("No, exit", false),
            choice(crate::queue::TRUST_YES, true),
        ];
        (s.queue)
            .screen(
                "some-session",
                crate::queue::Kind::Dialog,
                "x".into(),
                rows,
                now,
            )
            .unwrap();
        s.queue.items_of("some-session")[0].id.clone()
    };
    let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let request = serde_json::json!({ "op": "window_answer", "item": id, "answer": { "type": "choose", "index": 1 }, "confirmed": true });
    writeln!(
        client,
        "{}",
        serde_json::json!({ "token": "t", "request": request })
    )
    .unwrap();
    connection(
        &mut server,
        "t",
        &sessions,
        &stopping,
        &quitting,
        &home,
        &(0, String::new()),
        None,
    )
    .unwrap();
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let reply: Response = serde_json::from_str(&line).unwrap();
    assert_eq!(reply.err().as_deref(), Some(TRUST_WINDOW_ONLY));
    assert!(
        sessions.lock().unwrap().queue.decision(&id).is_ok(),
        "the card stays"
    );
    let _ = fs::remove_dir_all(&home);
}

/// DF-02: Outbox cards stay strictly local owner-window only — `Request::WindowAnswer` on an Outbox card is
/// refused even when `relay_verified` is true.
#[test]
fn window_answer_on_outbox_card_is_refused_even_for_verified_relay() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-outbox-win-ans-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let mut s = Sessions::open(&home).unwrap();
    let args = serde_json::json!({"to":["a@b.co"],"subject":"s","body":"hi"});
    let tool = "mcp__gmail__send_message";
    let id = s
        .queue
        .ask_owner(
            "s1",
            crate::queue::OwnerAsk::Outward {
                hash: crate::approval::outward_call_hash(tool, &args),
                tool: tool.into(),
                args,
                source: None,
                new_domains: vec!["b.co".into()],
                from: "Chief".into(),
                yes_at: None,
                lines: vec![],
                effect: None,
                effect_id: None,
            },
        )
        .unwrap();
    let mut req = Request::Approval(crate::api::ApprovalReq::WindowAnswer {
        item: id.clone(),
        answer: crate::queue::Answer::AllowOnce,
        confirmed: true,
    });
    assert_eq!(
        peer::check_window_only(&s, &mut req, true).unwrap_err(),
        "an Outbox card is answered in the Nunchiro window only"
    );
    assert!(matches!(
        req,
        Request::Approval(crate::api::ApprovalReq::WindowAnswer { .. })
    ));
    let mut plain = Request::Approval(crate::api::ApprovalReq::Answer {
        item: id,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: true,
    });
    assert_eq!(
        peer::check_window_only(&s, &mut plain, true).unwrap_err(),
        "an Outbox card is answered in the Nunchiro window only"
    );
    let _ = fs::remove_dir_all(&home);
}

/// The card of an outward action whose result is unknown: neither word counts through `core.sock`, where an agent's shell
/// may ask, not even from a verified relay. The owner's window settles it.
#[test]
fn an_unknown_result_card_is_refused_on_the_socket_yes_and_no() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-effunk-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let mut s = Sessions::open(&home).unwrap();
    let ask = crate::queue::OwnerAsk::EffectUnknown {
        effect_id: "eff-1".into(),
        op: "calendar_create".into(),
        target: "calendar:Work".into(),
        at: 1,
    };
    let item = s.queue.ask_owner("owner", ask).unwrap();
    for answer in [crate::queue::Answer::AllowOnce, crate::queue::Answer::Deny] {
        for relay in [false, true] {
            let (item, answer) = (item.clone(), answer.clone());
            let confirmed = true;
            let mut plain = Request::Approval(crate::api::ApprovalReq::Answer {
                item: item.clone(),
                answer: answer.clone(),
                confirmed,
            });
            let mut window = Request::Approval(crate::api::ApprovalReq::WindowAnswer {
                item,
                answer,
                confirmed,
            });
            assert!(peer::check_window_only(&s, &mut plain, relay).is_err());
            assert!(peer::check_window_only(&s, &mut window, relay).is_err());
        }
    }
    let _ = fs::remove_dir_all(&home);
}

/// A winding-down core answers NOT_SERVED and closes without reading a late request (`refuse_stopping`). The
/// caller's write then fails with a broken pipe, but the answer is still read, so the CLI reruns the request on the
/// next core instead of failing. A request larger than the socket buffer makes the write fail every time.
#[test]
fn an_answer_sent_before_the_request_was_read_is_still_the_reply() {
    let dir = std::env::temp_dir().join(format!("srv-late-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(dir.join("core.sock")).unwrap();
    let core = thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        let reply: Response = Err(NOT_SERVED.into());
        writeln!(peer, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
    });
    let big = "x".repeat(256 * 1024);
    let request =
        serde_json::from_value(serde_json::json!({"op": "send_text", "id": "s", "text": big}))
            .unwrap();
    let reply = call_with_token(&dir, "t", request);
    core.join().unwrap();
    assert_eq!(reply.unwrap_err(), NOT_SERVED);
    let _ = fs::remove_dir_all(dir);
}

/// The same answer when the core replied and closed before the caller did anything on its socket (a busy machine:
/// the caller's thread ran late). macOS then refuses the socket's timeouts with EINVAL; the answer is still there to
/// read. The order is forced: the core's thread has ended before the first call on the caller's socket.
#[test]
fn an_answer_sent_and_closed_before_the_callers_first_step_is_still_the_reply() {
    for (case, text) in [("small", 16), ("large", 256 * 1024)] {
        let dir = std::env::temp_dir().join(format!("srv-closed-{case}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(dir.join("core.sock")).unwrap();
        let stream = std::os::unix::net::UnixStream::connect(dir.join("core.sock")).unwrap();
        thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let reply: Response = Err(NOT_SERVED.into());
            writeln!(peer, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
        })
        .join()
        .unwrap();
        let request = serde_json::from_value(
            serde_json::json!({"op": "send_text", "id": "s", "text": "x".repeat(text)}),
        )
        .unwrap();
        let reply = client::call_on(stream, "t", request, None);
        assert_eq!(reply.unwrap_err(), NOT_SERVED, "{case} request");
        let _ = fs::remove_dir_all(dir);
    }
}

/// Agent output with nothing in flight holds the fast cadence only briefly; it never cuts a request's hold short, and
/// work in flight stretches it to the full hold.
#[test]
fn output_holds_the_fast_cadence_by_what_is_in_flight() {
    let t = Instant::now();
    let ms = Duration::from_millis;
    let mut fast = FastWindow::new(t, 0);
    let idle = t + ms(10_000);
    assert!(!fast.output(idle, 0), "no new output");
    assert!(fast.output(idle, 1));
    assert_eq!(fast.until(), idle + PASSIVE);
    // The registry then reports work: the same output gets the full hold, later ones too.
    fast.in_flight(true);
    assert_eq!(fast.until(), idle + ACTIVE);
    assert!(fast.output(idle + ms(5000), 2));
    assert_eq!(fast.until(), idle + ms(5000) + ACTIVE);
    // At rest again: output right after a request leaves the request's hold alone.
    fast.in_flight(false);
    let asked = idle + ms(20_000);
    fast.hold(asked, ACTIVE);
    assert!(fast.output(asked + ms(1), 3));
    assert_eq!(fast.until(), asked + ACTIVE);
}

/// L6-3: repeated read-only `Request::List` polls (such as `relay --stream` every 200ms) must not hold
/// `FastWindow` at `ACTIVE`, so an idle core backs off to `IDLE_TICK`.
#[test]
fn repeated_list_requests_do_not_hold_fast_window_active() {
    let home = std::path::PathBuf::from("/tmp")
        .join(format!("nlist-{}", &crate::store::new_id().unwrap()[..8]));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let serve_home = home.clone();
    let handle = thread::spawn(move || serve_locked(&serve_home));
    // Wait until core.sock is bound and answering.
    let ready_at = Instant::now();
    while call(&home, Request::Session(crate::api::SessionReq::List)).is_err() {
        assert!(
            ready_at.elapsed() < Duration::from_secs(5),
            "serve_locked never answered"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let counter = cadence::tick_counts(&home);
    let woken = || crate::pty::output_seq() + crate::pty::RINGS.load(Ordering::SeqCst);
    let mut rounds = 0;
    let (ticks, quiet) = loop {
        rounds += 1;
        // Let initial ACTIVE (2s) expire while polling Request::List every 200ms (like relay --stream).
        let warmup_at = Instant::now();
        while warmup_at.elapsed() < Duration::from_millis(2300) {
            let _ = call(&home, Request::Session(crate::api::SessionReq::List)).unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        let seq = woken();
        let before = counter.load(Ordering::SeqCst);
        let measure_at = Instant::now();
        while measure_at.elapsed() < Duration::from_secs(2) {
            let _ = call(&home, Request::Session(crate::api::SessionReq::List)).unwrap();
            thread::sleep(Duration::from_millis(200));
        }
        let ticks = counter.load(Ordering::SeqCst) - before;
        let quiet = woken() == seq;
        if quiet || rounds == 3 {
            break (ticks, quiet);
        }
    };
    let _ = call(&home, Request::Stop);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&home);
    eprintln!("idle ticks over 2s with 5 Hz Request::List: {ticks} (quiet: {quiet})");
    assert!(
        !quiet || ticks <= 6,
        "repeated Request::List held FastWindow ACTIVE ({ticks} ticks in 2s)"
    );
}

/// A tick that waits for the registry (a save on a slow disk holds it) never stops the core from taking requests.
#[test]
fn a_waiting_tick_never_stops_the_accept_loop() {
    let home = std::path::PathBuf::from("/tmp")
        .join(format!("ntick-{}", &crate::store::new_id().unwrap()[..8]));
    fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let serve_home = home.clone();
    let handle = thread::spawn(move || serve_locked(&serve_home));
    let list = || Request::Session(crate::api::SessionReq::List);
    let ready_at = Instant::now();
    while call(&home, list()).is_err() {
        assert!(
            ready_at.elapsed() < Duration::from_secs(10),
            "never answered"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let (gate, counter) = (cadence::tick_gate(&home), cadence::tick_counts(&home));
    let held = gate.lock().unwrap();
    // The next tick is at the gate once it is counted.
    let (before, asked) = (counter.load(Ordering::SeqCst), Instant::now());
    while counter.load(Ordering::SeqCst) == before {
        assert!(asked.elapsed() < Duration::from_secs(10), "no tick");
        thread::sleep(Duration::from_millis(5));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let at = home.clone();
    thread::spawn(move || tx.send(call(&at, list()).is_ok()));
    let answered = rx.recv_timeout(Duration::from_secs(5));
    drop(held);
    let _ = call(&home, Request::Stop);
    let _ = handle.join();
    let _ = fs::remove_dir_all(&home);
    assert_eq!(answered, Ok(true), "the list waited for the tick");
}

/// A call waits while a terminal of an agent is not registered yet, and is refused when that never ends.
#[test]
fn a_call_waits_until_a_starting_terminal_is_registered() {
    use crate::sessions::test_hooks::hold_terminal_start;
    let base = std::env::temp_dir().join(format!("nunchiro-term-start-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (home, project) = (base.join("home"), base.join("proj"));
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let agent = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py");
    let args = [agent, home.join("agent.log")];
    let toml = format!(
        "[[agent]]\nname = \"custom-agent\"\ncommand = \"/usr/bin/python3\"\nargs = {args:?}\nenv = []\n"
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(&home, "custom-agent").unwrap();
    crate::approval::grant_agent(&home, "custom-agent", &view.hash).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Acp,
            project,
            worktree: false,
            label: String::new(),
            args: vec!["custom-agent".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .owner_start()
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    let starting = hold_terminal_start(&core, &id);
    let sessions = Mutex::new(core);
    let (near, _far) = UnixStream::pair().unwrap();
    let peer = crate::peer::of(&near);
    let caller = || inside_token(&peer, &sessions, None).map(|(token, _)| token);
    thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel();
        s.spawn(move || tx.send(caller()));
        let early = rx.recv_timeout(Duration::from_millis(300));
        drop(starting);
        assert!(
            early.is_err(),
            "answered before the registration: {early:?}"
        );
        let answer = rx.recv_timeout(Duration::from_secs(10));
        assert_eq!(answer, Ok(Ok(None)));
    });
    let _stuck = hold_terminal_start(&sessions.lock().unwrap(), &id);
    assert!(caller().is_err());
    let _ = fs::remove_dir_all(&base);
}

/// Whether rows still wait for a save after `ask`.
fn waits_after(sessions: &Mutex<Sessions>, ask: impl FnOnce()) -> bool {
    let mark = |on| {
        let core = sessions.lock().unwrap();
        crate::sessions::test_hooks::unsaved_mark(&core).swap(on, Ordering::SeqCst)
    };
    mark(true);
    ask();
    mark(false)
}
fn owner_asks(sessions: &Arc<Mutex<Sessions>>, home: &Path, op: &str) {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    let request = serde_json::json!({"token": "t", "request": {"op": op}});
    writeln!(client, "{request}").unwrap();
    connection(
        &mut server,
        "t",
        sessions,
        &Arc::new(AtomicBool::new(false)),
        &AtomicBool::new(false),
        home,
        &(0, String::new()),
        None,
    )
    .unwrap();
    drop(server);
    let mut line = String::new();
    BufReader::new(client).read_line(&mut line).unwrap();
    let reply: Response = serde_json::from_str(&line).unwrap();
    assert!(reply.is_ok(), "{op}: {line}");
}

/// A list, its caller check included, saves nothing: the tick does. Another request still brings the registry up to
/// date first, and so does a list of a core whose tick did not run yet.
#[test]
fn a_list_leaves_the_save_to_the_tick() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-read-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let waits = |op: &str| waits_after(&sessions, || owner_asks(&sessions, &home, op));
    assert!(!waits("list"), "no tick ran yet");
    let fast = Mutex::new(FastWindow::new(Instant::now(), 0));
    let tick = || run_tick(&home, &sessions, &fast, &Arc::default()).unwrap();
    tick();
    for op in ["list", "snapshot", "agent_list"] {
        assert!(waits(op), "{op} saved");
    }
    assert!(!waits("agent_models"));
    // A session's own list, from where its request enters.
    let caller = crate::sessions::test_hooks::seed_caller(&mut sessions.lock().unwrap(), &home);
    let list = || Request::Session(crate::api::SessionReq::AgentList { mine: false });
    assert!(
        waits_after(&sessions, || {
            let mut core = sessions.lock().unwrap();
            core.handle_agent(&caller, list()).unwrap();
        }),
        "a session's list saved"
    );
    let _ = fs::remove_dir_all(&home);
}

/// After a tick whose save failed, a list brings the registry up to date itself.
#[test]
fn a_failed_tick_leaves_the_save_to_the_next_list() {
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("srv-tick-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let fast = Mutex::new(FastWindow::new(Instant::now(), 0));
    let file = home.join("sessions.json");
    let _ = fs::remove_file(&file);
    fs::create_dir(&file).unwrap();
    let waits = waits_after(&sessions, || {
        run_tick(&home, &sessions, &fast, &Arc::default()).unwrap();
        fs::remove_dir(&file).unwrap();
        owner_asks(&sessions, &home, "list");
    });
    assert!(!waits, "the failed tick counted as current");
    let _ = fs::remove_dir_all(&home);
}

/// L6-3 (S3): mutating requests wake only on the idle-to-active transition (not while already active),
/// and read-only polls (`List`, `Snapshot`, `QueueConnect`) never extend `FastWindow` or ring `wake_windows`.
#[test]
fn note_request_wakes_only_on_idle_to_active_transition() {
    let now = Instant::now();
    // Already active: mutating request extends hold without ringing wake_windows.
    let active = Mutex::new(FastWindow::new(now, 0));
    let mutating = Request::Session(crate::api::SessionReq::Hook {
        id: "s1".into(),
        event: "StatusLine".into(),
        payload: serde_json::json!({}),
    });
    assert!(
        !cadence::note_request(Some(&active), &mutating),
        "already-active FastWindow must not ring wake_windows on every request"
    );
    // Idle: read-only polls do not extend FastWindow or wake.
    let expired = now - ACTIVE - Duration::from_secs(1);
    let idle = Mutex::new(FastWindow::new(expired, 0));
    for req in [
        Request::Session(crate::api::SessionReq::List),
        Request::Session(crate::api::SessionReq::Snapshot),
        Request::Approval(crate::api::ApprovalReq::QueueConnect),
    ] {
        assert!(!cadence::note_request(Some(&idle), &req));
        assert!(idle.lock().unwrap().until() <= Instant::now());
    }
    // Idle -> active transition: first mutating request wakes once, second does not.
    assert!(
        cadence::note_request(Some(&idle), &mutating),
        "idle-to-active transition must ring wake_windows"
    );
    assert!(idle.lock().unwrap().until() > Instant::now());
    assert!(
        !cadence::note_request(Some(&idle), &mutating),
        "subsequent mutating request while active must not ring again"
    );
}

/// SET-2 PR 2C acceptance: socket entry enforces owner-only authority (refusing session tokens and
/// owner tokens sent from inside a live session), unwraps destination `machine: ""` through
/// `unwrap_destination`, and refuses `Forwarded { MachineSettings }` and `Remote { MachineSettings }`.
/// NT-07: post-request revision wake separates `holds_active` from `changed` so read-only RPCs never pin
/// `FastWindow`, while revision-advancing calls always wake windows after commit.
#[test]
fn note_post_request_separates_read_only_polls_from_post_commit_wakes() {
    let now = Instant::now();
    let expired = now - ACTIVE - Duration::from_secs(1);
    let idle = Mutex::new(FastWindow::new(expired, 0));
    for req in [
        Request::Session(crate::api::SessionReq::List),
        Request::Session(crate::api::SessionReq::Snapshot),
        Request::Approval(crate::api::ApprovalReq::QueueConnect),
        Request::Session(crate::api::SessionReq::AgentRead {
            id: "s1".into(),
            source: "screen".into(),
            lines: 50,
        }),
        Request::Session(crate::api::SessionReq::AgentGet { id: "s1".into() }),
        Request::Session(crate::api::SessionReq::AgentList { mine: false }),
        Request::Session(crate::api::SessionReq::Read {
            id: "s1".into(),
            after: 0,
        }),
        Request::Machine(crate::api::MachineReq::MachineList),
        Request::WindowAuth,
        Request::Token(crate::api::TokenReq::TokenList),
        Request::Session(crate::api::SessionReq::MemoryWaitList),
    ] {
        assert!(
            !cadence::holds_active(&req),
            "read-only op held active: {req:?}"
        );
    }
    // Read-only poll with no change neither holds FastWindow nor wakes.
    assert!(!cadence::note_post_request(Some(&idle), false, false));
    assert!(idle.lock().unwrap().until() <= Instant::now());
    // Read-only poll that noticed a revision change wakes windows without pinning FastWindow.
    assert!(cadence::note_post_request(Some(&idle), false, true));
    assert!(idle.lock().unwrap().until() <= Instant::now());
    // Mutating request on an idle core holds FastWindow and wakes once.
    assert!(cadence::note_post_request(Some(&idle), true, true));
    assert!(idle.lock().unwrap().until() > Instant::now());
    // Already-active core: unchanged mutating call extends hold without extra wake; changed call wakes.
    assert!(!cadence::note_post_request(Some(&idle), true, false));
    assert!(cadence::note_post_request(Some(&idle), true, true));
}

#[test]
fn machine_settings_socket_authority_unwrap_and_nesting_refusals() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-srv-ms-{}",
        crate::store::new_id().unwrap()
    ));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
    let owner_token = "owner-secret-token";

    let send_one = |token: &str, request: serde_json::Value| -> Response {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        writeln!(
            client,
            "{}",
            serde_json::json!({ "token": token, "request": request })
        )
        .unwrap();
        connection(
            &mut server,
            owner_token,
            &sessions,
            &stopping,
            &quitting,
            &home,
            &(0, String::new()),
            None,
        )
        .unwrap();
        drop(server);
        let mut line = String::new();
        BufReader::new(client).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };

    // 1. Non-owner / session token refused
    let err = send_one(
        "session-token-123",
        serde_json::json!({
            "op": "machine_settings",
            "machine": "mbp",
            "inner": { "op": "quit_settings", "patch": {} }
        }),
    )
    .unwrap_err();
    assert_eq!(err, "operation not granted");

    // 2. Owner token from inside a held/session peer refused before reaching MachineSettings
    let sock_dir =
        std::env::temp_dir().join(format!("nms-in-{}", &crate::store::new_id().unwrap()[..8]));
    fs::create_dir_all(&sock_dir).unwrap();
    let sock = sock_dir.join("s.sock");
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let payload = serde_json::json!({
        "token": owner_token,
        "request": {
            "op": "machine_settings",
            "machine": "",
            "inner": { "op": "quit_settings", "patch": {} }
        }
    })
    .to_string();
    let py = "import socket,sys; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); s.sendall((sys.argv[2]+chr(10)).encode()); data=s.recv(4096); sys.stdout.write(data.decode()); sys.stdout.flush()";
    let child = std::process::Command::new("python3")
        .args(["-c", py, &sock.to_string_lossy(), &payload])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let child_pid = child.id();
    crate::judge::hold(child_pid, true);
    let (mut accepted, _) = listener.accept().unwrap();
    connection(
        &mut accepted,
        owner_token,
        &sessions,
        &stopping,
        &quitting,
        &home,
        &(0, String::new()),
        None,
    )
    .unwrap();
    drop(accepted);
    crate::judge::hold(child_pid, false);
    let out = child.wait_with_output().unwrap();
    let inside_reply: Response =
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
    assert!(
        inside_reply.is_err(),
        "owner token from inside a session/held peer must be refused: {inside_reply:?}"
    );
    let _ = fs::remove_dir_all(&sock_dir);

    // 3. Owner token with machine: "" unwraps allow-listed inner and executes locally
    let ok = send_one(
        owner_token,
        serde_json::json!({
            "op": "machine_settings",
            "machine": "",
            "inner": { "op": "quit_settings", "patch": {} }
        }),
    );
    assert!(
        matches!(ok, Ok(Reply::QuitSettings { .. })),
        "destination empty machine unwrap must execute allow-listed inner: {ok:?}"
    );

    // 4. Owner token with machine: "" refuses non-allow-listed inner (e.g. AgentPermissionSet, Stop)
    let err = send_one(
        owner_token,
        serde_json::json!({
            "op": "machine_settings",
            "machine": "",
            "inner": { "op": "agent_permission_set", "agent": "claude", "choice": "full-access" }
        }),
    )
    .unwrap_err();
    assert!(err.contains("local-only"), "unexpected err: {err}");

    // 5. Forwarded { MachineSettings } refused at check_remote_agent (using a real project dir)
    let fwd_proj = home.to_string_lossy().to_string();
    let err = send_one(
        owner_token,
        serde_json::json!({
            "op": "forwarded",
            "caller": {
                "id": "s1",
                "project": fwd_proj
            },
            "request": {
                "op": "machine_settings",
                "machine": "",
                "inner": { "op": "quit_settings", "patch": {} }
            }
        }),
    )
    .unwrap_err();
    assert_eq!(
        err, "operation not granted",
        "Forwarded {{ MachineSettings }} must be refused by check_remote_agent"
    );

    // 6. Remote { MachineSettings } refused
    let err = send_one(
        owner_token,
        serde_json::json!({
            "op": "remote",
            "machine": "mbp",
            "request": {
                "op": "machine_settings",
                "machine": "",
                "inner": { "op": "quit_settings", "patch": {} }
            }
        }),
    )
    .unwrap_err();
    assert_eq!(
        err, "operation is local owner-only; remote forwarding is not permitted",
        "Remote {{ MachineSettings }} must be refused with exact error"
    );

    // 7. The skills of the roles go only to the relay of the user's other Mac: not to this socket, bare, wrapped, for
    // this Mac or for a named one, and to no other caller.
    let read = serde_json::json!({ "op": "role_skills_seen" });
    let settings = |machine: &str| serde_json::json!({ "op": "machine_settings", "machine": machine, "inner": read });
    let caller = serde_json::json!({ "id": "s1", "project": fwd_proj });
    let forwarded = serde_json::json!({ "op": "forwarded", "caller": caller, "request": read });
    let remote = serde_json::json!({ "op": "remote", "machine": "mbp", "request": read });
    for (token, request, want) in [
        (owner_token, read.clone(), "run off the registry lock"),
        (owner_token, settings(""), "operation not granted"),
        (owner_token, settings("mbp"), "operation not granted"),
        ("session-token-123", settings(""), "operation not granted"),
        (owner_token, forwarded, "operation not granted"),
        (owner_token, remote, "remote forwarding is not permitted"),
    ] {
        let err = send_one(token, request.clone()).unwrap_err();
        assert!(err.contains(want), "{request}: {err}");
    }

    let _ = fs::remove_dir_all(&home);
}

/// The time that a hook used before its permission request is a part of the hold, so the whole hook ends as early as one
/// that asked at once: the agent's own timeout counts from the start of the hook.
#[test]
fn a_hold_counts_from_the_start_of_the_hook() {
    use crate::queue::{LEGACY_HOLD_MS, Queue, now_ms};
    let home = std::env::temp_dir().join(format!("nunchiro-gone-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let mut queue = Queue::open(&home).unwrap();
    for (event, gone) in [("ev-early", 0), ("ev-late", 2_000)] {
        queue
            .register(event, crate::api::AgentKind::Codex, 1)
            .unwrap();
        let call = serde_json::json!({"tool_name": "Bash", "tool_use_id": event,
            "tool_input": {"command": "npm publish"}, "nunchiro_event_id": event});
        let now = now_ms();
        queue
            .observe(event, "PermissionRequest", &call, "hook", now)
            .unwrap();
        queue.connect(now);
        let held = Some(std::time::Duration::from_millis(gone));
        assert_eq!(begin_hook_wait(&mut queue, None, event, held), (true, true));
        let end = now + LEGACY_HOLD_MS - gone;
        queue.connect(end - 1_000);
        assert!(queue.hook_waits(event, end - 1), "{event}");
        assert!(!queue.hook_waits(event, end + 1_000), "{event}");
    }
    fs::remove_dir_all(home).unwrap();
}

/// The pass that already looks at the children reads the processor counters: no thread or timer of their own.
#[test]
fn the_observer_pass_reads_the_processor_counters() {
    let home = std::env::temp_dir().join(format!("ns-cpu-pass-{}", store::new_id().unwrap()));
    fs::create_dir_all(&home).unwrap();
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let mut fast = FastWindow::new(Instant::now(), 0);
    let mut due = Instant::now() - Duration::from_secs(6);
    assert!(listen::observer_jobs(&sessions, &mut fast, &mut due).is_some());
    assert!(crate::probe::cpu::was_read());
    drop(sessions);
    let _ = fs::remove_dir_all(&home);
}
