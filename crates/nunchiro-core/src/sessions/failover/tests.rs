use super::*;
use crate::sessions::launch_plan::tests::{fixture, verified};

fn running(tag: &str) -> (Mutex<Sessions>, Ledger, String) {
    super::super::tests::fake_agents();
    let (home, ledger, task) = fixture(tag);
    verified(&home, &task.place, crate::accounts::Agent::Codex);
    let mut s = Sessions::open(&home).unwrap();
    let id = super::super::tests::cat_as(&mut s, &task.place, AgentKind::Codex);
    s.entries.get_mut(&id).unwrap().args = Some(vec![]);
    ledger
        .seat_as(
            &task.id,
            &id,
            "Builder · Implement",
            None,
            2,
            &|_| false,
            false,
            None,
        )
        .unwrap();
    ledger.seat_kind(&id, AgentKind::Codex).unwrap();
    (Mutex::new(s), ledger, id)
}

#[test]
fn failover_precheck_failure_leaves_running_seat_alive() {
    let (core, ledger, id) = running("precheck");
    let PlanResult::Account(mut plan) =
        build_plan(&core, &Authority::Owner, &id, Some("plan".into()), None).unwrap()
    else {
        panic!()
    };
    let mut prepared = plan.launch.take().unwrap().prepare().unwrap();
    let r = prepared.routing.as_ref().unwrap();
    ledger
        .bind_route(
            &r.plan.task,
            &r.receipt,
            "other",
            &r.plan.stamp,
            None,
            false,
        )
        .unwrap();
    let result = commit_failover(&core, &Authority::Owner, &plan, &mut prepared);
    let mut s = core.lock().unwrap();
    let live = s.seat_now(&id).live;
    let _ = s.handle(Request::Stop);
    assert!(result.is_err());
    assert!(live, "{result:?}");
}

#[test]
fn failover_with_conflicting_model_is_refused_on_model_strict_seat() {
    let (core, _, id) = running("conflict");
    {
        let mut s = core.lock().unwrap();
        let meta = &mut s.entries.get_mut(&id).unwrap().meta;
        meta.model_strict = true;
        meta.model = Some("original".into());
    }
    let result = build_plan(
        &core,
        &Authority::Owner,
        &id,
        Some("plan".into()),
        Some(crate::agent_models::fallback()[0].value.clone()),
    );
    let mut s = core.lock().unwrap();
    let _ = s.handle(Request::Stop);
    let err = result.err().expect("conflicting model accepted");
    assert!(err.contains("staffing_model_conflict"), "{err}");
    assert!(s.worker_slots.cooldowns.active(queue::now_ms()).is_empty());
}

#[test]
fn owner_move_retries_a_dead_replacement_without_auto_or_cooldown() {
    let (core, ledger, id) = running("owner-move");
    let PlanResult::Account(mut first) =
        build_plan(&core, &Authority::Owner, &id, Some("plan".into()), None).unwrap()
    else {
        panic!()
    };
    let previous = first.launch.take().unwrap();
    let route = previous.routing.as_ref().unwrap();
    ledger
        .bind_route(
            &route.plan.task,
            &route.receipt,
            "gone",
            &route.plan.stamp,
            None,
            false,
        )
        .unwrap();
    let old = route.receipt.clone();
    drop(previous);
    {
        let mut s = core.lock().unwrap();
        s.settings.features.insert(
            crate::accounts::billing::AUTO_KEY.into(),
            serde_json::json!([]),
        );
        let meta = &mut s.entries.get_mut(&id).unwrap().meta;
        meta.model_strict = true;
        meta.model = Some(crate::agent_models::fallback()[0].value.clone());
    }
    let moved = serve(&core, None, &id, Some("plan".into()), None);
    let mut s = core.lock().unwrap();
    let _ = s.handle(Request::Stop);
    let Reply::Started { session, .. } = moved.unwrap() else {
        panic!()
    };
    assert!(session.model_strict);
    assert_ne!(session.start_receipt.as_ref(), Some(&old));
    assert!(s.worker_slots.cooldowns.active(queue::now_ms()).is_empty());
    let saved = ledger.of_seat(&session.id).unwrap();
    assert!(!saved.staffing.iter().any(|r| r.receipt == old));
}

/// A running Codex session that has no seat on a task.
fn standalone_run(tag: &str) -> (Mutex<Sessions>, Ledger, String) {
    super::super::tests::fake_agents();
    let (home, ledger, task) = fixture(tag);
    verified(&home, &task.place, crate::accounts::Agent::Codex);
    let mut s = Sessions::open(&home).unwrap();
    let id = super::super::tests::cat_as(&mut s, &task.place, AgentKind::Codex);
    s.entries.get_mut(&id).unwrap().args = Some(vec![]);
    (Mutex::new(s), ledger, id)
}

