use super::{BATCH, Message, Ordering, POLL, SNAPSHOT_EVERY, allowed_origins};
use std::{
    thread,
    time::{Duration, Instant},
};
use tungstenite::client::IntoClientRequest;

// v1a-38b: a flood of off-loop frames starts at most MAX_JOBS threads; a slot frees only when its reply is taken.
#[test]
fn a_frame_flood_starts_at_most_max_jobs_and_refuses_the_rest() {
    use super::{Jobs, MAX_JOBS};
    use std::sync::{Arc, Barrier, atomic::AtomicUsize};
    let mut jobs = Jobs::new(super::Lease::new(|| {}));
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Barrier::new(MAX_JOBS + 1));
    let mut refused = vec![];
    for id in 0..100 {
        let (started, gate) = (started.clone(), gate.clone());
        if let Some(out) = jobs.spawn(id, move || {
            started.fetch_add(1, Ordering::SeqCst);
            gate.wait();
            Ok(super::Reply::Ack)
        }) {
            refused.push(out);
        }
    }
    assert_eq!(refused.len(), 100 - MAX_JOBS);
    assert_eq!(
        refused[0]["response"]["Err"],
        "too many requests in flight; try again"
    );
    assert_eq!(refused[0]["id"], MAX_JOBS as u64);
    gate.wait();
    let until = Instant::now() + Duration::from_secs(5);
    let mut replies = vec![];
    while replies.len() < MAX_JOBS {
        assert!(Instant::now() < until, "replies missing");
        replies.extend(jobs.ready());
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(started.load(Ordering::SeqCst), MAX_JOBS);
    // Every slot is free again; a panicking job still answers and frees its slot.
    assert!(jobs.spawn(200, || panic!("job")).is_none());
    let until = Instant::now() + Duration::from_secs(5);
    let reply = loop {
        assert!(Instant::now() < until, "no reply from the panicking job");
        if let Some(r) = jobs.ready() {
            break r;
        }
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(reply["response"]["Err"], "request failed");
    assert_eq!(jobs.open, 0);
}

// Ticket 459: probes that fill their own places (a status or `--version` command held for seconds) never refuse a
// fast read on the same connection, and the probe lane stays bounded: one past `MAX_PROBE_JOBS` is refused.
#[test]
fn slow_probes_do_not_refuse_a_fast_read() {
    use super::MAX_PROBE_JOBS;
    let (mut ws, stopping, home) = window("probe-lane");
    let slow = home.join("slow-agent");
    std::fs::write(&slow, "#!/bin/sh\nsleep 1\necho 1.0.0\n").unwrap();
    std::fs::set_permissions(&slow, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    // The core runs one command check at a time, so these hold their places for 1 s, 2 s, ... 6 s.
    for id in 1..=MAX_PROBE_JOBS as u64 + 1 {
        let frame = serde_json::json!({"id": id, "request": {"op": "agent_command_check", "agent": "claude",
            "path": slow, "args": [], "env": []}});
        ws.send(Message::Text(frame.to_string().into())).unwrap();
    }
    let read = serde_json::json!({"id": 100, "request": {"op": "worktree", "operation": "list", "project": null,
        "path": null, "branch": null, "base": "HEAD", "label": ""}});
    ws.send(Message::Text(read.to_string().into())).unwrap();
    let sent = Instant::now();
    let busy = serde_json::json!({"Err": "too many requests in flight; try again"});
    let (mut fast, mut refused, mut checked) = (None, vec![], vec![]);
    // Every check answers before the test ends, so none holds the core's one check place for another test.
    while fast.is_none() || refused.is_empty() || checked.len() < MAX_PROBE_JOBS {
        assert!(
            sent.elapsed() < Duration::from_secs(40),
            "fast {fast:?}, refused {refused:?}, checked {checked:?}"
        );
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        match reply["id"].as_u64() {
            Some(100) => fast = Some((reply["response"].clone(), sent.elapsed())),
            Some(id) if reply["response"] == busy => refused.push(id),
            Some(id) if id <= MAX_PROBE_JOBS as u64 => {
                assert_eq!(
                    reply["response"]["Ok"]["check"]["version"], "1.0.0",
                    "{reply}"
                );
                checked.push(id);
            }
            _ => {}
        }
    }
    let (response, took) = fast.unwrap();
    assert!(response.get("Ok").is_some(), "the fast read: {response}");
    assert!(
        took < Duration::from_secs(1),
        "the fast read waited {took:?} behind the probes"
    );
    assert_eq!(refused, vec![MAX_PROBE_JOBS as u64 + 1]);
    stopping.store(true, Ordering::SeqCst);
}

// Codex note on lane w87: a folder check that never returns holds neither the frame loop (another request on the
// same connection answers at once) nor its own reply past the bound (that folder reads as offline).
#[test]
fn a_stalled_folder_check_does_not_hold_the_connection() {
    let _turn = crate::tree::CHECKS_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (mut ws, stopping, home) = window("folders-stall");
    let (stuck, fine) = (home.join("stuck"), home.join("fine"));
    for (id, dir) in [(1, &stuck), (2, &fine)] {
        std::fs::create_dir_all(dir).unwrap();
        let add = serde_json::json!({"id": id, "request": {"op": "tree_edit",
            "edit": {"op": "add", "project": dir, "added": true}}});
        ws.send(Message::Text(add.to_string().into())).unwrap();
    }
    let mut added = 0;
    while added < 2 {
        if let Ok(Message::Text(text)) = ws.read() {
            let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
            if matches!(reply["id"].as_u64(), Some(1 | 2)) {
                assert!(reply["response"]["Ok"].is_object(), "{reply}");
                added += 1;
            }
        }
    }
    crate::tree::STALLED.lock().unwrap().insert(stuck.clone());
    let folders = serde_json::json!({"id": 10, "request": {"op": "project_folders"}});
    ws.send(Message::Text(folders.to_string().into())).unwrap();
    let read = serde_json::json!({"id": 11, "request": {"op": "worktree", "operation": "list", "project": null,
        "path": null, "branch": null, "base": "HEAD", "label": ""}});
    ws.send(Message::Text(read.to_string().into())).unwrap();
    let sent = Instant::now();
    let (mut fast, mut states) = (None, None);
    while states.is_none() {
        assert!(sent.elapsed() < Duration::from_secs(20), "no folder states");
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        match reply["id"].as_u64() {
            Some(11) => fast = Some(sent.elapsed()),
            Some(10) => states = Some((reply["response"].clone(), sent.elapsed())),
            _ => {}
        }
    }
    crate::tree::STALLED.lock().unwrap().remove(&stuck);
    let took = fast.expect("the other request answered before the folder states");
    assert!(
        took < Duration::from_secs(1),
        "the other request waited {took:?}"
    );
    let (states, after) = states.unwrap();
    let of = |p: &std::path::Path| states["Ok"]["folders"][p.to_str().unwrap()].clone();
    assert_eq!(of(&stuck), "offline", "{states}");
    assert_eq!(of(&fine), "ok", "{states}");
    assert!(after >= crate::tree::FOLDER_CHECK_BOUND, "{after:?}");
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

// Lane w96: a Locate whose picked folder never answers does not hold the connection, and is refused after the bound.
#[test]
fn a_stalled_locate_check_does_not_hold_the_connection() {
    let _turn = crate::tree::CHECKS_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (mut ws, stopping, home) = window("locate-stall");
    let stuck = home.join("stuck");
    std::fs::create_dir_all(&stuck).unwrap();
    crate::tree::STALLED.lock().unwrap().insert(stuck.clone());
    let locate = serde_json::json!({"id": 10, "request": {"op": "project_locate",
        "from": home.join("gone"), "to": stuck}});
    ws.send(Message::Text(locate.to_string().into())).unwrap();
    let read = serde_json::json!({"id": 11, "request": {"op": "worktree", "operation": "list", "project": null,
        "path": null, "branch": null, "base": "HEAD", "label": ""}});
    ws.send(Message::Text(read.to_string().into())).unwrap();
    let sent = Instant::now();
    let (mut fast, mut located) = (None, None);
    while located.is_none() {
        assert!(sent.elapsed() < Duration::from_secs(20), "no locate answer");
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        match reply["id"].as_u64() {
            Some(11) => fast = Some(sent.elapsed()),
            Some(10) => located = Some((reply["response"].clone(), sent.elapsed())),
            _ => {}
        }
    }
    crate::tree::STALLED.lock().unwrap().remove(&stuck);
    let took = fast.expect("the other request answered before the locate");
    assert!(
        took < Duration::from_secs(1),
        "the other request waited {took:?}"
    );
    let (located, after) = located.unwrap();
    assert!(
        located["Err"].as_str().unwrap().contains("did not answer"),
        "{located}"
    );
    assert!(after >= crate::tree::FOLDER_CHECK_BOUND, "{after:?}");
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

// ticket 113: the user-commands read is a job; a slow read does not hold the frame loop.
#[test]
fn user_commands_not_on_frame_loop() {
    use super::{Jobs, dispatch_user_commands};
    use crate::api::AgentKind;
    use std::sync::{Arc, Barrier};
    let mut jobs = Jobs::new(super::Lease::new(|| {}));
    let gate = Arc::new(Barrier::new(2));
    let held = gate.clone();
    let refused = dispatch_user_commands(&mut jobs, 7, AgentKind::Claude, move |_| {
        held.wait(); // the read, blocked until the test lets it finish
        Ok(super::Reply::UserCommands { rows: vec![] })
    });
    // This call returned while the read is still blocked, and nothing is ready yet.
    assert!(refused.is_none());
    assert!(jobs.ready().is_none());
    gate.wait();
    let until = Instant::now() + Duration::from_secs(5);
    let reply = loop {
        assert!(Instant::now() < until, "no reply from the job");
        if let Some(r) = jobs.ready() {
            break r;
        }
        thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["response"]["Ok"]["type"], "user_commands");
}

#[test]
fn usage_op_off_frame_loop() {
    use super::{Jobs, dispatch_session_context};
    let mut jobs = Jobs::new(super::Lease::new(|| {}));
    let (release, held) = std::sync::mpsc::channel();
    assert!(
        dispatch_session_context(&mut jobs, 7, move || {
            let _ = held.recv_timeout(Duration::from_secs(2));
            Ok(super::Reply::Unknown)
        })
        .is_none()
    );
    assert!(jobs.spawn(8, || Ok(super::Reply::Ack)).is_none());
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(
            Instant::now() < until,
            "another request blocked behind the read"
        );
        if let Some(reply) = jobs.ready() {
            assert_eq!(reply["id"], 8);
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    release.send(()).unwrap();
}

// Q9 psn-J12-5: the tree's burst of sub-agent reads queues behind a read the volume holds; none is refused, none
// holds the frame loop, and they answer in order once the read ends.
#[test]
fn subagent_reads_queue_off_the_frame_loop() {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    let reads = super::KidReads::start(super::Lease::new(|| {}), move |id, _| {
        if id == "slow" {
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(5));
        }
        Ok(super::Reply::Ack)
    })
    .unwrap();
    assert!(reads.ask(1, "slow".into(), None).is_none());
    for id in 2..12 {
        assert!(
            reads.ask(id, format!("s{id}"), None).is_none(),
            "{id} refused"
        );
    }
    thread::sleep(Duration::from_millis(50));
    assert!(reads.ready().is_none(), "nothing passes the held read");
    release.send(()).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let mut ids = vec![];
    while ids.len() < 11 {
        assert!(Instant::now() < until, "replies missing: {ids:?}");
        ids.extend(reads.ready().map(|r| r["id"].as_u64().unwrap()));
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(ids, (1..12).collect::<Vec<_>>());
}

// v1a-13 r2: eviction, on real loopback sockets; no timing is measured.
mod pending {
    use super::super::{MAX_HANDSHAKES, Pending};
    use std::{
        io::{ErrorKind, Read, Write},
        net::{TcpListener, TcpStream},
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    /// `MAX_HANDSHAKES` accepted sockets in the list, oldest first, with their client ends.
    fn full() -> (Pending, Vec<TcpStream>, Vec<TcpStream>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut p = Pending::default();
        let (mut clients, mut servers) = (vec![], vec![]);
        for _ in 0..MAX_HANDSHAKES {
            clients.push(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
            let (s, _) = listener.accept().unwrap();
            assert!(!p.make_room().unwrap());
            p.add(&s).unwrap();
            servers.push(s);
        }
        (p, clients, servers)
    }
    /// The client sends its whole request; returns once the server end can see it (still unread).
    fn send_request(client: &mut TcpStream, server: &TcpStream) {
        client
            .write_all(b"GET /ws HTTP/1.1\r\nHost: x\r\n\r\n")
            .unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let mut byte = [0u8; 1];
        server.set_nonblocking(true).unwrap();
        while !matches!(server.peek(&mut byte), Ok(n) if n > 0) {
            assert!(Instant::now() < until, "request never arrived");
            std::thread::sleep(Duration::from_millis(1));
        }
        server.set_nonblocking(false).unwrap();
    }
    fn closed(client: &mut TcpStream) -> bool {
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        // v1a-21: a read timeout means the socket is still open, not closed.
        match client.read(&mut [0u8; 1]) {
            Ok(n) => n == 0,
            Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
        }
    }
    fn open(client: &mut TcpStream) -> bool {
        client.set_nonblocking(true).unwrap();
        matches!(client.read(&mut [0u8; 1]), Err(e) if e.kind() == ErrorKind::WouldBlock)
    }

    #[test]
    fn the_17th_socket_evicts_the_oldest_that_sent_nothing() {
        let (mut p, mut clients, servers) = full();
        // The oldest socket is the owner's: its request is in, its thread has not read it yet.
        send_request(&mut clients[0], &servers[0]);
        assert_eq!(p.make_room(), Ok(true));
        // v1a-21: each message states the condition its assert checks.
        assert!(
            closed(&mut clients[1]),
            "the oldest silent socket is closed"
        );
        assert!(open(&mut clients[0]), "the owner's socket stays open");
        for c in &mut clients[2..] {
            assert!(open(c));
        }
        assert_eq!(p.list.len(), MAX_HANDSHAKES - 1);
    }

    #[test]
    fn a_socket_that_sent_its_request_is_never_evicted() {
        let (mut p, mut clients, servers) = full();
        for (c, s) in clients.iter_mut().zip(&servers) {
            send_request(c, s);
        }
        // Every pending socket is waiting for its thread: the newcomer waits instead.
        assert_eq!(p.make_room(), Err(()));
        for c in &mut clients {
            assert!(open(c));
        }
    }

    #[test]
    fn a_handshake_whose_request_was_read_leaves_the_list() {
        let (mut p, _clients, _servers) = full();
        p.list[3].0.store(true, Ordering::SeqCst);
        assert_eq!(p.make_room(), Ok(false), "a freed place needs no eviction");
        assert_eq!(p.list.len(), MAX_HANDSHAKES - 1);
    }
}
// v1a-27 S1: count this core home's registry locks and passes independently of other fixtures.
// Phase 1: session B, which the window does not
// watch, streams for 1 s; a loop woken into the registry by each read counts far more locks than the resyncs
// allow, and an unbatched loop far more passes. Phase 2: the watched session A streams for 1 s; batching keeps
// the loop at one output pass per `BATCH`.
#[test]
fn a_window_takes_the_registry_only_for_output_it_watches_and_once_per_batch() {
    use crate::{api::StartSession, sessions::Sessions};
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("wake-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let start = |script: &str| {
        let mut r = registry.lock().unwrap();
        let mut launch = r
            .launch(StartSession {
                account: None,
                kind: crate::api::AgentKind::Shell,
                project: home.clone(),
                worktree: false,
                label: String::new(),
                args: vec!["/usr/bin/perl".into(), "-e".into(), script.into()],
                model: None,
                effort: None,
                resume: None,
                permission_mode: None,
            })
            .prepare()
            .unwrap();
        let session = r.start(&launch).unwrap();
        launch.committed = true;
        session.id
    };
    let done = |id: &str| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let Ok(crate::api::Reply::Output { data, .. }) = registry.lock().unwrap().output(id, 0)
            else {
                panic!("read failed")
            };
            if data.windows(4).any(|w| w == b"DONE") {
                return;
            }
            assert!(Instant::now() < until, "{id} did not finish");
            thread::sleep(Duration::from_millis(20));
        }
    };
    // Each waits for its line on stdin, so nothing streams before the phase begins.
    let a = start(
        r#"use Time::HiRes qw(time); $|=1; <STDIN>; my $t=time+1; print "a" x 100, "\n" while time<$t; print "DO", "NE\n"; sleep 600"#,
    );
    let b = start(
        r#"use Time::HiRes qw(time); $|=1; <STDIN>; my $t=time+1; print "b" x 100, "\n" while time<$t; print "DO", "NE\n"; sleep 600"#,
    );
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let (mut ws, _) = tungstenite::connect(req).unwrap();
    ws.send(Message::Text(
        serde_json::json!({"id":1,"watch":a,"after":0})
            .to_string()
            .into(),
    ))
    .unwrap();
    // The replay frame for A: the watch is live.
    while !matches!(ws.read().unwrap(), Message::Binary(_)) {}
    let feed = |id: &str| {
        let request = crate::api::Request::Chat(crate::api::ChatReq::SendText {
            id: id.into(),
            text: "go\n".into(),
            composer: false,
            unheard: false,
            seen: vec![],
        });
        registry.lock().unwrap().handle(request).unwrap();
    };
    let counts = super::output_counts(&home);
    let locks = || counts.locks.load(Ordering::SeqCst);
    let passes = || counts.passes.load(Ordering::SeqCst);
    let (before, passed, at) = (locks(), passes(), Instant::now());
    feed(&b);
    done(&b);
    let (unwatched, quiet) = (locks() - before, at.elapsed());
    let unwatched_passes = passes() - passed;
    // A reader drains the window so its sends never block.
    let reading = Arc::new(AtomicBool::new(true));
    let reader = {
        let reading = reading.clone();
        if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_mut() {
            s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        }
        thread::spawn(move || {
            while reading.load(Ordering::SeqCst) {
                let _ = ws.read();
            }
        })
    };
    let (before, at) = (locks(), Instant::now());
    feed(&a);
    done(&a);
    let (watched, streamed) = (locks() - before, at.elapsed());
    reading.store(false, Ordering::SeqCst);
    reader.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    let _ = registry.lock().unwrap().stop();
    let _ = std::fs::remove_dir_all(&home);
    eprintln!(
        "v1a-27 output-pass registry locks: B unwatched {unwatched} ({unwatched_passes} passes) in {quiet:?}, A watched {watched} in {streamed:?}"
    );
    // Resyncs alone run once per SNAPSHOT_EVERY; the slack covers the done() polls' 20 ms granularity.
    let resyncs = |d: Duration| (d.as_millis() / SNAPSHOT_EVERY.as_millis()) as u64 + 5;
    assert!(
        unwatched <= resyncs(quiet),
        "{unwatched} locks for unwatched output in {quiet:?}"
    );
    // Each pass follows a wake (at most one per BATCH) or an idle tick (POLL).
    let ticks = |d: Duration| (d.as_millis() / POLL.as_millis()) as u64;
    let batches = |d: Duration| (d.as_millis() / BATCH.as_millis()) as u64;
    assert!(
        unwatched_passes <= batches(quiet) + ticks(quiet) + 5,
        "{unwatched_passes} passes for unwatched output in {quiet:?}"
    );
    let batches = batches(streamed);
    assert!(
        watched <= batches + resyncs(streamed),
        "{watched} passes in {streamed:?}"
    );
}

// An open window on an idle core sleeps until there is work: its loop and the browser supervisor each wake at most a
// few times a second. (Output wakes are process-wide; nextest runs it in its own process, where every round is quiet.)
#[test]
fn an_idle_window_and_browser_supervisor_wake_rarely() {
    let (mut ws, stopping, home) = window("idle-wakes");
    // The window's first pushes, then past the loop's active period after connecting.
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
    }
    let settle = Instant::now() + Duration::from_secs(3);
    while Instant::now() < settle {
        let _ = ws.read();
    }
    let counts = super::output_counts(&home);
    let browser = super::browser::of(&home);
    let passes = || counts.passes.load(Ordering::SeqCst);
    let supervised = || browser.wakes.load(Ordering::SeqCst);
    // Output of other tests in this process (plain `cargo test`) wakes every window: such a round is measured again.
    let mut rounds = 0;
    let (window_rate, browser_rate, quiet) = loop {
        rounds += 1;
        let woken = || {
            crate::pty::output_seq() + crate::pty::RINGS.load(Ordering::SeqCst) // output and other wakes
        };
        let seq = woken();
        thread::sleep(Duration::from_millis(2500)); // past the loop's active period after any earlier output
        let (p, b, at) = (passes(), supervised(), Instant::now());
        thread::sleep(Duration::from_secs(4));
        let secs = at.elapsed().as_secs_f64();
        let quiet = woken() == seq;
        if quiet || rounds == 4 {
            break (
                (passes() - p) as f64 / secs,
                (supervised() - b) as f64 / secs,
                quiet,
            );
        }
    };
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    eprintln!(
        "idle wakes per second: window loop {window_rate:.1}, browser supervisor {browser_rate:.1} (quiet: {quiet})"
    );
    assert!(
        !quiet || window_rate <= 3.0,
        "the idle window loop woke {window_rate:.1} times a second"
    );
    assert!(
        browser_rate <= 3.0,
        "the idle browser supervisor woke {browser_rate:.1} times a second"
    );
}

// Idle CPU: a window whose frames change nothing (the Mac window's once-a-second `queue_connect`, here four a second)
// builds and serialises no snapshot for them; with nothing changed it builds one a `SNAPSHOT_FORCE` at most.
#[test]
fn an_idle_window_builds_no_snapshot_for_frames_that_change_nothing() {
    let (mut ws, stopping, home) = window("idle-builds");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    }
    let counts = super::output_counts(&home);
    let builds = || counts.builds.load(Ordering::SeqCst);
    let woken = || crate::pty::output_seq() + crate::pty::RINGS.load(Ordering::SeqCst);
    let mut rounds = 0;
    let (rate, quiet) = loop {
        rounds += 1;
        let seq = woken();
        let settle = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < settle {
            let _ = ws.read();
        }
        let (b, at) = (builds(), Instant::now());
        let mut id = 1;
        while at.elapsed() < Duration::from_secs(4) {
            id += 1;
            let beat = serde_json::json!({"id": id, "request": {"op": "queue_connect"}});
            ws.send(Message::Text(beat.to_string().into())).unwrap();
            let next = Instant::now() + Duration::from_millis(250);
            while Instant::now() < next {
                let _ = ws.read();
            }
        }
        let rate = (builds() - b) as f64 / at.elapsed().as_secs_f64();
        let quiet = woken() == seq;
        if quiet || rounds == 4 {
            break (rate, quiet);
        }
    };
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    eprintln!("idle snapshot builds per second with 4 frames a second: {rate:.1} (quiet: {quiet})");
    assert!(
        !quiet || rate <= 1.5,
        "the idle window built {rate:.1} snapshots a second"
    );
}

#[test]
fn snapshot_pushes_on_keep_awake_change() {
    let (mut ws, stopping, home) = window("keep-awake-push");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
    }
    // Drain the initial snapshot.
    let drain = Instant::now();
    while drain.elapsed() < Duration::from_millis(500) {
        let _ = ws.read();
    }
    let prev = crate::keep_awake::set_held_for_test(true);
    let mut saw_true = false;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        if let Ok(Message::Text(txt)) = ws.read()
            && txt.contains("\"event\":\"snapshot\"")
            && txt.contains("\"keep_awake_held\":true")
        {
            saw_true = true;
            break;
        }
    }
    crate::keep_awake::set_held_for_test(prev);
    let mut saw_off = false;
    if !prev {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if let Ok(Message::Text(txt)) = ws.read()
                && txt.contains("\"event\":\"snapshot\"")
                && !txt.contains("\"keep_awake_held\":true")
            {
                saw_off = true;
                break;
            }
        }
    } else {
        saw_off = true;
    }
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    assert!(saw_true, "turning keep_awake_held on must push a snapshot");
    assert!(saw_off, "turning keep_awake_held off must push a snapshot");
}

