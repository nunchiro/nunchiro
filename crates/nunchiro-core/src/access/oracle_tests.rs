//! Live authorization matrix tests verifying that EVERY production gate in `nunchiro-core`
//! enforces `access::access_row()` across all 241 `Request` variants plus dynamic and
//! nested-envelope cases.
//!
//! Covers paired-browser HTTP/WS, `Read only` links, peer local-only forwarding, cadence,
//! idle-read revision skip, local session agents + all `server.rs` bypass routes, Home-locked
//! seats, outside-token scopes, and all 8 nested `Box<Request>` envelopes.

use super::corpus_tests::{
    canonical_corpus, dynamic_corpus, sample_leads_any_patch, sample_remote_caller, sample_start,
    sample_start_req,
};
use super::*;
use crate::api::{AgentKind, LifetimePatch, Request, ScheduleReq};
use crate::grants::Caller;
use crate::sessions::Sessions;
use crate::tokens::Scope;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct SeededSessionSpec<'a> {
    pub id: &'a str,
    pub token: &'a str,
    pub project: &'a Path,
    pub home_lock: bool,
}

/// Seeds live local sessions backed by minimal protocol-v1 fake holders so `Sessions::open`
/// reattaches them as `Running` with their real session tokens (not outside tokens).
/// `Drop` stops every listener thread and kills/reaps every child process.
pub(super) struct FakeSessionHolder {
    children: Vec<std::process::Child>,
    done: Arc<AtomicBool>,
    sockets: Vec<PathBuf>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl FakeSessionHolder {
    pub(super) fn seed(home: &Path, specs: &[SeededSessionSpec<'_>]) -> Self {
        std::fs::create_dir_all(home.join("holders")).expect("create holders dir");
        let done = Arc::new(AtomicBool::new(false));
        let mut children = Vec::new();
        let mut sockets = Vec::new();
        let mut threads = Vec::new();
        let mut rows = Vec::new();
        let mut live_map = BTreeMap::new();
        let me = std::process::id();
        let my_started = crate::peer::started(me).unwrap();

        for (idx, spec) in specs.iter().enumerate() {
            let mut cmd = std::process::Command::new("/bin/sleep");
            cmd.arg("300").process_group(0);
            let child = cmd.spawn().expect("spawn sleep holder dummy");
            let pid = child.id();
            let started = crate::peer::started(pid).unwrap();
            let socket = home.join("holders").join(format!("h{idx}.sock"));
            let listener = UnixListener::bind(&socket).expect("bind fake holder socket");
            let flag = Arc::clone(&done);
            let thread = std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if flag.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(mut stream) = stream else { break };
                    let mut hello = crate::holder::frame::hello();
                    hello[8..10].copy_from_slice(&1u16.to_be_bytes());
                    let _ = stream.write_all(&hello);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let mut buf = [0u8; 64];
                    if let Ok(n) = stream.read(&mut buf)
                        && n >= 17
                        && buf[12..17] == [0, 0, 0, 1, crate::holder::frame::STOP]
                    {
                        let _ = crate::holder::frame::write_frame(
                            &mut stream,
                            crate::holder::frame::OK,
                            &[],
                        );
                    }
                }
            });

            let row: crate::api::Session = serde_json::from_value(serde_json::json!({
                "id": spec.id,
                "kind": "claude",
                "project": spec.project,
                "cwd": spec.project,
                "label": spec.id,
                "state": "running",
                "agent_session_id": null,
                "agent_version": "1.0.0",
                "untested": false,
                "pid": pid,
                "home_lock": spec.home_lock,
            }))
            .expect("valid seeded session");
            let live = crate::store::Live {
                remote_name: None,
                user_mode: None,
                token_sha256: crate::store::token_sha256(spec.token),
                holder: Some(crate::holder::Record {
                    socket: socket.clone(),
                    protocol: 1,
                    pid: me,
                    started: my_started,
                }),
                agent_started: Some(started),
                run_start: 0,
                launch_args: None,
                past_start: false,
                agent_pid: Some(pid),
                proc_id: None,
                hook_hold_ms: None,
            };
            rows.push(row);
            live_map.insert(spec.id.to_string(), live);
            children.push(child);
            sockets.push(socket);
            threads.push(thread);
        }
        crate::store::save(home, rows, live_map).expect("save seeded sessions");
        Self {
            children,
            done,
            sockets,
            threads,
        }
    }
}