fn move_to_paid_account(standalone: bool) {
    use crate::accounts::{Agent, SignedIn, billing};
    let (core, ledger, id) = if standalone {
        standalone_run("standalone")
    } else {
        running("paid")
    };
    {
        let mut s = core.lock().unwrap();
        let account = s.settings.features["accounts.default.codex"]
            .as_str()
            .unwrap()
            .to_owned();
        if standalone {
            billing::clear(Agent::Codex, &account);
        } else {
            billing::record(
                Agent::Codex,
                account,
                SignedIn::Yes,
                billing::SignIn::ApiKey,
            );
        }
        s.settings
            .features
            .insert(billing::AUTO_KEY.into(), serde_json::json!([]));
        ledger
            .set_rule(&s.entries[&id].meta.project, |p| {
                p.failover = vec!["plan".into()];
                Ok(())
            })
            .unwrap();
    }
    let automatic = serve(&core, None, &id, None, None);
    let moved = serve(&core, None, &id, Some("plan".into()), None);
    let _ = core.lock().unwrap().handle(Request::Stop);
    assert!(automatic.is_err(), "{automatic:?}");
    let Reply::Started { session, .. } = moved.unwrap() else {
        panic!()
    };
    assert_eq!(session.account.as_deref(), Some("plan"));
}

#[test]
fn explicit_owner_move_accepts_metered_task_account() {
    move_to_paid_account(false);
}

#[test]
fn explicit_owner_move_accepts_unprobed_standalone_account() {
    move_to_paid_account(true);
}

/// A test's home, removed when the test ends, also by a failed assertion. Declared before the core, so it goes last.
struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A worker the owner started from another Mac has no Lead there. Its ended row stays a session of another Mac after an
/// account move: it cannot be named coordinator, and what replaces it later is still counted as a worker.
#[test]
fn a_replaced_run_the_owner_started_from_another_mac_stays_remote() {
    let _home;
    let (core, _, id) = standalone_run("owner-remote");
    _home = Home(core.lock().unwrap().home.clone());
    let project = {
        let mut s = core.lock().unwrap();
        let meta = &mut s.entries.get_mut(&id).unwrap().meta;
        meta.remote_worker = true;
        meta.project.clone()
    };
    let started = |moved: Response| match moved.unwrap() {
        Reply::Started { session, .. } => session.id,
        other => panic!("not started: {other:?}"),
    };
    let new = started(serve(&core, None, &id, Some("plan".into()), None));
    let named = crate::ledger::dispatch(
        &core,
        None,
        Request::Task {
            operation: "coordinator".into(),
            id: None,
            text: id.clone(),
            accept: vec![],
            project: Some(project),
            path: None,
            session: None,
            cites: None,
            all: false,
            level: None,
            who: None,
            due: None,
            effort: None,
            package: None,
            why: None,
            account: None,
            after: vec![],
            item: None,
        },
    );
    let remote = core.lock().unwrap().is_remote_session(&id);
    // One writer at a time: the first replacement goes before the ended row is replaced again.
    let close = crate::api::SessionReq::Close { id: new };
    core.lock().unwrap().handle(close.into()).unwrap();
    let later = started(serve(&core, None, &id, Some("plan".into()), None));
    let mut s = core.into_inner().unwrap();
    let counted = crate::machines::admission::is_worker_entry(&s.entries[&later].meta, true);
    let _ = s.handle(Request::Stop);
    // Together, so a failure shows each of the three.
    let refused = "a remote session cannot coordinate a project".to_string();
    assert_eq!(
        (remote, named.err(), counted),
        (true, Some(refused), true),
        "(remote, refused as coordinator, the later replacement counts as a worker)"
    );
}

/// A Codex failover starts a new conversation, so the replaced run's row stays. A restart of this Mac's core does not
/// give it back to the Lead on another Mac that started it.
#[test]
fn a_replaced_run_is_out_of_its_forwarded_leads_reach_after_a_restart() {
    let _home;
    let (core, _, id) = running("forwarded");
    _home = Home(core.lock().unwrap().home.clone());
    let lead = {
        let mut s = core.lock().unwrap();
        let meta = &mut s.entries.get_mut(&id).unwrap().meta;
        let epoch = "12345678-1234-1234-1234-1234567890ab";
        let lead = crate::grants::Caller {
            id: crate::machines::forwarded_caller_id(epoch, "lead"),
            project: meta.project.clone(),
        };
        meta.parent = Some(lead.id.clone());
        meta.remote_worker = true;
        meta.start_receipt = Some("r-1".into());
        s.grants.parents.insert(id.clone(), lead.id.clone());
        lead
    };
    let reaches = |s: &mut Sessions, id: &str| {
        let get = crate::api::SessionReq::AgentGet { id: id.into() };
        s.check_remote_agent(&lead, &get.into()).is_ok()
    };
    assert!(reaches(&mut core.lock().unwrap(), &id));
    let moved = serve(&core, None, &id, Some("plan".into()), None);
    let mut s = core.into_inner().unwrap();
    let home = s.home.clone();
    let new = match &moved {
        Ok(Reply::Started { session, .. }) => Some(session.id.clone()),
        _ => None,
    };
    let follows = new.map(|new| reaches(&mut s, &new));
    let _ = s.handle(Request::Stop);
    drop(s);
    assert_eq!(follows, Some(true), "{moved:?}");
    let mut s = Sessions::open(&home).unwrap();
    assert!(!reaches(&mut s, &id));
    // The row itself stays what it was: ended, not closed, and still the answer to a repeated start.
    assert_ne!(s.entries[&id].meta.state, SessionState::Closed);
    let repeated = s.find_session_by_receipt(Some(&lead.id), "r-1");
    assert_eq!(repeated.map(|s| s.id), Some(id));
}
