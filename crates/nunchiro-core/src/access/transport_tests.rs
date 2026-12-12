//! Real-transport differential tests (verdict-fable G5):
//! exercises live Unix socket (`server::serve`) and paired browser WebSocket gate
//! (`http::browser::Role::check`) for:
//! - all 10 `DenyAtTransport` variants refused to outside tokens on the real socket,
//! - token revocation turning previously allowed requests into `"unauthorized"`,
//! - nested envelopes (`Admit`, `MachineStart`, `MachineSettings`, `StartAnyway`, `StartOrWait`),
//! - paired browser `Watch` / `Answer` (agent vs owner card) / `Reply` (plain, lone ESC, Shift+Tab)
//!   / `BotFaceGet` / `SessionContext`.

use super::corpus_tests::sample_start_req;
use super::oracle_tests::TempHome;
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
        if sock.exists() && tok.exists() && crate::server::call(home, Request::List).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("core socket did not become ready at {}", home.display());
}

#[test]
fn real_socket_enforces_deny_at_transport_revocation_and_nested_envelopes() {
    let home = TempHome::new("socket-diff");
    let serve_home = home.path.clone();
    let handle = std::thread::spawn(move || {
        let _ = crate::server::serve(&serve_home);
    });
    wait_for_socket(&home.path);

    let (read_tok, read_secret) =
        crate::tokens::create(&home.path, Scope::Read, None, None).unwrap();
    let (full_tok, full_secret) =
        crate::tokens::create(&home.path, Scope::Full, None, None).unwrap();

    // 1. Read token succeeds on `List` (Read) and is refused on `TokenList` (Never).
    assert!(matches!(
        crate::server::call_with_token(&home.path, &read_secret, Request::List),
        Ok(Reply::Snapshot { .. })
    ));
    assert!(crate::server::call_with_token(&home.path, &read_secret, Request::TokenList).is_err());

    // 2. All 10 `DenyAtTransport` variants are refused for a `Full` token over the real socket.
    let deny_at_transport = [
        ("BrowserNext", Request::BrowserNext),
        (
            "BrowserDone",
            Request::BrowserDone {
                id: 1,
                result: Ok(serde_json::json!({})),
            },
        ),
        (
            "LibsResolve",
            Request::LibsResolve {
                urls: vec![],
                requester: String::new(),
            },
        ),
        (
            "LibsEntry",
            Request::LibsEntry {
                sha384: "abc".into(),
            },
        ),
        (
            "StartAnyway",
            Request::StartAnyway {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            },
        ),
        (
            "Trigger",
            Request::Trigger {
                action: crate::schedule::triggers::Action::List,
            },
        ),
        (
            "FolderOffer",
            Request::FolderOffer {
                id: "s1".into(),
                text: "check /tmp".into(),
            },
        ),
        (
            "FolderRemove",
            Request::FolderRemove {
                id: "s1".into(),
                folder: home.path.clone(),
            },
        ),
        (
            "RoomRead",
            Request::RoomRead {
                project: None,
                since: None,
                log: None,
            },
        ),
        (
            "RoomPin",
            Request::RoomPin {
                project: None,
                message: "m1".into(),
                pinned: true,
            },
        ),
    ];
    for (label, req) in deny_at_transport {
        assert_eq!(
            access_row(&req).agent_session,
            AgentAccess::DenyAtTransport,
            "expected DenyAtTransport on {label}"
        );
        let res = crate::server::call_with_token(&home.path, &full_secret, req);
        assert!(
            res.is_err(),
            "real socket must refuse DenyAtTransport variant {label} for Full token, got {res:?}"
        );
    }

    // 3. Nested envelopes (`Admit`, `MachineStart`, `MachineSettings`, `StartOrWait`) refused for
    // non-owner on real socket; `StartOrWait` also refused on owner socket (WindowOnly).
    let nested_non_owner = [
        Request::Admit {
            cap: Some(2),
            start: Box::new(sample_start_req(AgentKind::Claude)),
        },
        Request::MachineStart {
            access: crate::machines::MachineAccess::ApprovalRequired,
            start: Box::new(sample_start_req(AgentKind::Claude)),
        },
        Request::MachineSettings {
            machine: "peer".into(),
            inner: Box::new(Request::AccountList),
        },
        Request::StartOrWait {
            start: Box::new(sample_start_req(AgentKind::Claude)),
        },
    ];
    for req in nested_non_owner {
        assert!(
            crate::server::call_with_token(&home.path, &full_secret, req).is_err(),
            "real socket must refuse nested envelope for non-owner"
        );
    }
    assert!(
        crate::server::call(
            &home.path,
            Request::StartOrWait {
                start: Box::new(sample_start_req(AgentKind::Claude)),
            }
        )
        .is_err(),
        "StartOrWait must be refused on owner socket (WindowOnly)"
    );

    // 4. Token revocation immediately refuses previously allowed `List` with `"unauthorized"`.
    crate::tokens::revoke(&home.path, &read_tok.id).unwrap();
    let revoked_res = crate::server::call_with_token(&home.path, &read_secret, Request::List);
    assert_eq!(revoked_res.err().as_deref(), Some("unauthorized"));

    crate::tokens::revoke(&home.path, &full_tok.id).unwrap();
    let revoked_full = crate::server::call_with_token(&home.path, &full_secret, Request::List);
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
        Request::List,
        Request::BotFaceGet {
            id: Some("bot-1".into()),
            stage: None,
            sha16: "0123456789abcdef".into(),
        },
        Request::SessionContext {
            id: "s1".into(),
            refresh: false,
        },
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
        Request::SessionContext {
            id: "s1".into(),
            refresh: true,
        },
        Request::SendText {
            id: "s1".into(),
            text: "\x1b[Z".into(),
            seen: vec![],
            composer: false,
            unheard: false,
        },
        Request::TokenList,
    ] {
        assert_eq!(access_row(&req).paired_browser, BrowserAccess::Deny);
        assert!(role.check(&frame(&req), &registry).is_err());
    }

    // Reply allowed for plain text and lone ESC.
    for text in ["hello", "\x1b"] {
        let req = Request::SendText {
            id: "s1".into(),
            text: text.into(),
            seen: vec![],
            composer: false,
            unheard: false,
        };
        assert_eq!(access_row(&req).paired_browser, BrowserAccess::Reply);
        assert!(role.check(&frame(&req), &registry).is_ok());
    }

    // Answer: allowed for non-owner item, refused for owner waiting card.
    let agent_answer = Request::Answer {
        item: "agent-item-99".into(),
        answer: crate::queue::Answer::Deny,
        confirmed: false,
    };
    assert_eq!(
        access_row(&agent_answer).paired_browser,
        BrowserAccess::Answer
    );
    assert!(role.check(&frame(&agent_answer), &registry).is_ok());

    let owner_answer = Request::Answer {
        item: owner_item,
        answer: crate::queue::Answer::AllowOnce,
        confirmed: true,
    };
    assert_eq!(
        role.check(&frame(&owner_answer), &registry),
        Err("answer this on the Mac".into())
    );
}