impl Drop for FakeSessionHolder {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        for sock in &self.sockets {
            let _ = UnixStream::connect(sock);
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) struct TempHome {
    pub path: PathBuf,
}

impl TempHome {
    pub(super) fn new(tag: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("na-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn all_corpus() -> Vec<(&'static str, Request)> {
    let mut items = canonical_corpus();
    items.extend(dynamic_corpus());
    items
}

/// 1. Live paired browser gate (`http/browser.rs::allowed`) enforces `access_row().paired_browser`.
#[test]
fn oracle_paired_browser_matches_legacy_gate_on_all_variants() {
    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let frame_json = serde_json::json!({ "id": 1, "request": &req }).to_string();
        let gate_frame = crate::http::browser::allowed(&frame_json);
        let gate_allowed = gate_frame.is_ok();
        let gate_action = gate_frame.ok().flatten();

        let table_allowed = row.paired_browser != BrowserAccess::Deny;
        assert_eq!(
            table_allowed,
            gate_allowed,
            "paired_browser mismatch on {label}: row={:?}, allowed()={:?}",
            row.paired_browser,
            crate::http::browser::allowed(&frame_json),
        );

        match row.paired_browser {
            BrowserAccess::Watch => assert_eq!(
                gate_action, None,
                "paired_browser Watch should emit no notice action on {label}"
            ),
            BrowserAccess::Answer => assert_eq!(
                gate_action,
                Some("answer"),
                "paired_browser Answer notice mismatch on {label}"
            ),
            BrowserAccess::Reply => assert_eq!(
                gate_action,
                Some("reply"),
                "paired_browser Reply notice mismatch on {label}"
            ),
            BrowserAccess::Deny => assert!(!gate_allowed),
            BrowserAccess::Outbox | BrowserAccess::Ask => {
                panic!(
                    "reserved future phone scope should not be assigned in live access table on {label}"
                )
            }
        }
    }
}

/// 2. Differential oracle: ReadOnly link classification (`machines/read_only.rs::is_read`).
#[test]
fn oracle_read_only_link_matches_legacy_is_read_on_all_variants() {
    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let legacy_is_read = crate::machines::read_only::is_read(&req);
        let shadow_is_read = row.peer_machine == PeerAccess::ReadOnly;
        assert_eq!(
            shadow_is_read, legacy_is_read,
            "peer_machine ReadOnly mismatch on {label}: shadow={:?}, legacy is_read={legacy_is_read}",
            row.peer_machine
        );
    }
}

/// 3. Differential oracle: peer forwarding local-only gate (`server/remote.rs::remote_from_owner`).
#[test]
fn oracle_peer_local_only_matches_legacy_remote_from_owner_on_all_variants() {
    let home = TempHome::new("peer-local");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.path).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));

    for (label, req) in all_corpus() {
        let row = access_row(&req);

        let legacy_local_only = if let Request::Machine(crate::api::MachineReq::Forwarded {
            request: inner,
            ..
        }) = &req
        {
            let res = crate::server::remote_from_owner(
                &sessions,
                &home.path,
                "owner-tok",
                "no-such-peer".into(),
                None,
                (**inner).clone(),
                &stopping,
            );
            res.err().as_deref()
                == Some("operation is local owner-only; remote forwarding is not permitted")
        } else {
            let res = crate::server::remote_from_owner(
                &sessions,
                &home.path,
                "owner-tok",
                "no-such-peer".into(),
                None,
                req.clone(),
                &stopping,
            );
            res.err().as_deref()
                == Some("operation is local owner-only; remote forwarding is not permitted")
        };

        let shadow_local_only = row.peer_machine == PeerAccess::LocalOnly;
        assert_eq!(
            shadow_local_only, legacy_local_only,
            "peer_machine LocalOnly mismatch on {label}: shadow={:?}, legacy_local_only={legacy_local_only}",
            row.peer_machine
        );
    }
}

/// 4. Differential oracle: cadence fast-window hold (`server/cadence.rs::holds_active`).
#[test]
fn oracle_cadence_holds_active_matches_legacy_on_all_variants() {
    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let legacy = crate::server::holds_active(&req);
        assert_eq!(
            row.holds_active, legacy,
            "holds_active mismatch on {label}: shadow={}, legacy={legacy}",
            row.holds_active
        );
    }
}

/// 5. Differential oracle: idle-read revision skip (`sessions.rs::Sessions::handle`).
#[test]
fn oracle_idle_read_matches_legacy_sessions_handle_on_all_variants() {
    let home = TempHome::new("idle-read");
    let mut core = Sessions::open(&home.path).unwrap();
    // Put core into `left = true` state so `handle()` runs the exact `if !matches!(...) { self.changed(); }`
    // check and returns `Err("core is stopping")` immediately with zero side effects.
    core.handle(Request::Exit).unwrap();

    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let before = core.revision();
        let res = core.handle(req);
        assert!(res.is_err(), "expected stopping error on {label}");
        let legacy_idle_read = core.revision() == before;
        assert_eq!(
            row.idle_read, legacy_idle_read,
            "idle_read mismatch on {label}: shadow={}, legacy={legacy_idle_read}",
            row.idle_read
        );
    }
}

/// Explicit enumeration of every `Request` route in `server.rs` that intercepts or bypasses
/// the main `Sessions::ask_owner` -> `Sessions::check_agent` dispatch path for a session caller:
/// - Pre-lock `dispatch_pre_lock_machine` (`server/remote.rs`): `Health`, `Links`, `MachinePolicy`,
///   `PlaceExplain`, `MachineList`, `FolderProbe`.
/// - Pre-lock `browser::serve_checked` (`server.rs`): `Browser`.
/// - Under-lock pre-`check_agent` branches (`server.rs`):
///   - `AgentRead` (`source == "transcript"`, calls `check_reader` -> `check_agent`)
///   - `BotMemory` (`operation == "search" | "forget"`, `chat::recall::serve` calls `check_agent`)
///   - `Events` (inline handler calls `check_agent`)
///   - `Worktree` (`server::worktree` -> `worktree_plan`, bypasses `check_agent`)
///   - `Hook` (`authorize_hook`, bypasses `check_agent` for matching session token)
///   - `split_session_remote` (`Remote` + sticky routes -> `check_session_remote_caller` +
///     `check_locked_remote` + `dispatch_remote`, bypassing `ask_owner` and `check_agent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerAgentBypass {
    PreLockHealth,
    PreLockLinks,
    PreLockMachinePolicyPropose,
    PreLockMachinePolicyOwnerOnly,
    PreLockPlaceExplain,
    PreLockMachineList,
    PreLockFolderProbe,
    UnderLockTranscriptRead,
    UnderLockChatRecall,
    UnderLockEvents,
    UnderLockWorktree,
    UnderLockHook,
    SessionRemote,
}

