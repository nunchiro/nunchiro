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

fn move_to_paid_account(standalone: bool) {
    use crate::accounts::{Agent, SignedIn, billing};
    let (core, ledger, id) = if standalone {
        super::super::tests::fake_agents();
        let (home, ledger, task) = fixture("standalone");
        verified(&home, &task.place, Agent::Codex);
        let mut s = Sessions::open(&home).unwrap();
        let id = super::super::tests::cat_as(&mut s, &task.place, AgentKind::Codex);
        s.entries.get_mut(&id).unwrap().args = Some(vec![]);
        (Mutex::new(s), ledger, id)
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