#[test]
fn window_ws_renews_queue_lease_while_open_and_stops_on_close() {
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ws-queue-lease-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let mut ws = connect(port, &token);
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
    }
    let beat = serde_json::json!({"id": 1, "request": {"op": "queue_connect"}});
    ws.send(Message::Text(beat.to_string().into())).unwrap();
    let started = Instant::now();
    let mut acked = false;
    while started.elapsed() < Duration::from_secs(2) {
        if let Ok(Message::Text(txt)) = ws.read()
            && txt.contains("\"id\":1")
        {
            acked = true;
            break;
        }
    }
    assert!(acked, "queue_connect must be acknowledged");
    // Wait past the 3 s base lease without sending another page beat: the open WS idle pass keeps it alive.
    thread::sleep(Duration::from_millis(3600));
    let alive = registry
        .lock()
        .unwrap()
        .queue
        .begin_hook("ws-alive", crate::queue::now_ms());
    assert!(
        alive,
        "open window WS must renew the 3 s lease across a 4 s page beat"
    );
    // Closing the WS stops renewal immediately, so the 3 s lease expires on time (never 12 s).
    let _ = ws.close(None);
    drop(ws);
    let closed = Instant::now();
    let mut expired = false;
    while closed.elapsed() < Duration::from_secs(4) {
        if !registry
            .lock()
            .unwrap()
            .queue
            .begin_hook("ws-closed", crate::queue::now_ms())
        {
            expired = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    assert!(
        expired,
        "closing the window WS must stop renewing the 3 s lease within 4 s"
    );
}

/// v1a-55: a core with no sessions and one authenticated window on it; the core stops when `stopping` is set.
fn window(
    name: &str,
) -> (
    tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    std::path::PathBuf,
) {
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry, stopping.clone()).unwrap();
    (connect(port, &token), stopping, home)
}