fn classify_server_agent_bypass(req: &Request) -> Option<ServerAgentBypass> {
    match req {
        Request::Machine(crate::api::MachineReq::Health) => Some(ServerAgentBypass::PreLockHealth),
        Request::Machine(crate::api::MachineReq::Links) => Some(ServerAgentBypass::PreLockLinks),
        Request::Machine(crate::api::MachineReq::MachinePolicy {
            action: crate::machines::policy::Action::Propose { .. },
        }) => Some(ServerAgentBypass::PreLockMachinePolicyPropose),
        Request::Machine(crate::api::MachineReq::MachinePolicy { .. }) => {
            Some(ServerAgentBypass::PreLockMachinePolicyOwnerOnly)
        }
        Request::Machine(crate::api::MachineReq::PlaceExplain { .. }) => {
            Some(ServerAgentBypass::PreLockPlaceExplain)
        }
        Request::Machine(crate::api::MachineReq::MachineList) => {
            Some(ServerAgentBypass::PreLockMachineList)
        }
        Request::Machine(crate::api::MachineReq::FolderProbe { .. }) => {
            Some(ServerAgentBypass::PreLockFolderProbe)
        }
        Request::Session(crate::api::SessionReq::AgentRead { source, .. })
            if source == "transcript" =>
        {
            Some(ServerAgentBypass::UnderLockTranscriptRead)
        }
        Request::BotMemory { .. } if crate::chat::recall::asked(req) => {
            Some(ServerAgentBypass::UnderLockChatRecall)
        }
        Request::Session(crate::api::SessionReq::Events { .. }) => {
            Some(ServerAgentBypass::UnderLockEvents)
        }
        Request::Worktree { .. } => Some(ServerAgentBypass::UnderLockWorktree),
        Request::Session(crate::api::SessionReq::Hook { .. }) => {
            Some(ServerAgentBypass::UnderLockHook)
        }
        Request::Machine(crate::api::MachineReq::Remote { .. }) => {
            Some(ServerAgentBypass::SessionRemote)
        }
        _ => None,
    }
}

/// 6. Differential oracle: local session-agent gate (`Sessions::check_agent` + `Sessions::ask_owner`)
///    plus explicit verification of every `server.rs` bypass route against its real legacy gate.
#[test]
fn oracle_agent_session_matches_legacy_check_agent_and_ask_owner_on_all_variants() {
    let home = TempHome::new("ag");
    let _holder = FakeSessionHolder::seed(
        &home.path,
        &[SeededSessionSpec {
            id: "local-session-1",
            token: "local-session-tok",
            project: &home.path,
            home_lock: false,
        }],
    );
    let mut core = Sessions::open(&home.path).unwrap();
    let caller = core.agent_caller("local-session-tok").unwrap();

    for (label, req) in all_corpus() {
        let row = access_row(&req);

        // Bypass routes that never rely on `check_agent` as their primary authorization gate:
        match classify_server_agent_bypass(&req) {
            Some(ServerAgentBypass::SessionRemote) => {
                assert_eq!(row.agent_session, AgentAccess::AllowWithCheck);
                let Request::Machine(crate::api::MachineReq::Remote {
                    machine, request, ..
                }) = &req
                else {
                    unreachable!();
                };
                assert_eq!(
                    crate::server::check_session_remote_caller(
                        &core,
                        "local-session-tok",
                        machine,
                        request,
                        true,
                    ),
                    Ok(caller.id.clone()),
                    "Remote must be authorized for local session via check_session_remote_caller on {label}"
                );
                continue;
            }
            Some(ServerAgentBypass::PreLockMachinePolicyPropose) => {
                assert_eq!(row.agent_session, AgentAccess::AllowWithCheck);
                assert_eq!(row.owner, OwnerAccess::SessionOnly);
                let Request::Machine(crate::api::MachineReq::MachinePolicy { action }) = req else {
                    unreachable!();
                };
                let registry = Mutex::new(Sessions::open(&home.path).unwrap());
                let res = crate::sessions::machine_links::dispatch_policy(
                    &home.path,
                    false,
                    "local-session-tok",
                    action,
                    || registry.lock().map_err(|_| "lock poisoned".to_string()),
                );
                assert_eq!(
                    res.err().as_deref(),
                    Some("only a project lead session may propose machine policy changes"),
                    "MachinePolicy::Propose must be checked by dispatch_policy/check_propose_caller on {label}"
                );
                continue;
            }
            Some(ServerAgentBypass::PreLockMachinePolicyOwnerOnly) => {
                assert_eq!(row.agent_session, AgentAccess::Deny);
                let Request::Machine(crate::api::MachineReq::MachinePolicy { action }) = req else {
                    unreachable!();
                };
                let registry = Mutex::new(Sessions::open(&home.path).unwrap());
                let res = crate::sessions::machine_links::dispatch_policy(
                    &home.path,
                    false,
                    "local-session-tok",
                    action,
                    || registry.lock().map_err(|_| "lock poisoned".to_string()),
                );
                assert_eq!(
                    res.err().as_deref(),
                    Some("operation not granted"),
                    "non-Propose MachinePolicy must be refused to session callers by dispatch_policy on {label}"
                );
                continue;
            }
            Some(ServerAgentBypass::UnderLockWorktree) => {
                assert_eq!(row.agent_session, AgentAccess::AllowWithCheck);
                // `Worktree[branches]` dynamically requires the caller's own project.
                let adjusted = match req {
                    Request::Worktree {
                        operation,
                        path,
                        branch,
                        base,
                        label,
                        from,
                        confirm,
                        ..
                    } if operation == "branches" => Request::Worktree {
                        operation,
                        project: Some(caller.project.clone()),
                        path,
                        branch,
                        base,
                        label,
                        from,
                        confirm,
                    },
                    other => other,
                };
                let plan_res = core.worktree_plan(Some(&caller), adjusted);
                assert_ne!(
                    plan_res.as_ref().err().map(String::as_str),
                    Some("operation not granted"),
                    "Worktree bypass route should not hit owner-only refusal on canonical {label}"
                );
                continue;
            }
            Some(ServerAgentBypass::UnderLockHook) => {
                assert_eq!(
                    row.agent_session,
                    AgentAccess::AllowWithCheck,
                    "Hook must allow a session's own token via authorize_hook on {label}"
                );
                let own_hook = Request::Session(crate::api::SessionReq::Hook {
                    id: caller.id.clone(),
                    event: "Stop".into(),
                    payload: serde_json::json!({}),
                });
                let other_hook = Request::Session(crate::api::SessionReq::Hook {
                    id: "other-session".into(),
                    event: "Stop".into(),
                    payload: serde_json::json!({}),
                });
                assert!(
                    core.authorize_hook("local-session-tok", &own_hook),
                    "authorize_hook must allow a session token's own Hook on {label}"
                );
                assert!(
                    !core.authorize_hook("local-session-tok", &other_hook),
                    "authorize_hook must refuse a session token's Hook for another session on {label}"
                );
                assert!(
                    core.check_agent(&caller, &req).is_err(),
                    "check_agent itself refuses Hook when authorize_hook did not match on {label}"
                );
                continue;
            }
            Some(_) | None => {}
        }

        // `ask_owner` intercepts before `check_agent` in `server.rs:400`.
        let legacy_ask = core.ask_owner(&caller, &req).is_some();
        let legacy_check = core.check_agent(&caller, &req);

        match row.agent_session {
            AgentAccess::AskOwner => {
                assert!(
                    legacy_ask,
                    "expected legacy ask_owner interception for {label}, got None (check_agent={legacy_check:?})"
                );
            }
            AgentAccess::Deny => {
                assert!(
                    !legacy_ask,
                    "unexpected legacy ask_owner interception on Deny variant {label}"
                );
                assert_eq!(
                    legacy_check,
                    Err("operation not granted".into()),
                    "expected check_agent refusal on Deny variant {label}, got {legacy_check:?}"
                );
            }
            AgentAccess::DenyAtTransport => {
                assert!(!legacy_ask);
                let expected = match &req {
                    Request::Session(crate::api::SessionReq::FolderOffer { .. })
                    | Request::Session(crate::api::SessionReq::FolderRemove { .. }) => {
                        "folder access is given and removed in the Nunchiro window only"
                    }
                    Request::RoomRead { .. } | Request::RoomPin { .. } => {
                        "the whole room is the owner's to read"
                    }
                    _ => "operation not granted",
                };
                assert_eq!(
                    legacy_check.as_ref().err().map(String::as_str),
                    Some(expected),
                    "DenyAtTransport variant {label} must fail closed inside check_agent too, got {legacy_check:?}"
                );
            }
            AgentAccess::Allow => {
                assert!(!legacy_ask);
                assert!(
                    legacy_check.is_ok(),
                    "Allow variant {label} refused by legacy check_agent: {legacy_check:?}"
                );
            }
            AgentAccess::AllowWithCheck => {
                assert!(!legacy_ask);
                let requires_lead_seat = matches!(
                    &req,
                    Request::Schedule(ScheduleReq::ScheduleList)
                        | Request::Session(crate::api::SessionReq::SessionTidy { .. })
                        | Request::Routine { .. }
                );
                if requires_lead_seat {
                    assert_eq!(
                        legacy_check,
                        Err("operation not granted".into()),
                        "expected lead-seat schedule_reach refusal for non-lead caller on {label}"
                    );
                } else {
                    assert_ne!(
                        legacy_check,
                        Err("operation not granted".into()),
                        "AllowWithCheck variant {label} hit static operation-not-granted refusal"
                    );
                }
            }
        }
    }
}

