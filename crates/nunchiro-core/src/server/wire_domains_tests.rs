use crate::api::{AgentKind, Envelope, Reply, Request, Response, Session, StartSession};
use crate::hands::peer_sig;
use crate::server::{FastWindow, NOT_SERVED, NOT_SERVED_QUIT, connection};
use crate::sessions::Sessions;
use nunchiro_wire::{
    BrowserReq, HandsReply, HandsReq, PageReq, PageTemplate, StepReq, Verb, WireEnvelope,
    WireResponse,
};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

fn scratch_home(tag: &str) -> PathBuf {
    let id = crate::store::new_id().unwrap();
    let short = &id[..id.len().min(8)];
    let dir = std::env::temp_dir().join(format!("nh-wd-{tag}-{short}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn send_raw(
    home: &Path,
    sessions: &Arc<Mutex<Sessions>>,
    stopping: &Arc<AtomicBool>,
    quitting: &AtomicBool,
    fast: Option<&Mutex<FastWindow>>,
    token: &str,
    line: &str,
) -> String {
    let (mut server_stream, mut client_stream) = UnixStream::pair().unwrap();
    client_stream.write_all(line.as_bytes()).unwrap();
    client_stream.shutdown(std::net::Shutdown::Write).unwrap();
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        BufReader::new(client_stream).read_line(&mut out).unwrap();
        out
    });
    connection(
        &mut server_stream,
        token,
        sessions,
        stopping,
        quitting,
        home,
        &(0, String::new()),
        fast,
    )
    .unwrap();
    drop(server_stream);
    reader.join().unwrap()
}

fn send_legacy(
    home: &Path,
    sessions: &Arc<Mutex<Sessions>>,
    stopping: &Arc<AtomicBool>,
    quitting: &AtomicBool,
    token: &str,
    presented: &str,
    request: Request,
) -> Response {
    let mut line = serde_json::to_string(&Envelope {
        token: presented.into(),
        request,
    })
    .unwrap();
    line.push('\n');
    let out = send_raw(home, sessions, stopping, quitting, None, token, &line);
    serde_json::from_str(&out).unwrap()
}

fn send_domain<T: serde::Serialize>(
    home: &Path,
    sessions: &Arc<Mutex<Sessions>>,
    stopping: &Arc<AtomicBool>,
    quitting: &AtomicBool,
    token: &str,
    presented: &str,
    request: T,
) -> Response {
    let mut line = serde_json::to_string(&WireEnvelope {
        token: presented.into(),
        request,
    })
    .unwrap();
    line.push('\n');
    let out = send_raw(home, sessions, stopping, quitting, None, token, &line);
    serde_json::from_str(&out).unwrap()
}

fn send_hands(
    home: &Path,
    sessions: &Arc<Mutex<Sessions>>,
    stopping: &Arc<AtomicBool>,
    quitting: &AtomicBool,
    token: &str,
    presented: &str,
    request: HandsReq,
) -> WireResponse<HandsReply> {
    let mut line = serde_json::to_string(&WireEnvelope {
        token: presented.into(),
        request,
    })
    .unwrap();
    line.push('\n');
    let out = send_raw(home, sessions, stopping, quitting, None, token, &line);
    serde_json::from_str(&out).unwrap()
}