/// What the window gets for `frame`.
pub(crate) fn window_answer(
    registry: &super::remote_tab::Registry,
    home: &std::path::Path,
    frame: serde_json::Value,
) -> serde_json::Value {
    super::answer(
        serde_json::from_value(frame).unwrap(),
        registry,
        &std::sync::atomic::AtomicBool::new(false),
        &mut Default::default(),
        home,
        Some(&super::layout::Window::open(home)),
        &mut super::layout::stamp(home),
        &crate::queue::view::Device::MAC,
    )
}

pub(crate) fn connect(
    port: u16,
    token: &str,
) -> tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>> {
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", "tauri://localhost".parse().unwrap());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let (ws, _) = tungstenite::connect(req).unwrap();
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
    }
    ws
}

/// V2.5-17 r2: a request beside `layout_feed` is refused, and the socket stays the window layout commands go to.
#[test]
fn layout_feed_with_request_refused() {
    let (mut ws, stopping, home) = window("layout-feed-request");
    let frame = r#"{"id":1,"layout_feed":true,"request":{"op":"list"}}"#;
    ws.send(Message::Text(frame.into())).unwrap();
    let reply = loop {
        let Message::Text(text) = ws.read().unwrap() else {
            continue;
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if v["id"] == 1 {
            break v;
        }
    };
    let forward = {
        let home = home.clone();
        std::thread::spawn(move || {
            super::layout::forward(&home, vec!["add".into(), "board".into()])
        })
    };
    let seq = loop {
        let Ok(Message::Text(text)) = ws.read() else {
            break None;
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if v["event"] == "layout_command" {
            break v["seq"].as_u64();
        }
    };
    if let Some(seq) = seq {
        let done = serde_json::json!({"id":2,"layout_done":seq,"text":"add board"});
        ws.send(Message::Text(done.to_string().into())).unwrap();
    }
    let result = forward.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(reply["response"]["Err"], "layout_feed takes no request");
    assert_eq!(result, Ok("add board".into()));
}

/// `browser_taken` is refused over WebSocket (`served before dispatch`) on both normal
/// owner-window and `layout_feed` connections without ending active leases, and all other
/// `BrowserReq` verbs return `"browser verbs run only on the owner socket"` without panicking.
#[test]
fn ws_browser_taken_is_refused_and_preserves_active_lease() {
    let (mut ws, stopping, home) = window("ws-browser-taken");
    // Grant an active browser lease for space "s1".
    let now = crate::queue::now_ms();
    crate::browser::step::give_lease_for_test(&home, "s1", "example.com", now);
    assert!(
        crate::browser::step::lease_of(&home, "s1", now).is_some(),
        "precondition: lease must be active"
    );

    let read_reply = |ws: &mut tungstenite::WebSocket<
        tungstenite::stream::MaybeTlsStream<std::net::TcpStream>,
    >,
                      id: u64| {
        loop {
            let Message::Text(text) = ws.read().unwrap() else {
                continue;
            };
            let v: serde_json::Value = serde_json::from_str(&text).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    };

    // 1. Regular owner-window WS: browser_taken must be refused and lease must stay active.
    ws.send(Message::Text(
        r#"{"id":10,"request":{"op":"browser_taken","space":"s1"}}"#.into(),
    ))
    .unwrap();
    let r1 = read_reply(&mut ws, 10);
    assert_eq!(r1["response"]["Err"], "served before dispatch");
    assert!(
        crate::browser::step::lease_of(&home, "s1", crate::queue::now_ms()).is_some(),
        "WS browser_taken must not end an active lease"
    );

    // 2. Other BrowserReq verbs over WS must return the explicit refusal without panicking.
    ws.send(Message::Text(
        r#"{"id":11,"request":{"op":"browser_next"}}"#.into(),
    ))
    .unwrap();
    let r2 = read_reply(&mut ws, 11);
    assert_eq!(
        r2["response"]["Err"],
        "browser verbs run only on the owner socket"
    );

    // 3. Layout-feed WS connection: browser_taken must still be refused and preserve lease.
    ws.send(Message::Text(r#"{"id":12,"layout_feed":true}"#.into()))
        .unwrap();
    let _ = read_reply(&mut ws, 12);
    ws.send(Message::Text(
        r#"{"id":13,"request":{"op":"browser_taken","space":"s1"}}"#.into(),
    ))
    .unwrap();
    let r3 = read_reply(&mut ws, 13);
    assert_eq!(r3["response"]["Err"], "served before dispatch");
    assert!(
        crate::browser::step::lease_of(&home, "s1", crate::queue::now_ms()).is_some(),
        "layout_feed WS browser_taken must not end an active lease"
    );

    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

/// V2.5-17: the chat feed's socket is the newest, but a layout command still goes to the window that answers.
#[test]
fn layout_command_reaches_window() {
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("layout-feed-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry, stopping.clone()).unwrap();
    let mut main = connect(port, &token);
    main.read().unwrap(); // the layout event: the main socket is being served
    let mut feed = connect(port, &token);
    feed.send(Message::Text(r#"{"id":1,"layout_feed":true}"#.into()))
        .unwrap();
    // Its ack: the core has handled the frame. The feed's first message is the layout event every window gets on
    // connect, which can come before the frame is handled; taking it for the ack let the command go to the feed.
    loop {
        let Message::Text(text) = feed.read().unwrap() else {
            continue;
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if v["id"] == 1 {
            assert_eq!(v["response"]["Ok"]["type"], "ack", "{v}");
            break;
        }
    }
    let forward = {
        let home = home.clone();
        std::thread::spawn(move || {
            super::layout::forward(&home, vec!["add".into(), "board".into()])
        })
    };
    let seq = loop {
        let Ok(Message::Text(text)) = main.read() else {
            break None;
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if v["event"] == "layout_command" {
            break v["seq"].as_u64();
        }
    };
    if let Some(seq) = seq {
        let done = serde_json::json!({"id":2,"layout_done":seq,"text":"add board"});
        main.send(Message::Text(done.to_string().into())).unwrap();
    }
    let result = forward.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    drop(feed);
    let _ = std::fs::remove_dir_all(&home);
    assert_eq!(result, Ok("add board".into()));
}

// v1a-55: the core answers a window's Close with its own before ending the TCP stream (a clean close).
#[test]
fn close_frame_answered_before_eof() {
    let (mut ws, stopping, home) = window("close-answered");
    ws.close(None).unwrap();
    let answered = loop {
        match ws.read() {
            Ok(Message::Close(_)) => break true,
            Ok(_) => {}
            // The stream ended (or reset) before the core's Close frame.
            Err(_) => break false,
        }
    };
    stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    assert!(answered, "the core's Close frame arrives before EOF");
}

// v1a-55: a peer that sends Close and never reads cannot hold the connection thread. Once the core has read the
// Close, the peer's receive window and the core's send buffer are filled, so the reply cannot go; the write
// timeout ends the flush. (Filled before the Close, the peer's Close segment would reopen the window.) A raw
// stream with a short timeout stands in for `serve`'s `Deadline`, whose writes pass through to the socket and its
// WRITE_TIMEOUT; this proves the reply is not retried, not that `connection()` exits.
#[test]
fn close_peer_not_reading_bounded() {
    use std::io::{ErrorKind, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut peer = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (core, _) = listener.accept().unwrap();
    let bound = Duration::from_millis(200);
    core.set_write_timeout(Some(bound)).unwrap();
    core.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    // A masked Close frame with no payload, as a client sends it.
    peer.write_all(&[0x88, 0x80, 1, 2, 3, 4]).unwrap();
    let mut ws =
        tungstenite::WebSocket::from_raw_socket(core, tungstenite::protocol::Role::Server, None);
    assert!(matches!(ws.read(), Ok(Message::Close(_))));
    // Filled until a blocking one-byte write, the kind the reply makes, times out: however slowly the stack
    // settles or the buffers grow, the reply then finds no room.
    let core = ws.get_mut();
    let chunk = [0u8; 64 << 10];
    let (mut filled, until) = (0, Instant::now() + Duration::from_secs(20));
    loop {
        assert!(
            Instant::now() < until,
            "buffers still taking bytes after {filled}"
        );
        core.set_nonblocking(true).unwrap();
        for size in [chunk.len(), 4096, 64, 1] {
            loop {
                match core.write(&chunk[..size]) {
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) => panic!("{e}"),
                }
            }
        }
        core.set_nonblocking(false).unwrap();
        match core.write(&chunk[..1]) {
            Ok(n) => filled += n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(filled >= 64 << 10, "only {filled} bytes filled");
    let (done, result) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(super::close_reply(&mut ws));
    });
    // No retry: one timed-out write ends the reply, well inside 5 s.
    let reply = result
        .recv_timeout(Duration::from_secs(5))
        .expect("the connection thread is still held 5 s after the Close");
    assert!(reply.is_err(), "the reply could not be written: {reply:?}");
    drop(peer);
}
#[test]
fn opaque_origins_cannot_be_allowlisted() {
    let o = allowed_origins(Some("null, file, http://127.0.0.1:4173 ,"));
    assert_eq!(
        o,
        [
            "tauri://localhost",
            "http://tauri.localhost",
            "http://127.0.0.1:4173"
        ]
    );
}
// Ticket 39: the window's hand-off answers a stopping core as the owner socket does, before it looks up any
// session (none starts, so the count stays 0).
#[test]
fn http_handoff_refused_while_stopping() {
    use crate::sessions::Sessions;
    use std::sync::{Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("http-handoff-stopping-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = std::sync::Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let frame = serde_json::from_value(serde_json::json!({
        "id": 7,
        "request": {"op": "handoff_send", "from": "a-session", "to": "codex", "text": "go on"},
    }))
    .unwrap();
    let out = super::answer(
        frame,
        &registry,
        &AtomicBool::new(true),
        &mut Default::default(),
        &home,
        Some(&super::layout::Window::open(&home)),
        &mut super::layout::stamp(&home),
        &crate::queue::view::Device::MAC,
    );
    assert_eq!(out["response"]["Err"], "core is stopping", "{out}");
    let count = match registry
        .lock()
        .unwrap()
        .handle(crate::api::Request::Session(
            crate::api::SessionReq::Snapshot,
        )) {
        Ok(crate::api::Reply::Snapshot { sessions, .. }) => sessions.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!(count, 0);
    let _ = std::fs::remove_dir_all(&home);
}

/// Q9 en-b-J6-2, en-b-J7-1: the window's `request` stalls in a disk read, as on a hung network mount (`stall` puts
/// the hook on the asking thread). While it stalls, a snapshot from another thread is still answered. Returns
/// whether it was, and the stalled request's answer once released.
fn snapshot_answered_while_stalled(
    name: &str,
    stall: fn(Box<dyn FnOnce()>),
    request: impl FnOnce(&std::path::Path) -> serde_json::Value + Send,
) -> (
    bool,
    serde_json::Value,
    std::sync::Arc<std::sync::Mutex<crate::sessions::Sessions>>,
    std::path::PathBuf,
) {
    use std::sync::{Mutex, atomic::AtomicBool, mpsc};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("http-stall-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = std::sync::Arc::new(Mutex::new(crate::sessions::Sessions::open(&home).unwrap()));
    let (stalled, in_read) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let (answered, out) = thread::scope(|s| {
        // Owned here, so a failed wait below drops it and the stalled read ends instead of hanging the scope.
        let release = release;
        let (registry, home) = (&registry, &home);
        let asking = s.spawn(move || {
            stall(Box::new(move || {
                stalled.send(()).unwrap();
                let _ = gate.recv();
            }));
            let frame =
                serde_json::from_value(serde_json::json!({ "id": 1, "request": request(home) }))
                    .unwrap();
            super::answer(
                frame,
                registry,
                &AtomicBool::new(false),
                &mut Default::default(),
                home,
                Some(&super::layout::Window::open(home)),
                &mut super::layout::stamp(home),
                &crate::queue::view::Device::MAC,
            )
        });
        in_read
            .recv_timeout(Duration::from_secs(30))
            .expect("the request reached its disk read");
        let (tx, rx) = mpsc::channel();
        s.spawn(move || {
            tx.send(
                registry
                    .lock()
                    .unwrap()
                    .handle(crate::api::Request::Session(
                        crate::api::SessionReq::Snapshot,
                    ))
                    .is_ok(),
            )
        });
        // 30 s: a starved host must not read as the lock being held again (the bug waits forever).
        let answered = rx.recv_timeout(Duration::from_secs(30)) == Ok(true);
        release.send(()).unwrap();
        (answered, asking.join().unwrap())
    });
    (answered, out, registry, home)
}

// Q9 en-b-J6-2: a project folder added to the tree is checked on disk off the registry lock.
#[test]
fn tree_add_folder_check_holds_no_registry_lock() {
    let (answered, out, registry, home) = snapshot_answered_while_stalled(
        "tree-add",
        |hook| crate::tree::IN_DISK_CHECK.set(Some(hook)),
        |home| serde_json::json!({ "op": "tree_edit", "edit": { "op": "add", "project": home, "added": true } }),
    );
    assert!(answered, "a snapshot waited on the folder check");
    assert!(out["response"]["Ok"].is_object(), "{out}");
    drop(registry);
    let _ = std::fs::remove_dir_all(&home);
}

// Ticket 1040: a Locate's picked folder is checked on disk off the registry lock, as an added one.
#[test]
fn project_locate_folder_check_holds_no_registry_lock() {
    let (answered, out, registry, home) = snapshot_answered_while_stalled(
        "project-locate",
        |hook| crate::tree::IN_DISK_CHECK.set(Some(hook)),
        |home| serde_json::json!({ "op": "project_locate", "from": "/nowhere/old", "to": home }),
    );
    assert!(answered, "a snapshot waited on the folder check");
    assert_eq!(out["response"]["Err"], "unknown project", "{out}");
    drop(registry);
    let _ = std::fs::remove_dir_all(&home);
}

// Closing the last session of a project checks folder state off the registry lock so a stalled mount
// never blocks concurrent snapshots or other requests.
#[test]
fn session_close_folder_check_holds_no_registry_lock() {
    use std::sync::{Mutex, atomic::AtomicBool, mpsc};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("http-stall-close-{}", std::process::id()));
    let project = std::env::temp_dir().join(format!("nunchiro-close-stall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&project);
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let home = home.canonicalize().unwrap();
    let project = project.canonicalize().unwrap();
    let registry = std::sync::Arc::new(Mutex::new(crate::sessions::Sessions::open(&home).unwrap()));
    let start = crate::api::StartSession {
        account: None,
        kind: crate::api::AgentKind::Shell,
        project: project.clone(),
        worktree: false,
        label: "close stall".into(),
        args: vec!["/bin/cat".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = registry
        .lock()
        .unwrap()
        .launch_as(None, start, false)
        .unwrap()
        .owner_start();
    let mut launch = launch.prepare().unwrap();
    let id = registry.lock().unwrap().start(&launch).unwrap().id;
    launch.committed = true;

    let (stalled, in_read) = mpsc::channel();
    let (release, gate) = mpsc::channel::<()>();
    let (answered, out) = thread::scope(|s| {
        let release = release;
        let (registry, home, id) = (&registry, &home, &id);
        let closing = s.spawn(move || {
            crate::tree::IN_DISK_CHECK.set(Some(Box::new(move || {
                stalled.send(()).unwrap();
                let _ = gate.recv();
            })));
            let frame = serde_json::from_value(serde_json::json!({
                "id": 1,
                "request": { "op": "close", "id": id }
            }))
            .unwrap();
            super::answer(
                frame,
                registry,
                &AtomicBool::new(false),
                &mut Default::default(),
                home,
                Some(&super::layout::Window::open(home)),
                &mut super::layout::stamp(home),
                &crate::queue::view::Device::MAC,
            )
        });
        in_read
            .recv_timeout(Duration::from_secs(30))
            .expect("close reached its off-lock folder check");
        let (tx, rx) = mpsc::channel();
        s.spawn(move || {
            tx.send(
                registry
                    .lock()
                    .unwrap()
                    .handle(crate::api::Request::Session(
                        crate::api::SessionReq::Snapshot,
                    ))
                    .is_ok(),
            )
        });
        let answered = rx.recv_timeout(Duration::from_secs(30)) == Ok(true);
        release.send(()).unwrap();
        (answered, closing.join().unwrap())
    });
    assert!(answered, "a snapshot waited on close's folder check");
    assert!(out["response"]["Ok"].is_object(), "{out}");
    drop(registry);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&project);
}

// Q9 en-b-J7-1: a Codex start reads its sandbox config while it is prepared, off the registry lock.
#[test]
fn codex_start_sandbox_read_holds_no_registry_lock() {
    use crate::api::AgentKind;
    use std::os::unix::fs::PermissionsExt;
    let (answered, out, registry, home) = snapshot_answered_while_stalled(
        "codex-start",
        |hook| crate::codex_sandbox::IN_READ.set(Some(hook)),
        |home| {
            // An approved fake `codex` that answers --version and then reads stdin. Ticket 1150: and says yes
            // when the core asks it, before the start, whether it runs the outward hook.
            let codex = home.join("codex");
            let fixture = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/codex-app-server"
            );
            let script = format!(
                "#!/bin/sh\n[ \"$1\" != app-server ] || exec '{fixture}'\n[ \"$1\" = --version ] && {{ echo 'codex-cli 0.161.0'; exit 0; }}\nexec cat >/dev/null\n"
            );
            std::fs::write(&codex, script).unwrap();
            std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o700)).unwrap();
            let path = codex.to_str().unwrap().to_string();
            let check =
                crate::approval::command_check(home, AgentKind::Codex, path, vec![], vec![])
                    .unwrap();
            crate::approval::command_grant(home, AgentKind::Codex, check.hash.as_deref().unwrap())
                .unwrap();
            serde_json::json!({ "op": "start", "session": {
                "kind": "codex", "project": home, "args": ["-s", "read-only"], "model": null, "effort": null, "resume": null,
            } })
        },
    );
    assert!(answered, "a snapshot waited on the Codex sandbox read");
    assert_eq!(out["response"]["Ok"]["type"], "started", "{out}");
    let _ = std::sync::Arc::into_inner(registry)
        .unwrap()
        .into_inner()
        .unwrap()
        .handle(crate::api::Request::Stop);
    let _ = std::fs::remove_dir_all(&home);
}

/// The window and the paired browser reach the core over this socket: a composer send typed there is the user's own
/// words, heard by the project notes (`Sessions::handle_heard`), as the owner socket's is.
#[test]
fn a_composer_send_over_the_window_socket_is_heard_by_the_notes() {
    use std::sync::{Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("http-composer-heard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let registry = std::sync::Arc::new(Mutex::new(crate::sessions::Sessions::open(&home).unwrap()));
    let start = crate::api::StartSession {
        account: None,
        kind: crate::api::AgentKind::Shell,
        project: home.clone(),
        worktree: false,
        label: "Settings search".into(),
        args: vec!["/bin/cat".into()],
        model: None,
        effort: None,
        resume: None,
        permission_mode: None,
    };
    let launch = registry
        .lock()
        .unwrap()
        .launch_as(None, start, false)
        .unwrap()
        .owner_start();
    let mut launch = launch.prepare().unwrap();
    let id = registry.lock().unwrap().start(&launch).unwrap().id;
    launch.committed = true;
    let words = "index every settings row by its label first";
    let frame = serde_json::from_value(serde_json::json!({
        "id": 3,
        "request": {"op": "send_text", "id": id, "text": format!("{words}\r"), "composer": true, "seen": []},
    }))
    .unwrap();
    let out = super::answer(
        frame,
        &registry,
        &AtomicBool::new(false),
        &mut Default::default(),
        &home,
        Some(&super::layout::Window::open(&home)),
        &mut super::layout::stamp(&home),
        &crate::queue::view::Device::MAC,
    );
    assert!(out["response"]["Err"].is_null(), "{out}");
    assert!(
        crate::project_notes::user_said(&id, words),
        "not heard: {out}"
    );
    let _ = registry
        .lock()
        .unwrap()
        .handle(crate::api::Request::Session(
            crate::api::SessionReq::Close { id: id.clone() },
        ));
    let _ = std::fs::remove_dir_all(&home);
}

/// Resume in the window is a press of the user: the ended Lead goes on as the new session.
#[test]
fn a_lead_that_the_window_resumes_stays_the_lead() {
    use crate::api::AgentKind;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("http-lead-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let codex = home.join("codex");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codex-app-server"
    );
    let script = format!(
        "#!/bin/sh\n[ \"$1\" != app-server ] || exec '{fixture}'\n[ \"$1\" = --version ] && {{ echo 'codex-cli 0.161.0'; exit 0; }}\nexec cat >/dev/null\n"
    );
    std::fs::write(&codex, script).unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = codex.to_str().unwrap().to_string();
    let check =
        crate::approval::command_check(&home, AgentKind::Codex, path, vec![], vec![]).unwrap();
    crate::approval::command_grant(&home, AgentKind::Codex, check.hash.as_deref().unwrap())
        .unwrap();

    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let old = serde_json::json!({
        "id": "old", "kind": "codex", "project": home, "cwd": home, "label": "old", "state": "exited",
        "started_at": 1, "untested": false, "home_lock": false, "no_mcp": false, "agent_session_id": "talk",
    });
    core.insert_test_entry(serde_json::from_value(old).unwrap());
    core.queue.register("old", AgentKind::Codex, 1).unwrap();
    let ledger = crate::ledger::Ledger::open(&home);
    ledger.name_lead(&home, None, "old").unwrap();
    let registry = std::sync::Arc::new(Mutex::new(core));
    let frame = serde_json::from_value(serde_json::json!({ "id": 1, "request": { "op": "start", "session": {
        "kind": "codex", "project": home, "args": [], "model": null, "effort": null, "resume": "talk",
    } } }))
    .unwrap();
    let out = super::answer(
        frame,
        &registry,
        &AtomicBool::new(false),
        &mut Default::default(),
        &home,
        Some(&super::layout::Window::open(&home)),
        &mut super::layout::stamp(&home),
        &crate::queue::view::Device::MAC,
    );
    let new = &out["response"]["Ok"]["session"]["id"];
    assert!(new.is_string(), "{out}");
    assert_eq!(ledger.coordinator(&home).as_deref(), new.as_str());
    let _ = registry.lock().unwrap().handle(crate::api::Request::Stop);
    let _ = std::fs::remove_dir_all(&home);
}

// Idle CPU: a seat at rest redraws its footer now and then; one such output holds an open window's loop at its fast
// cadence only briefly, not for two seconds. (Output wakes are process-wide, as above.)
#[test]
fn output_with_nothing_in_flight_holds_the_window_loop_only_briefly() {
    let (mut ws, stopping, home) = window("idle-footer");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    }
    let counts = super::output_counts(&home);
    let passes = || counts.passes.load(Ordering::SeqCst);
    let mut read_for = |d: Duration| {
        let at = Instant::now();
        while at.elapsed() < d {
            let _ = ws.read();
        }
    };
    let mut rounds = 0;
    let (made, quiet) = loop {
        rounds += 1;
        read_for(Duration::from_millis(2500)); // past the loop's hold after connecting or after earlier output
        // Other tests can ring every window without producing PTY output.
        let rings = crate::pty::RINGS.load(Ordering::SeqCst);
        let before = passes();
        crate::pty::notify_output();
        read_for(Duration::from_millis(1800));
        let quiet = crate::pty::RINGS.load(Ordering::SeqCst) == rings + 1;
        if quiet || rounds == 4 {
            break (passes() - before, quiet);
        }
    };
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
    eprintln!("window loop passes in 1.8 s after one output: {made} (quiet: {quiet})");
    assert!(!quiet || made <= 10, "{made} passes after one idle output");
}

/// L6-3: with `IDLE_EVERY = 2000ms` and `SNAPSHOT_FORCE = 5000ms`, a hidden `question_held` item clamps the
/// window loop's due time and forces a snapshot rebuild when `QUESTION_HOLD_MS` (1000ms) expires.
#[test]
fn held_question_reveals_at_question_hold_ms_despite_idle_backoff() {
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("q-hold-reveal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut launch = core
        .launch(crate::api::StartSession {
            account: None,
            kind: crate::api::AgentKind::Shell,
            project: home.clone(),
            worktree: false,
            label: "q-hold".into(),
            args: vec!["/bin/sh".into(), "-c".into(), "sleep 10".into()],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    let registry = Arc::new(Mutex::new(core));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let mut ws = connect(port, &token);
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    }
    // Wait for FastWindow (ACTIVE = 2s) to settle into IDLE_EVERY (2000ms).
    let settle_at = Instant::now();
    while settle_at.elapsed() < Duration::from_millis(2300) {
        let _ = ws.read();
    }
    let injected = Instant::now();
    {
        let mut r = registry.lock().unwrap();
        let now = crate::queue::now_ms();
        r.queue
            .observe(
                &id,
                "Question",
                &serde_json::json!({ "input": "Pick A or B?" }),
                "hook",
                now,
            )
            .unwrap();
    }
    crate::pty::wake_windows();
    let mut revealed_at = None;
    let deadline = injected + Duration::from_millis(1800);
    while Instant::now() < deadline {
        if let Ok(Message::Text(text)) = ws.read()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && v["event"] == "snapshot"
            && v["sessions"].as_array().is_some_and(|rows| {
                rows.iter().any(|s| {
                    s["id"] == id
                        && s["pending"].as_array().is_some_and(|p| {
                            p.iter().any(|c| {
                                c["text"]
                                    .as_str()
                                    .is_some_and(|t| t.contains("Pick A or B?"))
                            })
                        })
                })
            })
        {
            revealed_at = Some(injected.elapsed());
            break;
        }
    }
    stopping.store(true, Ordering::SeqCst);
    let _ = registry.lock().unwrap().handle(crate::api::Request::Stop);
    let _ = std::fs::remove_dir_all(&home);
    let elapsed = revealed_at.expect("held question was not revealed within 1.8s");
    assert!(
        elapsed >= Duration::from_millis(900) && elapsed < Duration::from_millis(1700),
        "held question revealed at {elapsed:?}, expected ~1000ms (< 1700ms)"
    );
}

/// SET-2 PR 2C acceptance: the Mac window WebSocket arm dispatches `Request::MachineSettings` off-loop
/// through `machines::settings::dispatch`, refusing disallowed/grant-like ops and unpaired aliases before SSH.
#[test]
fn window_arm_dispatches_machine_settings_off_loop() {
    let (mut ws, stopping, home) = window("machine-settings");
    for (id, machine, inner) in [
        (
            1u64,
            "ghost",
            serde_json::json!({ "op": "quit_settings", "patch": {} }),
        ),
        (2u64, "ghost", serde_json::json!({ "op": "stop" })),
        (
            3u64,
            "ghost",
            serde_json::json!({ "op": "agent_permission_set", "agent": "claude", "choice": "full-access" }),
        ),
    ] {
        let frame = serde_json::json!({
            "id": id,
            "request": {
                "op": "machine_settings",
                "machine": machine,
                "inner": inner
            }
        });
        ws.send(Message::Text(frame.to_string().into())).unwrap();
    }

    let sent = Instant::now();
    let mut got: std::collections::BTreeMap<u64, serde_json::Value> = Default::default();
    while got.len() < 3 {
        assert!(
            sent.elapsed() < Duration::from_secs(10),
            "missing window replies: {got:?}"
        );
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        if let Some(id) = reply["id"].as_u64() {
            got.insert(id, reply["response"].clone());
        }
    }
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);

    let err1 = got[&1]["Err"].as_str().expect("unpaired alias must err");
    assert!(
        err1.starts_with("offline: "),
        "expected offline:, got {err1}"
    );
    let err2 = got[&2]["Err"].as_str().expect("stop must err");
    assert!(
        err2.contains("local-only"),
        "expected local-only, got {err2}"
    );
    let err3 = got[&3]["Err"]
        .as_str()
        .expect("AgentPermissionSet must err");
    assert!(
        err3.contains("local-only"),
        "expected local-only, got {err3}"
    );
}

#[test]
fn owner_window_ws_witness_pick_runs_off_loop_and_kill_switch_preempts_it() {
    use std::sync::{Arc, Condvar, Mutex};

    let (mut ws, stopping, home) = window("hands-witness-pick-off-loop");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
    }
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    leases
        .grant(
            "sess-ws-pick",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();

    let broker = crate::hands::broker::for_home(&home);
    let b_helper = broker.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (picked_tx, picked_rx) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let release_h = release.clone();
    let helper = thread::spawn(move || {
        let _ = b_helper.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_helper
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .expect("expected witness_pick job");
        assert_eq!(job.op, "witness_pick");
        assert_eq!(job.args["allow_picker"], serde_json::json!(true));
        picked_tx.send(job.id).unwrap();
        // Hold witness_pick open until released so the test proves KillSwitch does not wait for it.
        let (lock, cv) = &*release_h;
        let guard = lock.lock().unwrap();
        let _ = cv
            .wait_timeout_while(guard, Duration::from_secs(5), |done| !*done)
            .unwrap();
    });

    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let pick_frame = serde_json::json!({
        "id": 101,
        "request": {
            "op": "hands_witness_pick",
            "bundle_id": "com.apple.TextEdit"
        }
    });
    ws.send(Message::Text(pick_frame.to_string().into()))
        .unwrap();
    let _job_id = picked_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // Send KillSwitch on the SAME owner-window WS while WitnessPick is blocked in flight.
    let ks_frame = serde_json::json!({
        "id": 102,
        "request": {
            "op": "hands_kill_switch",
            "reason": "pane_stop"
        }
    });
    let sent = Instant::now();
    ws.send(Message::Text(ks_frame.to_string().into())).unwrap();

    let mut got: std::collections::BTreeMap<u64, serde_json::Value> = Default::default();
    while !(got.contains_key(&101) && got.contains_key(&102)) {
        if sent.elapsed() >= Duration::from_secs(2) {
            break;
        }
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        if let Some(id) = reply["id"].as_u64() {
            got.insert(id, reply["response"].clone());
        }
    }

    // Release helper before assertions so teardown never hangs on failure.
    {
        let (lock, cv) = &*release;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    let _ = broker.kill_switch_abort(false);
    helper.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);

    let ks = got.get(&102).expect(
        "hands_kill_switch must complete immediately while hands_witness_pick is in flight",
    );
    assert_eq!(ks["Ok"]["type"], serde_json::json!("hands_kill_switch"));
    assert_eq!(ks["Ok"]["leases_ended"], serde_json::json!(1));
    assert!(
        ks["Ok"]["jobs_aborted"].as_u64().unwrap_or(0) >= 1,
        "expected kill_switch to abort in-flight witness_pick, got {ks}"
    );
    let pick_err = got
        .get(&101)
        .and_then(|v| v["Err"].as_str())
        .expect("in-flight hands_witness_pick must abort cleanly with Err after kill_switch");
    assert_eq!(
        pick_err,
        crate::hands::broker::KILL_SWITCH_MAY_HAVE_RUN,
        "unexpected witness_pick abort error: {pick_err}"
    );
}

#[test]
fn owner_window_ws_live_stream_start_runs_off_loop_and_kill_switch_preempts_it() {
    use std::sync::{Arc, Condvar, Mutex};

    let (mut ws, stopping, home) = window("hands-live-start-off-loop");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
    }
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    leases
        .grant(
            "sess-ws-live",
            "com.apple.TextEdit",
            "APPLE",
            crate::queue::now_ms(),
        )
        .unwrap();

    let broker = crate::hands::broker::for_home(&home);
    let b_helper = broker.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let release_h = release.clone();
    let helper = thread::spawn(move || {
        let _ = b_helper.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_helper
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(5),
            )
            .expect("expected live_stream_start job");
        assert_eq!(job.op, "live_stream_start");
        started_tx.send(job.id).unwrap();
        let (lock, cv) = &*release_h;
        let guard = lock.lock().unwrap();
        let _ = cv
            .wait_timeout_while(guard, Duration::from_secs(5), |done| !*done)
            .unwrap();
    });

    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let start_frame = serde_json::json!({
        "id": 201,
        "request": {
            "op": "hands_live_stream_start",
            "bundle_id": "com.apple.TextEdit"
        }
    });
    ws.send(Message::Text(start_frame.to_string().into()))
        .unwrap();
    let _job_id = started_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    // Send KillSwitch on the SAME owner-window WS while LiveStreamStart is blocked in flight.
    let ks_frame = serde_json::json!({
        "id": 202,
        "request": {
            "op": "hands_kill_switch",
            "reason": "pane_stop"
        }
    });
    let sent = Instant::now();
    ws.send(Message::Text(ks_frame.to_string().into())).unwrap();

    let mut got: std::collections::BTreeMap<u64, serde_json::Value> = Default::default();
    while !(got.contains_key(&201) && got.contains_key(&202)) {
        if sent.elapsed() >= Duration::from_secs(2) {
            break;
        }
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        if let Some(id) = reply["id"].as_u64() {
            got.insert(id, reply["response"].clone());
        }
    }

    {
        let (lock, cv) = &*release;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    let _ = broker.kill_switch_abort(false);
    helper.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);

    let ks = got.get(&202).expect(
        "hands_kill_switch must complete immediately while hands_live_stream_start is in flight",
    );
    assert_eq!(ks["Ok"]["type"], serde_json::json!("hands_kill_switch"));
    assert_eq!(ks["Ok"]["leases_ended"], serde_json::json!(1));
    assert!(
        ks["Ok"]["jobs_aborted"].as_u64().unwrap_or(0) >= 1,
        "expected kill_switch to abort in-flight live_stream_start, got {ks}"
    );
    let start_err = got
        .get(&201)
        .and_then(|v| v["Err"].as_str())
        .expect("in-flight hands_live_stream_start must abort cleanly with Err after kill_switch");
    assert_eq!(
        start_err,
        crate::hands::broker::KILL_SWITCH_MAY_HAVE_RUN,
        "unexpected live_stream_start abort error: {start_err}"
    );
}

#[test]
fn owner_window_ws_live_stream_stop_is_inline_under_max_jobs_and_wakes_control_poller() {
    use std::sync::{Arc, Condvar, Mutex};

    let (mut ws, stopping, home) = window("hands-live-stop-inline");
    if let tungstenite::stream::MaybeTlsStream::Plain(s) = ws.get_ref() {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
    }
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    let now_ms = crate::queue::now_ms();
    leases
        .grant("sess-ws-stop", "com.apple.TextEdit", "APPLE", now_ms)
        .unwrap();
    crate::hands::live::for_home(&home).start_stream("com.apple.TextEdit", "Draft.txt", now_ms);

    let broker = crate::hands::broker::for_home(&home);
    let b_worker = broker.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (taken_tx, taken_rx) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let release_w = release.clone();
    let worker = thread::spawn(move || {
        let _ = b_worker.next_with_protocol(
            Some("0.2.0".into()),
            vec!["accessibility".into()],
            Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
            Duration::from_millis(5),
        );
        ready_tx.send(()).unwrap();
        let job = b_worker
            .next_with_protocol(
                Some("0.2.0".into()),
                vec!["accessibility".into()],
                Some(crate::hands::gate::HANDS_ACT_PROTOCOL),
                Duration::from_secs(15),
            )
            .expect("expected blocking witness_pick job");
        taken_tx.send(job.id).unwrap();
        let (lock, cv) = &*release_w;
        let guard = lock.lock().unwrap();
        let _ = cv
            .wait_timeout_while(guard, Duration::from_secs(15), |done| !*done)
            .unwrap();
    });

    ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    // Saturate all 4 MAX_JOBS off-loop slots with blocking witness_pick requests.
    for id in 301u64..=304 {
        let frame = serde_json::json!({
            "id": id,
            "request": { "op": "hands_witness_pick", "bundle_id": "com.apple.TextEdit" }
        });
        ws.send(Message::Text(frame.to_string().into())).unwrap();
    }
    let _taken = taken_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(broker.wait_for_queued_job_for_test(3, Duration::from_secs(10)));

    // Start a control_only helper poller simulating controlPollLoop during the busy helper job.
    let b_ctrl = broker.clone();
    let ctrl_poller = thread::spawn(move || {
        b_ctrl.next_with_options(
            None,
            vec![],
            Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
            true,
            Duration::from_secs(10),
        )
    });
    assert!(broker.wait_for_poller_for_test(1, Duration::from_secs(10)));

    // Send hands_live_stream_stop on the SAME WS while MAX_JOBS=4 is completely full.
    let stop_frame = serde_json::json!({
        "id": 305,
        "request": { "op": "hands_live_stream_stop", "bundle_id": "com.apple.TextEdit" }
    });
    let sent = Instant::now();
    ws.send(Message::Text(stop_frame.to_string().into()))
        .unwrap();

    let mut stop_reply = None;
    while sent.elapsed() < Duration::from_secs(2) {
        let Ok(Message::Text(text)) = ws.read() else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(&text).unwrap();
        if reply["id"].as_u64() == Some(305) {
            stop_reply = Some(reply["response"].clone());
            break;
        }
    }
    let stop_elapsed = sent.elapsed();
    let ctrl_job = ctrl_poller.join().unwrap();

    {
        let (lock, cv) = &*release;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    let _ = broker.kill_switch_abort(false);
    worker.join().unwrap();
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);

    let reply = stop_reply.expect("hands_live_stream_stop must complete inline under MAX_JOBS=4");
    assert_eq!(
        reply["Ok"]["type"],
        serde_json::json!("hands_live_stream_status")
    );
    assert_eq!(reply["Ok"]["active"], serde_json::json!(false));
    assert!(
        stop_elapsed < Duration::from_secs(1),
        "inline live_stream_stop took {stop_elapsed:?}"
    );
    let ctrl = ctrl_job.expect("control_only poller must wake immediately with live_stream_stop");
    assert_eq!(ctrl.op, "live_stream_stop");
    assert_eq!(
        ctrl.args["bundle_id"],
        serde_json::json!("com.apple.TextEdit")
    );
}

#[test]
fn owner_ws_connect_exposes_seal_agent_browser_while_list_omits_it() {
    use crate::api::{Reply, Request, SessionReq};
    use crate::queue::OwnerAsk;
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};

    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ws-defer-seal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    std::fs::write(home.join("core.token"), "existing-v010-token").unwrap();

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    // Before any owner WS connects, Request::List snapshot has zero seal_agent_browser cards.
    match registry
        .lock()
        .unwrap()
        .handle(Request::Session(SessionReq::List))
        .unwrap()
    {
        Reply::Snapshot {
            owner_decisions, ..
        } => assert!(owner_decisions.is_empty(), "{owner_decisions:?}"),
        other => panic!("unexpected reply: {other:?}"),
    }

    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();

    let read_snapshot = |ws: &mut tungstenite::WebSocket<
        tungstenite::stream::MaybeTlsStream<std::net::TcpStream>,
    >| {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Ok(Message::Text(text)) = ws.read()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                && v["event"] == "snapshot"
            {
                return v;
            }
        }
        panic!("timed out waiting for snapshot event");
    };

    // First owner WS connect flushes and pushes the migration card in the initial snapshot.
    let mut ws1 = connect(port, &token);
    let snap1 = read_snapshot(&mut ws1);
    let owner1 = snap1["owner_decisions"].as_array().unwrap();
    assert_eq!(owner1.len(), 1, "{snap1}");
    assert_eq!(owner1[0]["owner"]["type"], "seal_agent_browser");
    let first_id = owner1[0]["id"].as_str().unwrap().to_string();

    // Second owner WS connect is idempotent: same single card, no duplicate.
    let mut ws2 = connect(port, &token);
    let snap2 = read_snapshot(&mut ws2);
    let owner2 = snap2["owner_decisions"].as_array().unwrap();
    assert_eq!(owner2.len(), 1, "{snap2}");
    assert_eq!(owner2[0]["id"].as_str().unwrap(), first_id);
    assert_eq!(
        registry
            .lock()
            .unwrap()
            .queue
            .owner_items()
            .iter()
            .filter(|i| matches!(i.owner, Some(OwnerAsk::SealAgentBrowser)))
            .count(),
        1
    );

    let _ = ws1.close(None);
    let _ = ws2.close(None);
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn owner_ws_connect_skips_seal_agent_browser_when_already_answered() {
    use crate::api::Request;
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};

    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ws-defer-seal-answered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    std::fs::write(home.join("settings.json"), r#"{"keep_awake":true}"#).unwrap();

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let patch = serde_json::from_value(
        serde_json::json!({"features": {"browser.agent_default": "sealed"}}),
    )
    .unwrap();
    registry
        .lock()
        .unwrap()
        .handle(Request::QuitSettings { patch })
        .unwrap();

    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();
    let mut ws = connect(port, &token);
    let started = Instant::now();
    let snap = loop {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timed out waiting for snapshot event"
        );
        if let Ok(Message::Text(text)) = ws.read()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && v["event"] == "snapshot"
        {
            break v;
        }
    };
    assert!(
        snap["owner_decisions"]
            .as_array()
            .is_none_or(|items| items.is_empty()),
        "already-answered install must not queue seal_agent_browser on WS connect: {snap}"
    );
    assert!(registry.lock().unwrap().queue.owner_items().is_empty());

    let _ = ws.close(None);
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn unix_list_omits_seal_agent_browser_even_after_owner_ws_connects() {
    use crate::api::{Reply, Request, SessionReq};
    use crate::queue::OwnerAsk;
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};

    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ws-v010-list-race-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    std::fs::write(home.join("core.token"), "existing-v010-token").unwrap();

    let registry = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) = super::spawn(&home, registry.clone(), stopping.clone()).unwrap();

    // Simulate an open v0.1.0 app window reconnecting immediately to the new core WS.
    let mut ws = connect(port, &token);
    let started = Instant::now();
    let ws_snap = loop {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timed out waiting for WS snapshot event"
        );
        if let Ok(Message::Text(text)) = ws.read()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && v["event"] == "snapshot"
        {
            break v;
        }
    };
    let ws_owners = ws_snap["owner_decisions"].as_array().unwrap();
    assert!(
        ws_owners
            .iter()
            .any(|d| d["owner"]["type"] == "seal_agent_browser"),
        "owner WS snapshot must still expose seal_agent_browser: {ws_snap}"
    );

    // Even after owner WS is connected (and seal_agent_browser is queued), Request::List and
    // Request::AgentList must omit seal_agent_browser so v0.1.0's typed decoder never fails.
    for req in [
        Request::Session(SessionReq::List),
        Request::Session(SessionReq::AgentList { mine: false }),
    ] {
        match registry.lock().unwrap().handle(req).unwrap() {
            Reply::Snapshot {
                owner_decisions, ..
            } => assert!(
                owner_decisions
                    .iter()
                    .all(|d| !matches!(d.owner, Some(OwnerAsk::SealAgentBrowser))),
                "List/AgentList reply must omit seal_agent_browser even after owner WS connects: {owner_decisions:?}"
            ),
            other => panic!("unexpected reply: {other:?}"),
        }
    }

    // Full Request::Snapshot still exposes seal_agent_browser for current CLI / tests.
    match registry
        .lock()
        .unwrap()
        .handle(Request::Session(SessionReq::Snapshot))
        .unwrap()
    {
        Reply::Snapshot {
            owner_decisions, ..
        } => assert!(
            owner_decisions
                .iter()
                .any(|d| matches!(d.owner, Some(OwnerAsk::SealAgentBrowser))),
            "Request::Snapshot must still expose seal_agent_browser: {owner_decisions:?}"
        ),
        other => panic!("unexpected reply: {other:?}"),
    }

    let _ = ws.close(None);
    stopping.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}

/// The window on this Mac is the one door for a Hands Yes: its own socket grants the lease, the side socket of the
/// chat feed does not.
#[test]
fn only_the_window_socket_takes_a_hands_yes() {
    use crate::sessions::Sessions;
    use std::sync::{Arc, Mutex, atomic::AtomicBool};
    let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("hands-window-yes-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = home.canonicalize().unwrap();
    crate::hands::allowlist::AllowlistStore::with_lock(&home, |s| {
        s.allow("com.apple.TextEdit", "APPLE", false, false, 1_000)
    })
    .unwrap();
    let leases = crate::hands::lease::for_home(&home);
    leases.set_kill_switch_ready(true);
    let mut sessions = Sessions::open(&home).unwrap();
    let card = sessions
        .queue
        .ask_owner(
            "sess-ws-yes",
            crate::hands::step::build_lease_card(
                "sess-ws-yes",
                "com.apple.TextEdit",
                "APPLE",
                None,
                None,
            ),
        )
        .unwrap();
    let stopping = Arc::new(AtomicBool::new(false));
    let (port, token) =
        super::spawn(&home, Arc::new(Mutex::new(sessions)), stopping.clone()).unwrap();
    let yes = serde_json::json!({"op": "answer", "item": card, "answer": {"type": "allow_once"}, "confirmed": true});
    let mut feed = connect(port, &token);
    let ask = |ws: &mut tungstenite::WebSocket<_>, id: u64, frame: serde_json::Value| {
        let _: &tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>> =
            ws;
        ws.send(Message::Text(frame.to_string().into())).unwrap();
        loop {
            if let Message::Text(text) = ws.read().unwrap()
                && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
                && v["id"] == id
            {
                return v["response"].clone();
            }
        }
    };
    ask(
        &mut feed,
        1,
        serde_json::json!({"id": 1, "layout_feed": true}),
    );
    let refused = ask(&mut feed, 2, serde_json::json!({"id": 2, "request": yes}));
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|e| e.starts_with("hands_permission_denied: ")),
        "{refused}"
    );
    assert!(leases.list(None, crate::queue::now_ms()).is_empty());
    let mut ws = connect(port, &token);
    let granted = ask(&mut ws, 3, serde_json::json!({"id": 3, "request": yes}));
    assert!(granted.get("Ok").is_some(), "{granted}");
    assert_eq!(leases.list(None, crate::queue::now_ms()).len(), 1);
    stopping.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home);
}