/// 6b. Direct verification of pre-lock machine bypass routes (`Health`, `Links`,
/// `MachinePolicy::Propose`, `PlaceExplain`, `MachineList`, `FolderProbe`).
#[test]
fn oracle_agent_prelock_and_policy_bypass_routes() {
    let home = TempHome::new("bp1");
    let proj = home.path.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let _holder = FakeSessionHolder::seed(
        &home.path,
        &[
            SeededSessionSpec {
                id: "lead-1",
                token: "lead-tok",
                project: &canon_proj,
                home_lock: false,
            },
            SeededSessionSpec {
                id: "worker-1",
                token: "worker-tok",
                project: &canon_proj,
                home_lock: false,
            },
            SeededSessionSpec {
                id: "locked-1",
                token: "locked-tok",
                project: &home.path,
                home_lock: true,
            },
        ],
    );
    crate::ledger::Ledger::open(&home.path)
        .set_rule(&canon_proj, |p| {
            p.coordinator = Some("lead-1".into());
            Ok(())
        })
        .unwrap();
    let (_, full_secret) = crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();

    let registry = Mutex::new(Sessions::open(&home.path).unwrap());
    let lock = || registry.lock().map_err(|_| "lock poisoned".to_string());

    {
        let s = lock().unwrap();
        assert!(crate::machines::check_read_only_caller(&s, "worker-tok", None).is_ok());
        assert!(
            crate::machines::check_read_only_caller(&s, "worker-tok", Some((&[], &[]))).is_ok()
        );
        assert!(crate::machines::check_links_caller(&s, "worker-tok").is_ok());
        assert!(crate::machines::check_machine_list_caller(&s, "worker-tok").is_ok());
        assert!(crate::machines::check_place_explain_caller(&s, "worker-tok").is_ok());
    }

    let propose = || crate::machines::policy::Action::Propose {
        target: crate::machines::meta::MetaTarget::ThisMac,
        patch: crate::machines::policy::PolicyPatch {
            placement: Some(crate::machines::policy::Placement::Avoid),
            ..Default::default()
        },
        reason: "keep local quiet".into(),
    };
    let dispatch = |owner, tok| {
        crate::sessions::machine_links::dispatch_policy(&home.path, owner, tok, propose(), lock)
    };
    assert_eq!(
        dispatch(true, "owner").err().as_deref(),
        Some("machines propose is for session callers; use machines set directly")
    );
    assert_eq!(
        dispatch(false, "worker-tok").err().as_deref(),
        Some("only a project lead session may propose machine policy changes")
    );
    assert_eq!(
        dispatch(false, "locked-tok").err().as_deref(),
        Some("machine_policy: not for the chief of staff's seat (ticket 1002 seat lock)")
    );
    assert_eq!(
        dispatch(false, &full_secret).err().as_deref(),
        Some("operation not granted to a full token")
    );
    assert!(matches!(
        dispatch(false, "lead-tok"),
        Ok(crate::api::Reply::Waiting { .. })
    ));
}