fn start_live_shell(core: &mut Sessions, home: &Path, label: &str) -> (Session, String) {
    let tok_file = home.join(format!("tok-{label}"));
    let script = format!(
        "printf '%s' \"$NUNCHIRO_TOKEN\" > '{}' && exec /bin/sleep 30",
        tok_file.display()
    );
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind: AgentKind::Shell,
            project: home.into(),
            worktree: false,
            label: label.into(),
            args: vec!["/bin/sh".into(), "-c".into(), script],
            model: None,
            effort: None,
            resume: None,
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let session = core.start(&launch).unwrap();
    launch.committed = true;
    let started = Instant::now();
    let token = loop {
        if let Ok(t) = std::fs::read_to_string(&tok_file)
            && !t.is_empty()
        {
            break t;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "timed out waiting for session token"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    (session, token)
}

#[test]
fn hands_peer_identity_helpers_detect_bundle_ids_and_app_paths() {
    assert!(peer_sig::is_hands_bundle_id("dev.nunchiro.app.hands"));
    assert!(peer_sig::is_hands_bundle_id("dev.nunchiro.app.rc.hands"));
    assert!(!peer_sig::is_hands_bundle_id("dev.nunchiro.app"));
    assert!(!peer_sig::is_hands_bundle_id("com.example.other"));

    assert!(peer_sig::is_hands_exe_path(
        b"/Applications/Nunchiro.app/Contents/Helpers/Nunchiro Hands.app/Contents/MacOS/Nunchiro Hands"
    ));
    assert!(peer_sig::is_hands_exe_path(
        b"/Users/alice/Library/Application Support/Nunchiro/Nunchiro Hands.app/Contents/MacOS/nunchiro-hands"
    ));
    assert!(!peer_sig::is_hands_exe_path(
        b"/Applications/Nunchiro.app/Contents/MacOS/nunchiro"
    ));

    let (a, _b) = UnixStream::pair().unwrap();
    let me = crate::peer::of(&a).unwrap();
    assert!(
        !peer_sig::is_hands_helper_peer(&a, &me),
        "cargo test binary must not be misclassified as Nunchiro Hands.app"
    );
    let _guard = peer_sig::test_hooks::force_hands_peer_for_thread(false);
    assert!(
        peer_sig::is_hands_helper_peer(&a, &me),
        "test hook must deterministically classify the peer as Hands"
    );
}

#[test]
fn exited_child_peer_fails_closed_as_hands_helper() {
    let (a, _b) = UnixStream::pair().unwrap();
    let mut child = crate::process::command("/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let child_peer = crate::peer::peer_tests::peer_for_pid(child.id() as i32).unwrap();
    assert!(
        !peer_sig::is_hands_helper_peer(&a, &child_peer),
        "live non-Hands child process must not be classified as Nunchiro Hands.app"
    );
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        peer_sig::is_hands_helper_peer(&a, &child_peer),
        "exited child peer must fail closed as Hands helper"
    );
}

#[test]
fn hands_helper_peer_refused_with_hands_denied_across_all_socket_domains_while_helper_ops_pass() {
    let home = scratch_home("hands-conn");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let token = "owner-core-secret";

    // 1. Verified Hands helper peer: refused with `hands_denied` on every non-helper op across
    //    HandsReq, PageReq, BrowserReq, StepReq, and legacy api::Request.
    {
        let _guard = peer_sig::test_hooks::force_hands_peer_for_thread(true);

        let err = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::ShortcutAllow {
                name: "Malicious".into(),
                content_sha256: "a".repeat(64),
            },
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "ShortcutAllow: {err}");

        let err = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::BridgeStage {
                op: "reminder_add".into(),
                args: json!({"title": "x"}),
                source: None,
            },
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "BridgeStage: {err}");

        let err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            PageReq::PagePut {
                id: "p1".into(),
                template: PageTemplate::Brief,
                title: "Hijack".into(),
                data: json!({}),
            },
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "PagePut: {err}");

        let err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            BrowserReq::BrowserTaken { space: "s1".into() },
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "BrowserTaken: {err}");

        let err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            StepReq::StepShot {
                sha: "a".repeat(64),
            },
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "StepShot: {err}");

        let err = send_legacy(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            Request::Stop,
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "legacy Stop: {err}");

        let err = send_legacy(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            Request::Chat(crate::api::ChatReq::SendText {
                id: "s1".into(),
                text: "rm -rf /".into(),
                composer: false,
                unheard: false,
                seen: vec![],
            }),
        )
        .unwrap_err();
        assert!(err.contains("hands_denied"), "legacy SendText: {err}");

        // HelperNext & HelperDone continue to pass when verified!
        let broker = crate::hands::broker::for_home(&home);
        let run_broker = broker.clone();
        let caller_thread = std::thread::spawn(move || {
            assert!(run_broker.wait_until_attached(Duration::from_secs(3)));
            run_broker.run(
                "calendar_list",
                json!({}),
                &crate::hands::gate::Authority::Reach,
                Duration::from_secs(3),
            )
        });

        // First HelperNext attaches and picks up the queued read job.
        let reply = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::HelperNext {
                helper_version: Some("0.1.0".into()),
                granted_apps: vec![],
                protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: None,
                control_only: false,
            },
        )
        .expect("verified HelperNext must succeed");
        let job_id = match reply {
            HandsReply::HelperJob { job: Some(job) } => job["id"].as_u64().unwrap(),
            other => panic!("expected HelperJob with queued job, got {other:?}"),
        };

        let done = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::HelperDone {
                id: job_id,
                ok: true,
                result: Some(json!({"events": []})),
                error: None,
            },
        )
        .expect("verified HelperDone must succeed");
        assert_eq!(done, HandsReply::Ack);
        assert_eq!(
            caller_thread.join().unwrap().unwrap(),
            json!({"events": []})
        );
    }

    // 2. Unverified Hands peer (e.g., unsigned binary in Nunchiro Hands.app/Contents/MacOS/):
    //    blocked on ShortcutAllow (`hands_denied`) AND STILL fails signature verification on HelperNext!
    {
        let _guard = peer_sig::test_hooks::force_hands_peer_for_thread(false);
        let err = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::ShortcutAllow {
                name: "Bad".into(),
                content_sha256: "b".repeat(64),
            },
        )
        .unwrap_err();
        assert!(
            err.contains("hands_denied"),
            "unverified ShortcutAllow: {err}"
        );

        let err = send_hands(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            HandsReq::HelperNext {
                helper_version: Some("0.1.0".into()),
                granted_apps: vec![],
                protocol_version: Some(nunchiro_wire::HANDS_PROTOCOL_VERSION),
                kill_switch_ready: None,
                control_only: false,
            },
        )
        .unwrap_err();
        assert!(
            err.contains("peer_untrusted"),
            "unverified HelperNext must still fail signature verification: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn remote_flagged_session_caller_is_refused_on_page_list_get_and_put() {
    let home = scratch_home("remote-page");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (remote_id, remote_tok, local_id, local_tok) = {
        let mut reg = sessions.lock().unwrap();
        let (remote_sess, rt) = start_live_shell(&mut reg, &home, "remote-s1");
        let (local_sess, lt) = start_live_shell(&mut reg, &home, "local-s2");
        reg.grants.remote.insert(remote_sess.id.clone());
        (remote_sess.id, rt, local_sess.id, lt)
    };
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let owner_token = "owner-tok";

    for req in [
        PageReq::PageList,
        PageReq::PageGet { id: "brief".into() },
        PageReq::PagePut {
            id: "brief".into(),
            template: PageTemplate::Brief,
            title: "Brief".into(),
            data: json!({"summary": "x", "items": []}),
        },
    ] {
        let err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            owner_token,
            &remote_tok,
            req.clone(),
        )
        .unwrap_err();
        assert_eq!(
            err, "operation not granted",
            "remote-flagged caller must be refused on {req:?}"
        );
    }

    // Non-remote local session caller still passes PageList.
    let ok = send_domain(
        &home,
        &sessions,
        &stopping,
        &quitting,
        owner_token,
        &local_tok,
        PageReq::PageList,
    )
    .expect("local session caller must still be allowed on PageList");
    assert!(matches!(ok, Reply::Pages { .. }));

    {
        let mut reg = sessions.lock().unwrap();
        let _ = reg.handle(Request::Session(crate::api::SessionReq::Close {
            id: remote_id,
        }));
        let _ = reg.handle(Request::Session(crate::api::SessionReq::Close {
            id: local_id,
        }));
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn step_shot_and_page_ops_return_not_served_and_not_served_quit_during_wind_down() {
    let home = scratch_home("wind-down");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(true));
    let quitting = AtomicBool::new(false);
    let token = "owner-tok";

    for (quit_flag, expected) in [(false, NOT_SERVED), (true, NOT_SERVED_QUIT)] {
        quitting.store(quit_flag, Ordering::SeqCst);
        let step_err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            StepReq::StepShot {
                sha: "a".repeat(64),
            },
        )
        .unwrap_err();
        assert_eq!(step_err, expected);

        let page_err = send_domain(
            &home,
            &sessions,
            &stopping,
            &quitting,
            token,
            token,
            PageReq::PageList,
        )
        .unwrap_err();
        assert_eq!(page_err, expected);
    }

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn socket_browser_dispatch_enforces_authorize_for_owner_and_non_owner() {
    let home = scratch_home("browser-auth");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let token = "owner-tok";

    let owner_err = send_domain(
        &home,
        &sessions,
        &stopping,
        &quitting,
        token,
        token,
        BrowserReq::Browser {
            verb: Verb::Tabs {},
            note: None,
        },
    )
    .unwrap_err();
    assert_eq!(
        owner_err,
        "browser verbs run from inside an agent session; the owner drives the browser in the window"
    );

    let non_owner_err = send_domain(
        &home,
        &sessions,
        &stopping,
        &quitting,
        token,
        "not-owner-token",
        BrowserReq::BrowserTaken { space: "s1".into() },
    )
    .unwrap_err();
    assert_eq!(non_owner_err, "operation not granted");

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn truncated_refuse_local_only_and_malformed_wire_domain_line_behave_cleanly() {
    let home = scratch_home("nit1");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let token = "owner-tok";

    // Truncated (no trailing newline) wrapped local-only op must return "incomplete or oversized request".
    let truncated =
        r#"{"token":"owner-tok","request":{"op":"remote","request":{"op":"page_list"}}}"#;
    let out = send_raw(
        &home, &sessions, &stopping, &quitting, None, token, truncated,
    );
    let resp: Response = serde_json::from_str(&out).unwrap();
    assert_eq!(resp.unwrap_err(), "incomplete or oversized request");

    // Malformed wire-domain line must NOT bump FastWindow to ACTIVE.
    let past = Instant::now() - Duration::from_secs(60);
    let fast = Mutex::new(FastWindow::new(past, 0));
    let before = fast.lock().unwrap().until();
    let malformed = "{\"token\":\"owner-tok\",\"request\":{\"op\":\"page_put\",\"extra\":1}}\n";
    let out = send_raw(
        &home,
        &sessions,
        &stopping,
        &quitting,
        Some(&fast),
        token,
        malformed,
    );
    let resp: Response = serde_json::from_str(&out).unwrap();
    assert!(resp.is_err());
    assert_eq!(
        fast.lock().unwrap().until(),
        before,
        "malformed wire-domain line must not bump FastWindow"
    );

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn unix_list_omits_persisted_post_v010_owner_asks_after_rollback() {
    use crate::api::SessionReq;
    use crate::queue::OwnerAsk;

    let home = scratch_home("v010-rollback-queue");
    std::fs::write(home.join("settings.json"), r#"{"keep_awake":true}"#).unwrap();

    // Seed queue.json with a pre-existing seal_agent_browser item (simulating a prior upgrade
    // rollback where v0.1.0 preserved the unknown owner item in queue.json), plus one v0.1.0-known
    // owner ask (LeadAccounts) and every other post-v0.1.0 OwnerAsk variant.
    {
        let mut seed = Sessions::open(&home).unwrap();
        seed.queue
            .ask_owner("owner", OwnerAsk::SealAgentBrowser)
            .unwrap();
        seed.queue
            .ask_owner(
                "s1",
                OwnerAsk::PermissionAnswers {
                    project: home.clone(),
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s2",
                OwnerAsk::ItemAsk {
                    source: None,
                    task: "t1".into(),
                    title: "Task".into(),
                    place: home.clone(),
                    ask_id: "a1".into(),
                    text: "Question?".into(),
                    options: vec![],
                    by: "worker".into(),
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s3",
                OwnerAsk::FaceOffer {
                    bot: "b1".into(),
                    bot_name: "Bot".into(),
                    from: "lead".into(),
                    place: home.clone(),
                    stage: None,
                    sha256: None,
                    accent: None,
                    extra: None,
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s4",
                OwnerAsk::SkillDiff {
                    name: "s".into(),
                    base: None,
                    next: "next".into(),
                    hunks: vec!["+hi".into()],
                    item: None,
                    outside: false,
                    revert: false,
                    staged: String::new(),
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s5",
                OwnerAsk::Install {
                    key: "k1".into(),
                    name: "Bot".into(),
                    job: "Job".into(),
                    group: crate::templates::TemplateGroup::Work,
                    subject: None,
                    place: home.clone(),
                    hash: "h".into(),
                    source_dir: None,
                    parts: vec![],
                    reach: crate::caps::Reach::default(),
                    staged_by_owner: false,
                    staged_by_label: None,
                    details: crate::templates::InstallDetails::default(),
                    imported: false,
                    dropped: vec![],
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s6",
                OwnerAsk::Step {
                    space: "sp".into(),
                    verb: crate::browser::Verb::Tabs {},
                    label: "Send".into(),
                    fields: vec![],
                    url: "https://example.com".into(),
                    shot: "abc".into(),
                    state: "st".into(),
                    note: None,
                    hands: None,
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s7",
                OwnerAsk::Lease {
                    space: "sp".into(),
                    host: "example.com".into(),
                    note: None,
                    hands: None,
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s8",
                OwnerAsk::Handoff {
                    space: "sp".into(),
                    reason: crate::browser::step::HandoffReason::Pay,
                    label: "Pay".into(),
                    host: "example.com".into(),
                    link: None,
                    hands: None,
                },
            )
            .unwrap();
        seed.queue
            .ask_owner(
                "s9",
                OwnerAsk::MachinePolicy {
                    target: crate::machines::meta::MetaTarget::ThisMac,
                    patch: crate::machines::policy::PolicyPatch::default(),
                    reason: "reason".into(),
                    summary: "summary".into(),
                    from: "lead".into(),
                    place: home.clone(),
                },
            )
            .unwrap();
    }

    let queue_disk = std::fs::read_to_string(home.join("queue.json")).unwrap();
    assert!(
        queue_disk.contains("seal_agent_browser"),
        "fixture must persist seal_agent_browser on disk before reopen"
    );

    // Reopen core with pre-existing post-v0.1.0 items already on disk.
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let token = "owner-tok";

    // Unix socket Request::List and Request::AgentList must emit ONLY v0.1.0-known owner asks.
    for req in [
        Request::Session(SessionReq::List),
        Request::Session(SessionReq::AgentList { mine: false }),
    ] {
        match send_legacy(&home, &sessions, &stopping, &quitting, token, token, req).unwrap() {
            Reply::Snapshot {
                owner_decisions, ..
            } => {
                assert_eq!(
                    owner_decisions.len(),
                    1,
                    "expected only PermissionAnswers in v0.1.0-compatible List reply, got: {owner_decisions:?}"
                );
                assert_eq!(
                    owner_decisions[0].owner,
                    Some(OwnerAsk::PermissionAnswers {
                        project: home.clone(),
                    })
                );
            }
            other => panic!("unexpected reply: {other:?}"),
        }
    }

    // WS snapshot (Sessions::snapshot) and Unix Request::Snapshot still expose all 10 cards.
    let ws_snap = sessions
        .lock()
        .unwrap()
        .snapshot(&crate::queue::view::Device::MAC)
        .unwrap();
    let unix_snap = send_legacy(
        &home,
        &sessions,
        &stopping,
        &quitting,
        token,
        token,
        Request::Session(SessionReq::Snapshot),
    )
    .unwrap();
    for reply in [ws_snap, unix_snap] {
        match reply {
            Reply::Snapshot {
                owner_decisions, ..
            } => {
                assert_eq!(owner_decisions.len(), 10, "{owner_decisions:?}");
                assert!(
                    owner_decisions
                        .iter()
                        .any(|d| matches!(d.owner, Some(OwnerAsk::SealAgentBrowser)))
                );
            }
            other => panic!("unexpected reply: {other:?}"),
        }
    }

    let _ = std::fs::remove_dir_all(&home);
}

/// The window's connection alone reaches the skills of a role; on the socket only a session of this Mac reads its own.
#[test]
fn role_skill_requests_reach_the_window_and_a_session_and_nobody_else() {
    let home = scratch_home("role-skills-auth");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let preview =
        serde_json::json!({"op": "role_skills", "operation": "preview", "role": "builder"});
    let choices =
        serde_json::json!({"op": "role_skills", "operation": "choices", "role": "builder"});
    let read = serde_json::json!({"op": "role_skill_read", "name": "first"});
    let frame = serde_json::json!({"id": 7, "request": preview}).to_string();
    let shown = crate::http::wire_domains::try_handle_window_frame(&frame, &sessions, &home);
    let shown = shown.expect("the window's frame is served")["response"]["Ok"].clone();
    assert_eq!(
        (&shown["type"], &shown["role"]),
        (&"role_skills".into(), &"Builder".into())
    );

    let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
    let ask = |token: &str, request: &serde_json::Value| {
        let line = serde_json::json!({"token": token, "request": request}).to_string() + "\n";
        send_raw(&home, &sessions, &stopping, &quitting, None, "owner", &line)
    };
    let outside = format!("{}outside-test", crate::tokens::SECRET_PREFIX);
    for token in ["owner", "no-session", outside.as_str()] {
        for request in [&preview, &choices] {
            assert!(
                !ask(token, request).contains("\"Ok\""),
                "{token} on the socket"
            );
        }
    }
    for token in ["no-session", outside.as_str()] {
        assert!(!ask(token, &read).contains("\"Ok\""), "{token}");
    }
    assert!(ask("owner", &read).contains("only a session reads"));
    for request in [&preview, &choices, &read] {
        let forwarded = serde_json::json!({"op": "remote", "request": request});
        assert!(ask("owner", &forwarded).contains("remote forwarding is not permitted"));
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn bot_skill_rpcs_are_strictly_owner_only_and_refuse_agents_tokens_and_browsers() {
    use nunchiro_wire::{BotSkillReply, BotSkillReq, LocalSkillSource, SkillAttachMode};

    let home = scratch_home("bot-skills-auth");
    let team = crate::team::Team::open(&home);
    let saved = team
        .save(
            None,
            crate::team::Teammate {
                id: String::new(),
                name: "Scout".into(),
                job: "Triages issues.".into(),
                kind: AgentKind::Claude,
                model: None,
                effort: None,
                project: None,
                lead: false,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap();
    let bot_id = saved[0].id.clone();

    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let owner_token = "owner-secret-token";
    let agent_token = "agent-session-token";
    let outside_token = format!("{}outside-test", crate::tokens::SECRET_PREFIX);

    let all_reqs = vec![
        BotSkillReq::BotSkillsList {
            bot_id: bot_id.clone(),
        },
        BotSkillReq::BotLocalSkillsScan {
            bot_id: Some(bot_id.clone()),
        },
        BotSkillReq::BotSkillAttach {
            bot_id: bot_id.clone(),
            source_kind: LocalSkillSource::Claude,
            name: "demo".into(),
            mode: SkillAttachMode::Copy,
        },
        BotSkillReq::BotSkillRemove {
            bot_id: bot_id.clone(),
            name: "demo".into(),
            restore_global: false,
        },
        BotSkillReq::BotSkillRestoreGlobal {
            source_kind: LocalSkillSource::Claude,
            name: "demo".into(),
            bot_id: Some(bot_id.clone()),
        },
    ];

    // 1. Owner socket succeeds for bot_skills_list.
    let mut owner_line = serde_json::to_string(&WireEnvelope {
        token: owner_token.into(),
        request: BotSkillReq::BotSkillsList {
            bot_id: bot_id.clone(),
        },
    })
    .unwrap();
    owner_line.push('\n');
    let raw = send_raw(
        &home,
        &sessions,
        &stopping,
        &quitting,
        None,
        owner_token,
        &owner_line,
    );
    let reply: WireResponse<BotSkillReply> = serde_json::from_str(&raw).unwrap();
    assert!(
        matches!(
            reply,
            Ok(BotSkillReply::BotSkills {
                ref skills,
                max_skills,
                ..
            }) if skills.is_empty() && max_skills == crate::team::bot_skills::MAX_BOT_SKILLS
        ),
        "owner socket list reply: {reply:?}"
    );

    // 2. Agent socket token, outside token, remote forwarding, and paired browser are all refused.
    for req in &all_reqs {
        for bad_tok in [agent_token, outside_token.as_str()] {
            let mut env_line = serde_json::to_string(&WireEnvelope {
                token: bad_tok.into(),
                request: req.clone(),
            })
            .unwrap();
            env_line.push('\n');
            let out = send_raw(
                &home,
                &sessions,
                &stopping,
                &quitting,
                None,
                owner_token,
                &env_line,
            );
            let resp: WireResponse<BotSkillReply> = serde_json::from_str(&out).unwrap();
            assert!(
                resp.is_err(),
                "non-owner token {bad_tok} must be refused for {}",
                req.op_name()
            );
        }

        let mut remote_line = json!({
            "token": owner_token,
            "request": {
                "op": "remote",
                "machine": "peer-1",
                "request": req,
            }
        })
        .to_string();
        remote_line.push('\n');
        let remote_out = send_raw(
            &home,
            &sessions,
            &stopping,
            &quitting,
            None,
            owner_token,
            &remote_line,
        );
        assert!(
            remote_out.contains("Err"),
            "remote forward must be refused for {}: {remote_out}",
            req.op_name()
        );

        let ws_frame = json!({ "id": 1, "request": req }).to_string();
        let browser_res = crate::http::browser::allowed(&ws_frame);
        assert!(
            browser_res.is_err(),
            "paired browser must be refused for {}: {browser_res:?}",
            req.op_name()
        );
    }

    let _ = std::fs::remove_dir_all(&home);
}

/// The first message of a lead to the next writer of a folder says where the last one stopped.
#[test]
fn a_leads_first_message_to_the_next_writer_has_the_stop_point() {
    let home = scratch_home("stop-point");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (lead, token, worker) = {
        let mut reg = sessions.lock().unwrap();
        let (lead, token) = start_live_shell(&mut reg, &home, "lead");
        let (worker, _) = start_live_shell(&mut reg, &home, "worker");
        reg.set_core_parent(&worker.id, &lead.id);
        (lead.id, token, worker.id)
    };
    let ledger = crate::ledger::Ledger::open(&home);
    let (task, _) = ledger.make(&home, None, "Tax", &[], false, 1).unwrap();
    let seat = |id: &str| {
        serde_json::from_value(
            json!({"session": id, "name": "Builder", "role": "builder", "writes": true, "at": 1, "worktree": home}),
        )
        .unwrap()
    };
    ledger
        .change_task_with_wakes(&task.id, |t, _| {
            t.seats = vec![seat("gone"), seat(&worker)];
            Ok(true)
        })
        .unwrap();
    let ask = |text: &str| {
        let request = Request::Session(crate::api::SessionReq::AgentPrompt {
            id: worker.clone(),
            text: text.into(),
        });
        let (stopping, quitting) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
        send_legacy(
            &home, &sessions, &stopping, &quitting, "owner", &token, request,
        )
    };
    let replies = [ask("go on"), ask("and then")].map(|r| match r {
        Ok(Reply::Delivery { send }) => send.content,
        other => panic!("not sent: {other:?}"),
    });
    {
        let mut reg = sessions.lock().unwrap();
        for id in [lead, worker.clone()] {
            let _ = reg.handle(Request::Session(crate::api::SessionReq::Close { id }));
        }
    }
    let _ = std::fs::remove_dir_all(&home);
    // This home is no repository: the block says so, and the message goes out.
    assert!(
        replies[0].contains("Nunchiro could not read git here") && replies[0].ends_with("\ngo on"),
        "{replies:?}"
    );
    assert_eq!(replies[1], "and then", "only the first message");
}

#[test]
fn provider_openrouter_key_denies_ungranted_and_home_locked_seats() {
    use nunchiro_wire::{ProviderReply, ProviderReq};

    let home = scratch_home("provider-key-auth");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home).unwrap()));
    let (local_id, local_tok, home_id, home_tok) = {
        let mut reg = sessions.lock().unwrap();
        let (local_sess, lt) = start_live_shell(&mut reg, &home, "or-local");
        let (home_sess, ht) = start_live_shell(&mut reg, &home, "or-home");
        reg.set_home_lock_for_test(&home_sess.id, true);
        (local_sess.id, lt, home_sess.id, ht)
    };
    let stopping = Arc::new(AtomicBool::new(false));
    let quitting = AtomicBool::new(false);
    let owner_token = "owner-tok";

    let call = |presented: &str| -> WireResponse<ProviderReply> {
        let mut line = serde_json::to_string(&WireEnvelope {
            token: presented.into(),
            request: ProviderReq::ProviderOpenrouterKey,
        })
        .unwrap();
        line.push('\n');
        let out = send_raw(
            &home,
            &sessions,
            &stopping,
            &quitting,
            None,
            owner_token,
            &line,
        );
        serde_json::from_str(&out).unwrap()
    };

    // 1. Ungranted local seat must be refused.
    assert_eq!(call(&local_tok).unwrap_err(), "operation not granted");

    // 2. Home-locked seat must be refused even if granted key access.
    crate::providers::openrouter::grant_seat_key_access(&home, &home_id);
    assert_eq!(call(&home_tok).unwrap_err(), "operation not granted");
    crate::providers::openrouter::revoke_seat_key_access(&home, &home_id);

    // 3. Granted non-Home-locked local seat passes authorization (reaches Keychain lookup).
    crate::providers::openrouter::grant_seat_key_access(&home, &local_id);
    assert_eq!(call(&local_tok).unwrap_err(), "OpenRouter is not connected");
    crate::providers::openrouter::revoke_seat_key_access(&home, &local_id);

    // 4. Local owner socket passes authorization (reaches Keychain lookup).
    assert_eq!(
        call(owner_token).unwrap_err(),
        "OpenRouter is not connected"
    );

    {
        let mut reg = sessions.lock().unwrap();
        let _ = reg.handle(Request::Session(crate::api::SessionReq::Close {
            id: local_id,
        }));
        let _ = reg.handle(Request::Session(crate::api::SessionReq::Close {
            id: home_id,
        }));
    }
    let _ = std::fs::remove_dir_all(&home);
}
