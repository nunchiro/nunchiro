//! Differential oracle tests comparing `access::access_row()` against EVERY real legacy
//! permission gate in `nunchiro-core` across all 241 `Request` variants plus dynamic and
//! nested-envelope cases.
//!
//! Any mismatch between the shadow table and a real legacy gate fails the test immediately.

use super::corpus_tests::{
    canonical_corpus, dynamic_corpus, sample_leads_any_patch, sample_remote_caller, sample_start,
    sample_start_req,
};
use super::*;
use crate::api::{AgentKind, LifetimePatch, Request};
use crate::grants::Caller;
use crate::sessions::Sessions;
use crate::tokens::Scope;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct TempHome {
    pub path: PathBuf,
}

impl TempHome {
    pub(super) fn new(tag: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("nt-access-{tag}-{}-{n}", std::process::id()));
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

/// 1. Differential oracle: paired browser gate (`http/browser.rs::request_allowed` + `allowed`).
#[test]
fn oracle_paired_browser_matches_legacy_gate_on_all_variants() {
    for (label, req) in all_corpus() {
        let row = access_row(&req);
        let frame_json = serde_json::json!({ "id": 1, "request": &req }).to_string();
        let legacy_frame = crate::http::browser::allowed(&frame_json);
        let legacy_allowed = legacy_frame.is_ok();
        let legacy_action = legacy_frame.ok().flatten();

        let shadow_allowed = row.paired_browser != BrowserAccess::Deny;
        assert_eq!(
            shadow_allowed,
            legacy_allowed,
            "paired_browser mismatch on {label}: shadow={:?}, legacy allowed()={:?}, request_allowed={}",
            row.paired_browser,
            crate::http::browser::allowed(&frame_json),
            crate::http::browser::request_allowed(&req),
        );

        match row.paired_browser {
            BrowserAccess::Watch => assert_eq!(
                legacy_action, None,
                "paired_browser Watch should emit no notice action on {label}"
            ),
            BrowserAccess::Answer => assert_eq!(
                legacy_action,
                Some("answer"),
                "paired_browser Answer notice mismatch on {label}"
            ),
            BrowserAccess::Reply => assert_eq!(
                legacy_action,
                Some("reply"),
                "paired_browser Reply notice mismatch on {label}"
            ),
            BrowserAccess::Deny => assert!(!legacy_allowed),
            BrowserAccess::Outbox | BrowserAccess::Ask => {
                panic!(
                    "reserved future phone scope should not be assigned in shadow table on {label}"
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

/// 3. Differential oracle: peer forwarding local-only gate (`server/remote.rs::remote_from_owner`
/// + `browser::serve_checked` for `Remote { Browser* }`).
#[test]
fn oracle_peer_local_only_matches_legacy_remote_from_owner_on_all_variants() {
    let home = TempHome::new("peer-local");
    let sessions = Arc::new(Mutex::new(Sessions::open(&home.path).unwrap()));
    let stopping = Arc::new(AtomicBool::new(false));

    for (label, req) in all_corpus() {
        let row = access_row(&req);

        // First check `browser::serve_checked` interception of `Remote { Browser* }` / `Forwarded { Browser* }`.
        let wrapped_remote = Request::Remote {
            machine: "no-such-peer".into(),
            request: Box::new(req.clone()),
        };
        let browser_refused = crate::browser::serve_checked(
            &home.path,
            true,
            &wrapped_remote,
            || Err("unused".into()),
            |_, _| Err("unused".into()),
        )
        .is_some_and(|r| r.is_err());

        let legacy_local_only = if browser_refused {
            true
        } else if let Request::Forwarded { .. } = &req {
            // `browser::serve_checked` checks `Forwarded { Browser* }` directly on arrival.
            crate::browser::serve_checked(
                &home.path,
                true,
                &req,
                || Err("unused".into()),
                |_, _| Err("unused".into()),
            )
            .is_some_and(|r| r.is_err())
        } else {
            let res = crate::server::remote_from_owner(
                &sessions,
                &home.path,
                "owner-tok",
                "no-such-peer".into(),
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

/// 6. Differential oracle: local session-agent gate (`Sessions::check_agent` + `Sessions::ask_owner`).
#[test]
fn oracle_agent_session_matches_legacy_check_agent_and_ask_owner_on_all_variants() {
    let home = TempHome::new("agent-session");
    let mut core = Sessions::open(&home.path).unwrap();
    let caller = Caller {
        id: "local-session-1".into(),
        project: home.path.clone(),
    };

    for (label, req) in all_corpus() {
        let row = access_row(&req);

        // `ask_owner` intercepts before `check_agent` in `server.rs:398`.
        let legacy_ask = core.ask_owner(&caller, &req).is_some();
        let legacy_check = core.check_agent(&caller, &req);

        // Note: `MachinePolicy::Propose` is dispatched pre-lock via `dispatch_policy` before `check_agent`.
        let is_machine_policy_propose = matches!(
            &req,
            Request::MachinePolicy {
                action: crate::machines::policy::Action::Propose { .. }
            }
        );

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
                assert!(
                    legacy_check.is_ok(),
                    "DenyAtTransport variant {label} should pass legacy check_agent wildcard, got {legacy_check:?}"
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
                    Request::ScheduleList | Request::SessionTidy { .. } | Request::Routine { .. }
                );
                if is_machine_policy_propose || requires_lead_seat {
                    // `MachinePolicy::Propose` is handled pre-lock by `dispatch_policy` before `check_agent`.
                    // `ScheduleList` / `SessionTidy` / read-only `Routine` call `schedule_reach(caller)`,
                    // which returns `Err("operation not granted")` for non-lead sessions.
                    assert_eq!(
                        legacy_check,
                        Err("operation not granted".into()),
                        "expected lead/pre-lock gate refusal for non-lead caller on {label}"
                    );
                } else {
                    // Must not hit the static `"operation not granted"` denial on canonical valid inputs.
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

        // `Browser` is handled pre-lock by `authorize_browser_caller` (which has its own
        // Home-locked Reach + Named Bot Profile check, separate from `check_locked::OPS`).
        if matches!(&req, Request::Browser { .. }) {
            assert_eq!(row.home_locked, HomeLockedAccess::AllowWithCheck);
            continue;
        }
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
                    Request::AgentSend { text, .. } => Request::AgentSend {
                        id: caller.id.clone(),
                        text: text.clone(),
                    },
                    Request::AgentPrompt { text, .. } => Request::AgentPrompt {
                        id: caller.id.clone(),
                        text: text.clone(),
                    },
                    Request::SteerNow { text, seen, .. } => Request::SteerNow {
                        id: caller.id.clone(),
                        text: text.clone(),
                        seen: seen.clone(),
                    },
                    Request::CancelSend { send, .. } => Request::CancelSend {
                        id: caller.id.clone(),
                        send: send.clone(),
                    },
                    Request::AgentRead { source, lines, .. } => Request::AgentRead {
                        id: caller.id.clone(),
                        source: source.clone(),
                        lines: *lines,
                    },
                    Request::AgentGet { .. } => Request::AgentGet {
                        id: caller.id.clone(),
                    },
                    Request::Read { after, .. } => Request::Read {
                        id: caller.id.clone(),
                        after: *after,
                    },
                    Request::Start { .. } => {
                        let home_dir = crate::team::Team::open(&home.path).home();
                        std::fs::create_dir_all(&home_dir).unwrap();
                        let mut s = sample_start(AgentKind::Claude);
                        s.project = home_dir;
                        Request::Start {
                            session: s,
                            folder: None,
                            env: BTreeMap::new(),
                            receipt: None,
                        }
                    }
                    Request::PlaceStart { .. } => {
                        let home_dir = crate::team::Team::open(&home.path).home();
                        std::fs::create_dir_all(&home_dir).unwrap();
                        let mut s = sample_start(AgentKind::Claude);
                        s.project = home_dir;
                        Request::PlaceStart {
                            machine: Some("local".into()),
                            needs: vec![],
                            start: Box::new(Request::Start {
                                session: s,
                                folder: None,
                                env: BTreeMap::new(),
                                receipt: None,
                            }),
                        }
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
                // Note: `BotTemplateInstall[apply/confirmed/review_all]` passes `check_locked::OPS`
                // by op name, then is refused by `check_agent`. Verify combined refusal holds!
                let combined_refused =
                    legacy_locked.is_err() || core.check_agent(&caller, &req).is_err();
                assert!(
                    combined_refused,
                    "HomeLocked Deny mismatch on {label}: both check_locked and check_agent passed"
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
                    assert!(legacy_tok.is_err()); // `check_token` refuses Trigger; `triggers::asked` handles it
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
                // `DenyAtTransport` variants (Libs*, StartAnyway, FolderOffer/Remove) pass `check_token(Full)`
                // only because server/handler refuses non-owner before/at dispatch (tested in transport_tests).
                if *scope == Scope::Full && row.agent_session == AgentAccess::DenyAtTransport {
                    continue;
                }
                assert!(
                    legacy_agent.is_err(),
                    "token {scope:?} should refuse {label} per shadow {:?}, but legacy check_agent returned Ok(())",
                    row.token_session
                );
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
    let anyway_start = Request::StartAnyway {
        start: Box::new(start_req.clone()),
    };
    let machine_start = Request::MachineStart {
        access: crate::machines::MachineAccess::ApprovalRequired,
        start: Box::new(start_req.clone()),
    };
    let fwd_start = Request::Forwarded {
        caller: sample_remote_caller(),
        request: Box::new(start_req.clone()),
    };

    // 1. Admit
    assert_eq!(
        access_row(&Request::Admit {
            cap: Some(2),
            start: Box::new(start_req.clone())
        })
        .nested_check,
        NestedCheck::AdmitStart
    );
    for valid_inner in [
        start_req.clone(),
        anyway_start.clone(),
        machine_start.clone(),
        fwd_start.clone(),
    ] {
        let req = Request::Admit {
            cap: Some(2),
            start: Box::new(valid_inner),
        };
        assert!(crate::machines::admission::unwrap_admit(req.clone(), true).is_ok());
        assert!(crate::machines::admission::unwrap_admit(req, false).is_err());
    }
    for invalid_inner in [
        Request::List,
        Request::Forwarded {
            caller: sample_remote_caller(),
            request: Box::new(Request::List),
        },
        Request::Admit {
            cap: Some(1),
            start: Box::new(start_req.clone()),
        },
    ] {
        let req = Request::Admit {
            cap: Some(2),
            start: Box::new(invalid_inner),
        };
        assert!(crate::machines::admission::unwrap_admit(req, true).is_err());
    }
    assert!(
        crate::machines::admission::unwrap_admit(
            Request::Admit {
                cap: Some(0),
                start: Box::new(start_req.clone()),
            },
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
            Request::MachineStart {
                access: crate::machines::MachineAccess::ApprovalRequired,
                start: Box::new(anyway_start.clone()),
            },
            true
        )
        .is_ok()
    );
    assert!(
        crate::machines::unwrap_machine_start(
            Request::MachineStart {
                access: crate::machines::MachineAccess::ApprovalRequired,
                start: Box::new(Request::List),
            },
            true
        )
        .is_err()
    );

    // 3. MachineSettings
    let ms = Request::MachineSettings {
        machine: "peer".into(),
        inner: Box::new(Request::AccountList),
    };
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
            Request::StartAnyway {
                start: Box::new(Request::List)
            },
            true
        )
        .is_err()
    );

    // 5. PlaceStart
    let place_ok = Request::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(start_req.clone()),
    };
    assert_eq!(
        access_row(&place_ok).nested_check,
        NestedCheck::PlaceStartInner
    );
    assert!(crate::machines::admission::split_start_request(place_ok, false).is_ok());
    let place_anyway = Request::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(anyway_start),
    };
    assert!(crate::machines::admission::split_start_request(place_anyway.clone(), true).is_ok());
    assert!(crate::machines::admission::split_start_request(place_anyway, false).is_err());
    let place_bad = Request::PlaceStart {
        machine: Some("local".into()),
        needs: vec![],
        start: Box::new(Request::List),
    };
    assert!(crate::machines::admission::split_start_request(place_bad, true).is_err());

    // 6. StartOrWait
    let sow = Request::StartOrWait {
        start: Box::new(start_req),
    };
    assert_eq!(access_row(&sow).nested_check, NestedCheck::StartOrWaitInner);
    assert_eq!(access_row(&sow).owner, OwnerAccess::WindowOnly);
    assert_eq!(access_row(&sow).agent_session, AgentAccess::Deny);

    // 7. Remote & 8. Forwarded
    assert_eq!(
        access_row(&Request::Remote {
            machine: "peer".into(),
            request: Box::new(Request::List),
        })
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
        access_row(&Request::Forwarded {
            caller: sample_remote_caller(),
            request: Box::new(Request::Health),
        })
        .peer_machine,
        PeerAccess::ReadOnly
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
            &Request::Start {
                session: skip_claude,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            }
        )
        .is_err()
    );
    let mut bypass_codex = sample_start(AgentKind::Codex);
    bypass_codex.args = vec!["--dangerously-bypass-approvals-and-sandbox".into()];
    assert!(
        core.check_agent(
            &caller,
            &Request::Start {
                session: bypass_codex,
                folder: None,
                env: BTreeMap::new(),
                receipt: None,
            }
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
