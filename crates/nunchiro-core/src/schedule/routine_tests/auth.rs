use super::super::routine::{Action, InputSource, RoutineMode};
use super::{known, make_run, temp_home};
use crate::api::{Reply, Request};
use crate::grants::Caller;
use crate::sessions::Sessions;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn set_req(entry_id: &str) -> Request {
    Request::Routine {
        action: Action::Set {
            entry_id: entry_id.into(),
            mode: RoutineMode::Alongside,
            inputs: vec![InputSource::Digest],
            page: Some("brief".into()),
            min_force_hours: Some(24),
        },
    }
}

fn clear_req(entry_id: &str) -> Request {
    Request::Routine {
        action: Action::Clear {
            entry_id: entry_id.into(),
        },
    }
}

fn list_req() -> Request {
    Request::Routine {
        action: Action::List,
    }
}

fn status_req(entry_id: &str) -> Request {
    Request::Routine {
        action: Action::Status {
            entry_id: entry_id.into(),
        },
    }
}

#[test]
fn owner_can_set_list_status_clear_while_browser_remote_and_tokens_are_refused() {
    let utc = |_: i64| 0;
    let dir = temp_home("auth-surfaces");
    let mut core = Sessions::open(&dir).unwrap();
    let entry = core
        .schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();

    // Owner succeeds on Set, List, Status, Clear.
    let set_reply = core.handle(set_req(&entry.id)).unwrap();
    assert!(matches!(set_reply, Reply::Routines { ref routines } if routines.len() == 1));
    let list_reply = core.handle(list_req()).unwrap();
    assert!(matches!(list_reply, Reply::Routines { ref routines } if routines.len() == 1));
    let status_reply = core.handle(status_req(&entry.id)).unwrap();
    assert!(matches!(status_reply, Reply::Routines { ref routines } if routines.len() == 1));

    // Browser/mobile role refuses every routine op (read and write).
    for r in [
        list_req(),
        status_req(&entry.id),
        set_req(&entry.id),
        clear_req(&entry.id),
    ] {
        let frame = serde_json::json!({ "id": 1, "request": &r }).to_string();
        assert!(
            crate::http::browser::allowed(&frame).is_err(),
            "browser allowed {r:?}"
        );
    }

    // Outside token caller is refused on every routine op (read and write).
    let tok_caller = Caller {
        id: format!("{}tok1", crate::tokens::CALLER),
        project: dir.clone(),
    };
    for r in [
        list_req(),
        status_req(&entry.id),
        set_req(&entry.id),
        clear_req(&entry.id),
    ] {
        assert!(
            core.check_agent(&tok_caller, &r).is_err(),
            "token allowed {r:?}"
        );
    }

    // Remote forwarding from owner refuses every routine op.
    let arc = Arc::new(Mutex::new(core));
    let stopping = Arc::new(AtomicBool::new(false));
    for r in [
        list_req(),
        status_req(&entry.id),
        set_req(&entry.id),
        clear_req(&entry.id),
    ] {
        let res =
            crate::server::remote_from_owner(&arc, &dir, "tok", "peer".into(), None, r, &stopping);
        assert!(res.is_err(), "remote_from_owner must refuse routine ops");
    }

    // Owner clears the routine cleanly.
    let cleared = arc.lock().unwrap().handle(clear_req(&entry.id)).unwrap();
    assert!(matches!(cleared, Reply::Routines { ref routines } if routines.is_empty()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn agent_and_lead_callers_cannot_mutate_sidecar_and_locked_seat_refuses_mutations() {
    let utc = |_: i64| 0;
    let dir = temp_home("auth-agents");
    let mut core = Sessions::open(&dir).unwrap();
    let entry = core
        .schedules
        .add(
            make_run(&dir),
            "08:30".into(),
            true,
            None,
            &known(&dir),
            0,
            &utc,
        )
        .unwrap();
    core.handle(set_req(&entry.id)).unwrap();

    let worker = Caller {
        id: "worker-1".into(),
        project: dir.clone(),
    };
    // Plain worker session is refused on both reads and mutations.
    for r in [
        list_req(),
        status_req(&entry.id),
        set_req(&entry.id),
        clear_req(&entry.id),
    ] {
        assert!(
            core.check_agent(&worker, &r).is_err(),
            "worker allowed {r:?}"
        );
    }

    // Locked Home lead seat check: refuses Set and Clear mutations!
    assert!(core.check_locked(&worker, &set_req(&entry.id)).is_err());
    assert!(core.check_locked(&worker, &clear_req(&entry.id)).is_err());
    // Read-only List/Status pass the lock op allowlist (then undergo schedule_reach check in check_agent).
    assert!(core.check_locked(&worker, &list_req()).is_ok());
    assert!(core.check_locked(&worker, &status_req(&entry.id)).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