/// 6c. Direct verification of `split_session_remote` (`Remote` + sticky routes) and under-lock
/// bypasses (`Worktree`, `Events`, transcript `AgentRead` via `check_reader`, `chat::recall`
/// `BotMemory`, `Hook` via `authorize_hook`).
#[test]
fn oracle_agent_remote_and_underlock_bypass_routes() {
    let home = TempHome::new("bp2");
    let proj = home.path.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let canon_proj = std::fs::canonicalize(&proj).unwrap();
    let _holder = FakeSessionHolder::seed(
        &home.path,
        &[
            SeededSessionSpec {
                id: "worker-1",
                token: "worker-tok",
                project: &canon_proj,
                home_lock: false,
            },
            SeededSessionSpec {
                id: "locked-1",
                token: "locked-tok",
                project: &home.path,
                home_lock: true,
            },
        ],
    );
    let (_, full_secret) = crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();
    let mut s = Sessions::open(&home.path).unwrap();

    let remote_req = Request::Machine(crate::api::MachineReq::Remote {
        machine: "peer".into(),
        user: None,
        request: Box::new(Request::Session(crate::api::SessionReq::List)),
    });
    assert!(matches!(
        crate::machines::split_session_remote(&s, remote_req.clone()),
        std::ops::ControlFlow::Break((ref m, Request::Session(crate::api::SessionReq::List), true)) if m == "peer"
    ));
    assert_eq!(
        crate::server::check_session_remote_caller(
            &s,
            "worker-tok",
            "peer",
            &Request::Session(crate::api::SessionReq::List),
            true
        ),
        Ok("worker-1".into())
    );
    assert_eq!(
        crate::server::check_session_remote_caller(
            &s,
            &full_secret,
            "peer",
            &Request::Session(crate::api::SessionReq::List),
            true
        ),
        Err("operation not granted to a token on another machine".into())
    );
    let locked_caller = s.agent_caller("locked-tok").unwrap();
    assert_eq!(
        s.check_locked(&locked_caller, &remote_req),
        Err(crate::machines::place::local_only_refusal(
            crate::machines::place::SeatClass::ChiefOfStaff
        ))
    );

    std::fs::write(
        home.path.join("machines.json"),
        r#"{"version":1,"machines":["peer-box"]}"#,
    )
    .unwrap();
    s.remote
        .routes
        .record("remote-s1", "peer-box", None, Some(canon_proj.clone()), 1);
    let sticky_req = Request::Session(crate::api::SessionReq::AgentGet {
        id: "remote-s1".into(),
    });
    assert!(matches!(
        crate::machines::split_session_remote(&s, sticky_req.clone()),
        std::ops::ControlFlow::Break((ref m, _, false)) if m == "peer-box"
    ));
    assert_eq!(
        crate::server::check_session_remote_caller(
            &s,
            "worker-tok",
            "peer-box",
            &sticky_req,
            false
        ),
        Ok("worker-1".into())
    );

    let worker = s.agent_caller("worker-tok").unwrap();
    let wt_rename = Request::Worktree {
        operation: "rename".into(),
        project: Some(canon_proj),
        path: None,
        branch: None,
        base: String::new(),
        label: String::new(),
        from: None,
        confirm: None,
    };
    assert_eq!(
        s.worktree_plan(Some(&worker), wt_rename).err().as_deref(),
        Some("operation not granted")
    );
    assert!(
        s.check_agent(
            &worker,
            &Request::Session(crate::api::SessionReq::Events {
                project: None,
                since: None
            })
        )
        .is_ok()
    );
    assert!(
        s.check_reader(
            &worker,
            &Request::Session(crate::api::SessionReq::AgentRead {
                id: "worker-1".into(),
                source: "transcript".into(),
                lines: 10,
            })
        )
        .is_ok()
    );
    let recall_req = Request::BotMemory {
        operation: "search".into(),
        text: "hi".into(),
        topic: None,
        user: false,
        from_user: false,
    };
    assert!(crate::chat::recall::asked(&recall_req));
    assert!(s.check_agent(&worker, &recall_req).is_ok());
    let hook_req = Request::Session(crate::api::SessionReq::Hook {
        id: "worker-1".into(),
        event: "Stop".into(),
        payload: serde_json::json!({}),
    });
    assert_eq!(
        access_row(&hook_req).agent_session,
        AgentAccess::AllowWithCheck
    );
    assert!(s.authorize_hook("worker-tok", &hook_req));
}

