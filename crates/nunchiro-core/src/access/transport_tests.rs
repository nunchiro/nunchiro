//! Real-transport differential tests:
//! exercises live Unix socket (`server::serve`) and paired browser WebSocket gate
//! (`http::browser::Role::check`) for:
//! - all 10 `DenyAtTransport` variants refused to both a real local session caller and a `Full`
//!   outside token on the live Unix socket,
//! - token revocation turning previously allowed requests into `"unauthorized"`,
//! - nested envelopes (`Admit`, `MachineStart`, `MachineSettings`, `StartAnyway`, `StartOrWait`),
//! - paired browser `Watch` / `Answer` (agent vs owner card) / `Reply` (plain, lone ESC, Shift+Tab)
//!   / `BotFaceGet` / `SessionContext`.

use super::corpus_tests::sample_start_req;
use super::oracle_tests::{FakeSessionHolder, SeededSessionSpec, TempHome};
use super::*;
use crate::api::{AgentKind, Reply, Request};
use crate::sessions::Sessions;
use crate::tokens::Scope;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

fn wait_for_socket(home: &Path) {
    let sock = home.join("core.sock");
    let tok = home.join("core.token");
    for _ in 0..250 {
        if sock.exists()
            && tok.exists()
            && crate::server::call(home, Request::Session(crate::api::SessionReq::List)).is_ok()
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("core socket did not become ready at {}", home.display());
}

fn deny_at_transport_cases(home: &Path) -> Vec<(&'static str, Request, &'static str)> {
    vec![
        (
            "LibsResolve",
            Request::LibsResolve {
                urls: vec![],
                requester: String::new(),
            },
            "operation not granted",
        ),
        (
            "LibsEntry",
            Request::LibsEntry {
                sha384: "abc".into(),
            },
            "operation not granted",
        ),
        (
            "StartAnyway",
            Request::Session(crate::api::SessionReq::StartAnyway {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }),
            "Only you can start a session anyway; a session cannot",
        ),
        (
            "Trigger",
            Request::Trigger {
                action: crate::schedule::triggers::Action::List,
            },
            "operation not granted",
        ),
        (
            "FolderOffer",
            Request::Session(crate::api::SessionReq::FolderOffer {
                id: "s1".into(),
                text: "check /tmp".into(),
            }),
            "folder access is given and removed in the Nunchiro window only",
        ),
        (
            "FolderRemove",
            Request::Session(crate::api::SessionReq::FolderRemove {
                id: "s1".into(),
                folder: home.to_path_buf(),
            }),
            "folder access is given and removed in the Nunchiro window only",
        ),
        (
            "RoomRead",
            Request::RoomRead {
                project: Some(home.to_path_buf()),
                since: None,
                log: None,
            },
            "the whole room is the owner's to read",
        ),
        (
            "RoomPin",
            Request::RoomPin {
                project: Some(home.to_path_buf()),
                message: "m1".into(),
                pinned: true,
            },
            "the whole room is the owner's to read",
        ),
    ]
}

#[test]
fn real_socket_enforces_deny_at_transport_revocation_and_nested_envelopes() {
    let home = TempHome::new("sock");
    let session_secret = "local-session-secret";
    let _holder = FakeSessionHolder::seed(
        &home.path,
        &[SeededSessionSpec {
            id: "local-sess-1",
            token: session_secret,
            project: &home.path,
            home_lock: false,
        }],
    );
    let serve_home = home.path.clone();
    let handle = std::thread::spawn(move || {
        let _ = crate::server::serve(&serve_home);
    });
    wait_for_socket(&home.path);

    let (read_tok, read_secret) =
        crate::tokens::create(&home.path, Scope::Read, None, None).unwrap();
    let (full_tok, full_secret) =
        crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();

    // 1. Read token and real local session token both authenticate and succeed on `List`;
    // `TokenList` (Never) is refused.
    assert!(matches!(
        crate::server::call_with_token(
            &home.path,
            &read_secret,
            Request::Session(crate::api::SessionReq::List)
        ),
        Ok(Reply::Snapshot { .. })
    ));
    assert!(matches!(
        crate::server::call_with_token(
            &home.path,
            session_secret,
            Request::Session(crate::api::SessionReq::List)
        ),
        Ok(Reply::Snapshot { .. })
    ));
    assert!(
        crate::server::call_with_token(
            &home.path,
            &read_secret,
            Request::Token(crate::api::TokenReq::TokenList)
        )
        .is_err()
    );

    // 2. All 10 `DenyAtTransport` variants are refused over the live Unix socket for BOTH
    // a real local session caller token (proving transport/handler refusal, not `tokens::never`)
    // and a `Full` outside token.
    for (label, req, expected_session_err) in deny_at_transport_cases(&home.path) {
        assert_eq!(
            access_row(&req).agent_session,
            AgentAccess::DenyAtTransport,
            "expected DenyAtTransport on {label}"
        );
        let session_res = crate::server::call_with_token(&home.path, session_secret, req.clone());
        assert_eq!(
            session_res.err().as_deref(),
            Some(expected_session_err),
            "real socket must refuse DenyAtTransport variant {label} for real local session caller with exact transport/handler error"
        );
        let tok_res = crate::server::call_with_token(&home.path, &full_secret, req);
        assert!(
            tok_res.is_err(),
            "real socket must refuse DenyAtTransport variant {label} for Full token, got {tok_res:?}"
        );
    }

    // 3. Nested envelopes (`Admit`, `MachineStart`, `MachineSettings`, `StartOrWait`) refused for
    // non-owner on real socket; `StartOrWait` also refused on owner socket (WindowOnly).
    let nested_non_owner = [
        Request::Machine(crate::api::MachineReq::Admit {
            cap: Some(2),
            start: Box::new(sample_start_req(AgentKind::Claude)),
        }),
        Request::Machine(crate::api::MachineReq::MachineStart {
            access: crate::machines::MachineAccess::ApprovalRequired,
            start: Box::new(sample_start_req(AgentKind::Claude)),
        }),
        Request::Machine(crate::api::MachineReq::MachineSettings {
            machine: "peer".into(),
            inner: Box::new(Request::AccountList),
        }),
        crate::api::MachineReq::RoleSkillsSeen.into(),
        crate::api::MachineReq::StorageReport.into(),
        Request::Machine(crate::api::MachineReq::MachineSettings {
            machine: String::new(),
            inner: Box::new(crate::api::MachineReq::RoleSkillsSeen.into()),
        }),
        Request::Session(crate::api::SessionReq::StartOrWait {
            start: Box::new(sample_start_req(AgentKind::Claude)),
        }),
    ];
    for req in nested_non_owner {
        for token in [full_secret.as_str(), session_secret] {
            assert!(
                crate::server::call_with_token(&home.path, token, req.clone()).is_err(),
                "real socket must refuse nested envelope for non-owner"
            );
        }
    }
    assert!(
        crate::server::call(
            &home.path,
            Request::Session(crate::api::SessionReq::StartOrWait {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            })
        )
        .is_err(),
        "StartOrWait must be refused on owner socket (WindowOnly)"
    );

    // 4. Hook own-id vs foreign-id and empty/invalid tokens on the live Unix socket.
    let own_hook = Request::Session(crate::api::SessionReq::Hook {
        id: "local-sess-1".into(),
        event: "Stop".into(),
        payload: serde_json::json!({}),
    });
    let foreign_hook = Request::Session(crate::api::SessionReq::Hook {
        id: "other-session".into(),
        event: "Stop".into(),
        payload: serde_json::json!({}),
    });
    assert!(
        crate::server::call_with_token(&home.path, session_secret, own_hook).is_ok(),
        "live socket must allow a session's own Hook via authorize_hook"
    );
    assert_eq!(
        crate::server::call_with_token(&home.path, session_secret, foreign_hook)
            .err()
            .as_deref(),
        Some("operation not granted"),
        "live socket must refuse a session's Hook targeting another session"
    );
    for bad_token in ["", "not-a-valid-token"] {
        assert_eq!(
            crate::server::call_with_token(
                &home.path,
                bad_token,
                Request::Session(crate::api::SessionReq::List)
            )
            .err()
            .as_deref(),
            Some("unauthorized"),
            "live socket must refuse empty/invalid token {bad_token:?}"
        );
    }

    // 5. Token revocation immediately refuses previously allowed `List` with `"unauthorized"`.
    crate::tokens::revoke(&home.path, &read_tok.id).unwrap();
    let revoked_res = crate::server::call_with_token(
        &home.path,
        &read_secret,
        Request::Session(crate::api::SessionReq::List),
    );
    assert_eq!(revoked_res.err().as_deref(), Some("unauthorized"));

    crate::tokens::revoke(&home.path, &full_tok.id).unwrap();
    let revoked_full = crate::server::call_with_token(
        &home.path,
        &full_secret,
        Request::Session(crate::api::SessionReq::List),
    );
    assert_eq!(revoked_full.err().as_deref(), Some("unauthorized"));

    // Clean shutdown of the test core.
    let _ = crate::server::call(&home.path, Request::Stop);
    let _ = handle.join();
}

#[test]
fn paired_browser_role_enforces_watch_answer_reply_and_owner_card_isolation() {
    let home = TempHome::new("browser-role");
    let mut sessions = Sessions::open(&home.path).unwrap();
    // Seed a real owner waiting card in the queue so `Role::check` must refuse answering it.
    let owner_item = sessions
        .queue
        .ask_owner("s1", crate::queue::OwnerAsk::LeadAccounts)
        .unwrap();
    let registry = Mutex::new(sessions);

    let role = crate::http::browser::Role {
        device: crate::http::browser::BrowserDevice {
            id: "dev-1".into(),
            name: "Phone".into(),
            token_sha256: "h".into(),
            created_ms: 1,
            last_used_ms: 1,
            peer: "127.0.0.1".into(),
        },
        browser: crate::http::browser::of(&home.path),
    };

    let frame = |req: &Request| serde_json::json!({ "id": 1, "request": req }).to_string();

    // Watch allowed (`List`, `BotFaceGet { id, stage: None }`, `SessionContext { refresh: false }`).
    for req in [
        Request::Session(crate::api::SessionReq::List),
        Request::BotFaceGet {
            id: Some("bot-1".into()),
            stage: None,
            sha16: "0123456789abcdef".into(),
        },
        Request::Chat(crate::api::ChatReq::SessionContext {
            id: "s1".into(),
            refresh: false,
        }),
    ] {
        assert_eq!(access_row(&req).paired_browser, BrowserAccess::Watch);
        assert!(role.check(&frame(&req), &registry).is_ok());
    }

    // Dynamic denials (`BotFaceGet` with `stage`, `SessionContext { refresh: true }`, `SendText` Shift+Tab).
    for req in [
        Request::BotFaceGet {
            id: None,
            stage: Some("stg-1".into()),
            sha16: "0123456789abcdef".into(),
        },
        Request::Chat(crate::api::ChatReq::SessionContext {
            id: "s1".into(),
            refresh: true,
        }),
        Request::Chat(crate::api::ChatReq::SendText {
            id: "s1".into(),
            text: "\x1b[Z".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        }),
        Request::Token(crate::api::TokenReq::TokenList),
    ] {
        assert_eq!(access_row(&req).paired_browser, BrowserAccess::Deny);
        assert!(role.check(&frame(&req), &registry).is_err());
    }

    // Reply allowed for plain text and lone ESC.
    for text in ["hello", "\x1b"] {
        let req = Request::Chat(crate::api::ChatReq::SendText {
            id: "s1".into(),
            text: text.into(),
            seen: vec![],
            composer: false,
            unheard: false,
        });
        assert_eq!(access_row(&req).paired_browser, BrowserAccess::Reply);
        assert!(role.check(&frame(&req), &registry).is_ok());
    }

    // Answer: allowed for non-owner item, refused for owner waiting card.
    let agent_answer = Request::Approval(crate::api::ApprovalReq::Answer {
        item: "agent-item-99".into(),
        answer: crate::queue::Answer::Deny,
        confirmed: false,
    });
    assert_eq!(
        access_row(&agent_answer).paired_browser,
        BrowserAccess::Answer
    );
    assert!(role.check(&frame(&agent_answer), &registry).is_ok());

    let owner_answer = Request::Approval(crate::api::ApprovalReq::Answer {
        item: owner_item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: true,
    });
    assert_eq!(
        role.check(&frame(&owner_answer), &registry),
        Err("answer this on the Mac".into())
    );
}

#[test]
fn authorize_binds_classified_request_for_core_and_hands_wire_enums() {
    let authed_req = authorize(
        Request::Session(crate::api::SessionReq::List),
        CallerClass::OwnerSocket,
    )
    .expect("owner socket allowed on List");
    assert_eq!(
        authed_req.access(),
        access_row(&Request::Session(crate::api::SessionReq::List))
    );
    assert!(matches!(
        authed_req.into_request(),
        Request::Session(crate::api::SessionReq::List)
    ));

    assert_eq!(
        authorize(
            Request::Token(crate::api::TokenReq::TokenList),
            CallerClass::SessionAgent { home_locked: false }
        )
        .unwrap_err(),
        AuthRefusal::AgentDenied
    );

    let authed_hands = authorize(nunchiro_wire::HandsReq::Ping, CallerClass::OwnerWindow)
        .expect("owner window allowed on HandsReq::Ping");
    assert_eq!(
        authed_hands.access(),
        nunchiro_wire::HandsReq::Ping.access()
    );
    assert_eq!(authed_hands.into_request(), nunchiro_wire::HandsReq::Ping);

    assert_eq!(
        authorize(
            nunchiro_wire::HandsReq::Status,
            CallerClass::SessionAgent { home_locked: false }
        ),
        Err(AuthRefusal::AgentDenied)
    );
}

#[test]
fn migrated_browser_step_page_ops_refuse_paired_browsers_and_outside_tokens() {
    use nunchiro_wire::{BrowserReq, PageReq, PageTemplate, StepReq, Verb};
    let ops: Vec<(&str, serde_json::Value)> = vec![
        (
            "browser",
            serde_json::to_value(BrowserReq::Browser {
                verb: Verb::Tabs {},
                note: None,
            })
            .unwrap(),
        ),
        (
            "browser_taken",
            serde_json::to_value(BrowserReq::BrowserTaken { space: "s1".into() }).unwrap(),
        ),
        (
            "browser_next",
            serde_json::to_value(BrowserReq::BrowserNext).unwrap(),
        ),
        (
            "browser_done",
            serde_json::to_value(BrowserReq::BrowserDone {
                id: 1,
                result: Ok(serde_json::json!({})),
            })
            .unwrap(),
        ),
        (
            "step_shot",
            serde_json::to_value(StepReq::StepShot {
                sha: "a".repeat(64),
            })
            .unwrap(),
        ),
        (
            "page_list",
            serde_json::to_value(PageReq::PageList).unwrap(),
        ),
        (
            "role_skills",
            serde_json::json!({"op": "role_skills", "operation": "preview", "role": "builder"}),
        ),
        (
            "role_skill_read",
            serde_json::json!({"op": "role_skill_read", "name": "first"}),
        ),
        (
            "page_get",
            serde_json::to_value(PageReq::PageGet { id: "p1".into() }).unwrap(),
        ),
        (
            "page_put",
            serde_json::to_value(PageReq::PagePut {
                id: "p1".into(),
                template: PageTemplate::Brief,
                title: "Brief".into(),
                data: serde_json::json!({}),
            })
            .unwrap(),
        ),
        (
            "page_ask",
            serde_json::to_value(PageReq::PageAsk {
                id: "p1".into(),
                text: "hi".into(),
            })
            .unwrap(),
        ),
    ];

    for (label, req_val) in &ops {
        let frame = serde_json::json!({ "id": 1, "request": req_val }).to_string();
        assert_eq!(
            crate::http::browser::allowed(&frame),
            Err("not allowed from the browser".into()),
            "paired browser must be strictly refused on migrated op {label}"
        );
    }

    for scope in [
        TokenScope::Read,
        TokenScope::Supervised,
        TokenScope::Full,
        TokenScope::Trigger,
    ] {
        let caller = CallerClass::OutsideToken { scope };
        assert_eq!(
            authorize(BrowserReq::BrowserNext, caller),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(
                BrowserReq::Browser {
                    verb: Verb::Tabs {},
                    note: None,
                },
                caller
            ),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(BrowserReq::BrowserTaken { space: "s1".into() }, caller),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(
                BrowserReq::BrowserDone {
                    id: 1,
                    result: Ok(serde_json::json!({})),
                },
                caller
            ),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(
                StepReq::StepShot {
                    sha: "a".repeat(64),
                },
                caller
            ),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(PageReq::PageList, caller),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(PageReq::PageGet { id: "p1".into() }, caller),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(
                PageReq::PagePut {
                    id: "p1".into(),
                    template: PageTemplate::Brief,
                    title: "Brief".into(),
                    data: serde_json::json!({}),
                },
                caller
            ),
            Err(AuthRefusal::TokenDenied)
        );
        assert_eq!(
            authorize(
                PageReq::PageAsk {
                    id: "p1".into(),
                    text: "hi".into(),
                },
                caller
            ),
            Err(AuthRefusal::TokenDenied)
        );
    }
}