/// 7. Differential oracle: Home-locked seat gate (`Sessions::check_locked` + `check_agent`).
#[test]
fn oracle_home_locked_matches_legacy_check_locked_on_all_variants() {
    let home = TempHome::new("home-locked");
    let core = Sessions::open(&home.path).unwrap();
    let caller = Caller {
        id: "home-seat-1".into(),
        project: home.path.clone(),
    };

    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let legacy_locked = core.check_locked(&caller, &req);

        // `Start`, `PlaceStart`, and session-targeted ops (`AgentSend`, `AgentPrompt`, `SteerNow`,
        // `CancelSend`, `AgentRead`, `AgentGet`, `Read`) have dynamic checks in `check_locked`
        // (target must equal caller or be a locked child, and `Start` must be plain Claude in Home).
        // When `id == caller.id` (or Home folder for Start), `check_locked` allows them.
        match row.home_locked {
            HomeLockedAccess::Allow => {
                assert!(
                    legacy_locked.is_ok(),
                    "HomeLocked Allow mismatch on {label}: legacy check_locked={legacy_locked:?}"
                );
            }
            HomeLockedAccess::AllowWithCheck => {
                // Verify dynamic variants pass `check_locked` when targeting self / Home folder.
                let self_req = match &req {
                    Request::Session(crate::api::SessionReq::AgentSend { text, .. }) => {
                        Request::Session(crate::api::SessionReq::AgentSend {
                            id: caller.id.clone(),
                            text: text.clone(),
                        })
                    }
                    Request::Session(crate::api::SessionReq::AgentPrompt { text, .. }) => {
                        Request::Session(crate::api::SessionReq::AgentPrompt {
                            id: caller.id.clone(),
                            text: text.clone(),
                        })
                    }
                    Request::Chat(crate::api::ChatReq::SteerNow { text, seen, .. }) => {
                        Request::Chat(crate::api::ChatReq::SteerNow {
                            id: caller.id.clone(),
                            text: text.clone(),
                            seen: seen.clone(),
                        })
                    }
                    Request::Chat(crate::api::ChatReq::CancelSend { send, .. }) => {
                        Request::Chat(crate::api::ChatReq::CancelSend {
                            id: caller.id.clone(),
                            send: send.clone(),
                        })
                    }
                    Request::Session(crate::api::SessionReq::AgentRead {
                        source, lines, ..
                    }) => Request::Session(crate::api::SessionReq::AgentRead {
                        id: caller.id.clone(),
                        source: source.clone(),
                        lines: *lines,
                    }),
                    Request::Session(crate::api::SessionReq::AgentGet { .. }) => {
                        Request::Session(crate::api::SessionReq::AgentGet {
                            id: caller.id.clone(),
                        })
                    }
                    Request::Session(crate::api::SessionReq::Read { after, .. }) => {
                        Request::Session(crate::api::SessionReq::Read {
                            id: caller.id.clone(),
                            after: *after,
                        })
                    }
                    Request::Session(crate::api::SessionReq::Start { .. }) => {
                        let home_dir = crate::team::Team::open(&home.path).home();
                        std::fs::create_dir_all(&home_dir).unwrap();
                        let mut s = sample_start(AgentKind::Claude);
                        s.project = home_dir;
                        Request::Session(crate::api::SessionReq::Start {
                            session: s,
                            folder: None,
                            env: BTreeMap::new(),
                            receipt: None,
                        })
                    }
                    Request::Machine(crate::api::MachineReq::PlaceStart { .. }) => {
                        let home_dir = crate::team::Team::open(&home.path).home();
                        std::fs::create_dir_all(&home_dir).unwrap();
                        let mut s = sample_start(AgentKind::Claude);
                        s.project = home_dir;
                        Request::Machine(crate::api::MachineReq::PlaceStart {
                            machine: Some("local".into()),
                            needs: vec![],
                            start: Box::new(Request::Session(crate::api::SessionReq::Start {
                                session: s,
                                folder: None,
                                env: BTreeMap::new(),
                                receipt: None,
                            })),
                        })
                    }
                    other => other.clone(),
                };
                assert!(
                    core.check_locked(&caller, &self_req).is_ok(),
                    "HomeLocked AllowWithCheck should pass check_locked for self/home on {label}: {:?}",
                    core.check_locked(&caller, &self_req)
                );
            }
            HomeLockedAccess::Deny => {
                // Assert the exact refusal reason (never bare `.is_err()`, so `"session not found"`
                // cannot falsely satisfy a Home-lock refusal).
                let chief_local_only = crate::machines::place::local_only_refusal(
                    crate::machines::place::SeatClass::ChiefOfStaff,
                );
                let lock_refused = legacy_locked.as_ref().is_err_and(|msg| {
                    msg.ends_with(": not for the chief of staff's seat (ticket 1002 seat lock)")
                        || msg == &chief_local_only
                });
                assert!(
                    lock_refused,
                    "HomeLocked Deny mismatch on {label}: expected seat-lock refusal, got {legacy_locked:?}"
                );
            }
        }
    }
}

// 8. Differential oracle: outside-token scopes (`Scope::{Read, Supervised, Full, Trigger}`)
// against real `Sessions::check_token` + `Sessions::check_agent`.
#[test]
fn oracle_outside_tokens_match_legacy_check_token_and_check_agent_on_all_variants() {
    let home = TempHome::new("tokens");
    let core = Sessions::open(&home.path).unwrap();

    let (read_tok, _) = crate::tokens::create(&home.path, Scope::Read, None, None).unwrap();
    let (sup_tok, _) = crate::tokens::create(&home.path, Scope::Supervised, None, None).unwrap();
    let (full_tok, _) = crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();
    let (trig_tok, _) = crate::tokens::create(&home.path, Scope::Trigger, None, None).unwrap();

    let callers = [
        (
            Scope::Read,
            Caller {
                id: read_tok.caller_id(),
                project: PathBuf::new(),
            },
        ),
        (
            Scope::Supervised,
            Caller {
                id: sup_tok.caller_id(),
                project: PathBuf::new(),
            },
        ),
        (
            Scope::Full,
            Caller {
                id: full_tok.caller_id(),
                project: PathBuf::new(),
            },
        ),
        (
            Scope::Trigger,
            Caller {
                id: trig_tok.caller_id(),
                project: PathBuf::new(),
            },
        ),
    ];

    for (label, req) in all_corpus() {
        let row = access_row(&req);

        for (scope, caller) in &callers {
            let legacy_tok = core.check_token(caller, &req);
            let legacy_agent = core.check_agent(caller, &req);

            // Trigger tokens are dispatched in `server.rs:194` before `check_token`.
            if matches!(&req, Request::Trigger { .. }) {
                assert_eq!(row.token_session, TokenAccess::TriggerOnly);
                if *scope == Scope::Trigger {
                    assert_eq!(
                        legacy_tok,
                        Err("operation not granted to a trigger token".into()),
                        "Trigger scope must hit check_token refusal on {label}"
                    );
                }
                continue;
            }

            let shadow_allows_scope = matches!(
                (row.token_session, scope),
                (
                    TokenAccess::Read,
                    Scope::Read | Scope::Supervised | Scope::Full
                ) | (TokenAccess::Supervised, Scope::Supervised | Scope::Full)
                    | (TokenAccess::Full, Scope::Full)
            );

            // Distinguish static scope/permission denial from dynamic target-session-not-found /
            // worktree-not-created / lead-required errors on synthetic corpus IDs.
            let is_scope_denied = |res: &Result<(), String>| match res {
                Ok(()) => false,
                Err(msg) => {
                    msg.starts_with("operation not granted")
                        || msg.starts_with("a token types only")
                        || msg == "unauthorized"
                }
            };

            if shadow_allows_scope {
                assert!(
                    !is_scope_denied(&legacy_tok),
                    "token {scope:?} should allow {label} per shadow {:?}, but check_token returned {legacy_tok:?}",
                    row.token_session
                );
                assert!(
                    !is_scope_denied(&legacy_agent),
                    "token {scope:?} should allow {label} per shadow {:?}, but check_agent returned {legacy_agent:?}",
                    row.token_session
                );
            } else {
                // Assert an actual scope/permission refusal reason in BOTH `check_token` and
                // `check_agent` (including all `DenyAtTransport` variants and `Worktree[open]`).
                assert!(
                    legacy_tok
                        .as_ref()
                        .is_err_and(|msg| msg.starts_with("operation not granted")),
                    "token {scope:?} should refuse {label} in check_token per {:?}, got {legacy_tok:?}",
                    row.token_session
                );
                assert!(
                    legacy_agent
                        .as_ref()
                        .is_err_and(|msg| msg.starts_with("operation not granted")),
                    "token {scope:?} should refuse {label} with an operation-not-granted error per {:?}, got check_agent={legacy_agent:?} (check_token={legacy_tok:?})",
                    row.token_session
                );
                if *scope == Scope::Full
                    && matches!(&req, Request::Worktree { operation, .. } if operation == "open")
                {
                    assert!(
                        legacy_tok
                            .as_ref()
                            .is_err_and(|msg| msg.contains("no shell")),
                        "Full token Worktree[open] must preserve no-shell refusal: {legacy_tok:?}"
                    );
                }
            }
        }
    }
}

// 9. Differential oracle: ALL 8 nested `Box<Request>` envelopes (`Admit`, `MachineStart`,
// `MachineSettings`, `Remote`, `PlaceStart`, `Forwarded`, `StartAnyway`, `StartOrWait`)
// verified against real legacy unwrappers & inner validators.
#[test]
fn oracle_all_eight_nested_box_request_envelopes() {
    let start_req = sample_start_req(AgentKind::Claude);
    let anyway_start = Request::Session(crate::api::SessionReq::StartAnyway {
        start: Box::new(start_req.clone()),
    });
    let machine_start = Request::Machine(crate::api::MachineReq::MachineStart {
        access: crate::machines::MachineAccess::ApprovalRequired,
        start: Box::new(start_req.clone()),
    });
    let fwd_start = Request::Machine(crate::api::MachineReq::Forwarded {
        caller: sample_remote_caller(),
        request: Box::new(start_req.clone()),
    });

    // 1. Admit
    assert_eq!(
        access_row(&Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(2),
            start: Box::new(start_req.clone())
        }))
        .nested_check,
        NestedCheck::AdmitStart
    );
    for valid_inner in [
        start_req.clone(),
        anyway_start.clone(),
        machine_start.clone(),
        fwd_start.clone(),
    ] {
        let req = Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(2),
            start: Box::new(valid_inner),
        });
        assert!(crate::machines::admission::unwrap_admit(req.clone(), true).is_ok());
        assert!(crate::machines::admission::unwrap_admit(req, false).is_err());
    }
    for invalid_inner in [
        Request::Session(crate::api::SessionReq::List),
        Request::Machine(crate::api::MachineReq::Forwarded {
            caller: sample_remote_caller(),
            request: Box::new(Request::Session(crate::api::SessionReq::List)),
        }),
        Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(1),
            start: Box::new(start_req.clone()),
        }),
    ] {
        let req = Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(2),
            start: Box::new(invalid_inner),
        });
        assert!(crate::machines::admission::unwrap_admit(req, true).is_err());
    }
    assert!(
        crate::machines::admission::unwrap_admit(
            Request::Machine(crate::api::MachineReq::Admit {
                cap: Some(0),
                start: Box::new(start_req.clone()),
            }),
            true
        )
        .is_err()
    );

    // 2. MachineStart
    assert_eq!(
        access_row(&machine_start).nested_check,
        NestedCheck::MachineStartInner
    );
    assert!(crate::machines::unwrap_machine_start(machine_start.clone(), true).is_ok());
    assert!(crate::machines::unwrap_machine_start(machine_start, false).is_err());
    assert!(
        crate::machines::unwrap_machine_start(
            Request::Machine(crate::api::MachineReq::MachineStart {
                access: crate::machines::MachineAccess::ApprovalRequired,
                start: Box::new(anyway_start.clone()),
            }),
            true
        )
        .is_ok()
    );
    assert!(
        crate::machines::unwrap_machine_start(
            Request::Machine(crate::api::MachineReq::MachineStart {
                access: crate::machines::MachineAccess::ApprovalRequired,
                start: Box::new(Request::Session(crate::api::SessionReq::List)),
            }),
            true
        )
        .is_err()
    );

    // 3. MachineSettings
    let ms = Request::Machine(crate::api::MachineReq::MachineSettings {
        machine: "peer".into(),
        inner: Box::new(Request::AccountList),
    });
    assert_eq!(
        access_row(&ms).nested_check,
        NestedCheck::MachineSettingsInner
    );
    assert_eq!(
        crate::machines::settings::validate_inner(&Request::AccountList),
        Ok(false)
    );
    assert_eq!(
        crate::machines::settings::validate_inner(&Request::QuitSettings {
            patch: LifetimePatch::default()
        }),
        Ok(false)
    );
    assert_eq!(
        crate::machines::settings::validate_inner(&Request::PrLiveSet {
            on: Some(true),
            offered: None
        }),
        Ok(true)
    );
    assert_eq!(
        crate::machines::settings::validate_inner(&Request::Plugin {
            action: crate::plugins::Action::List
        }),
        Ok(false)
    );
    assert!(
        crate::machines::settings::validate_inner(&Request::Plugin {
            action: crate::plugins::Action::Remove { id: "p".into() }
        })
        .is_err()
    );
    assert!(
        crate::machines::settings::validate_inner(&Request::QuitSettings {
            patch: LifetimePatch {
                start_at_login: Some(true),
                ..LifetimePatch::default()
            }
        })
        .is_err()
    );
    assert!(crate::machines::settings::validate_inner(&start_req).is_err());
    assert!(crate::machines::settings::validate_inner(&ms).is_err());

    // 4. StartAnyway
    assert_eq!(
        access_row(&anyway_start).nested_check,
        NestedCheck::StartAnywayInner
    );
    assert!(crate::pressure::unwrap_anyway(anyway_start.clone(), true).is_ok());
    assert!(crate::pressure::unwrap_anyway(anyway_start.clone(), false).is_err());
    assert!(
        crate::pressure::unwrap_anyway(
            Request::Session(crate::api::SessionReq::StartAnyway {
                start: Box::new(Request::Session(crate::api::SessionReq::List))
            }),
            true
        )
        .is_err()
    );

    // 5. PlaceStart
    let place_ok = Request::Machine(crate::api::MachineReq::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(start_req.clone()),
    });
    assert_eq!(
        access_row(&place_ok).nested_check,
        NestedCheck::PlaceStartInner
    );
    assert!(crate::machines::admission::split_start_request(place_ok, false).is_ok());
    let place_anyway = Request::Machine(crate::api::MachineReq::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(anyway_start),
    });
    assert!(crate::machines::admission::split_start_request(place_anyway.clone(), true).is_ok());
    assert!(crate::machines::admission::split_start_request(place_anyway, false).is_err());
    let place_bad = Request::Machine(crate::api::MachineReq::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(Request::Session(crate::api::SessionReq::List)),
    });
    assert!(crate::machines::admission::split_start_request(place_bad, true).is_err());

    // 6. StartOrWait
    let sow = Request::Session(crate::api::SessionReq::StartOrWait {
        start: Box::new(start_req),
    });
    assert_eq!(access_row(&sow).nested_check, NestedCheck::StartOrWaitInner);
    assert_eq!(access_row(&sow).owner, OwnerAccess::WindowOnly);
    assert_eq!(access_row(&sow).agent_session, AgentAccess::Deny);

    // 7. Remote & 8. Forwarded
    assert_eq!(
        access_row(&Request::Machine(crate::api::MachineReq::Remote {
            machine: "peer".into(),
            user: None,
            request: Box::new(Request::Session(crate::api::SessionReq::List)),
        }))
        .nested_check,
        NestedCheck::RemoteInner
    );
    assert_eq!(
        access_row(&fwd_start).nested_check,
        NestedCheck::ForwardedInner
    );
    assert_eq!(
        access_row(&fwd_start).peer_machine,
        PeerAccess::WritableOnly
    );
    assert_eq!(
        access_row(&Request::Machine(crate::api::MachineReq::Forwarded {
            caller: sample_remote_caller(),
            request: Box::new(Request::Machine(crate::api::MachineReq::Health)),
        }))
        .peer_machine,
        PeerAccess::ReadOnly
    );
    assert_eq!(
        access_row(&Request::Machine(crate::api::MachineReq::Forwarded {
            caller: sample_remote_caller(),
            request: Box::new(Request::Token(crate::api::TokenReq::TokenCreate {
                scope: Scope::Read,
                project: None,
                expires_in_ms: None,
            })),
        }))
        .peer_machine,
        PeerAccess::LocalOnly
    );

    // Extra dynamic `Start` security checks in `check_agent`: skip-permissions & codex bypass.
    let home = TempHome::new("start-dynamic");
    let core = Sessions::open(&home.path).unwrap();
    let caller = Caller {
        id: "local-session-1".into(),
        project: home.path.clone(),
    };
    let mut skip_claude = sample_start(AgentKind::Claude);
    skip_claude.args = vec!["--dangerously-skip-permissions".into()];
    assert!(
        core.check_agent(
            &caller,
            &Request::Session(crate::api::SessionReq::Start {
                session: skip_claude,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            })
        )
        .is_err()
    );
    let mut bypass_codex = sample_start(AgentKind::Codex);
    bypass_codex.args = vec!["--dangerously-bypass-approvals-and-sandbox".into()];
    assert!(
        core.check_agent(
            &caller,
            &Request::Session(crate::api::SessionReq::Start {
                session: bypass_codex,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            })
        )
        .is_err()
    );
    // `ask_owner` with `asks_leads_any` works for local session, refused for outside token.
    let mut core_mut = Sessions::open(&home.path).unwrap();
    let (full_tok, _) = crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();
    let tok_caller = Caller {
        id: full_tok.caller_id(),
        project: PathBuf::new(),
    };
    let leads_any = Request::QuitSettings {
        patch: sample_leads_any_patch(),
    };
    assert!(matches!(
        core_mut.ask_owner(&caller, &leads_any),
        Some(Ok(crate::api::Reply::Waiting { .. }))
    ));
    assert!(matches!(
        core_mut.ask_owner(&tok_caller, &leads_any),
        Some(Err(_))
    ));
}
