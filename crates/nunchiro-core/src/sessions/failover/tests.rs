use super::*;
use crate::sessions::launch_plan::tests::{fixture, verified};
mod resume_tests;
mod table_tests;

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

/// The user chose other skills since: the moved worker gets the ones it started with, as its conversation starts anew.
#[test]
fn a_codex_account_change_sends_the_same_pins() {
    let (core, _, id) = running("role-skills");
    let home = Home(core.lock().unwrap().home.clone());
    let text = crate::library::role_skills::tests::give(&home.0, "Builder");
    {
        let mut s = core.lock().unwrap();
        role_skills::carry(&mut s, &id, "builder").unwrap();
        let meta = &mut s.entries.get_mut(&id).unwrap().meta;
        meta.role_skills.as_mut().unwrap().due = false;
    }
    let roles = crate::roles::Roles::open(&home.0);
    let seen = roles.get("builder").unwrap().skills;
    roles
        .set_skills("builder", Default::default(), &seen)
        .unwrap();
    let moved = serve(&core, None, &id, Some("plan".into()), None);
    let mut s = core.lock().unwrap();
    let due = match &moved {
        Ok(Reply::Started { session, .. }) => s.due_text(&session.id),
        other => panic!("{other:?}"),
    };
    let _ = s.handle(Request::Stop);
    assert_eq!(due, Some(text));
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
            explain: None,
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

/// Makes `id` a worker that a Lead on another Mac started here, and returns that Lead.
fn given_to_a_forwarded_lead(core: &Mutex<Sessions>, id: &str) -> crate::grants::Caller {
    let mut s = core.lock().unwrap();
    let meta = &mut s.entries.get_mut(id).unwrap().meta;
    let epoch = "12345678-1234-1234-1234-1234567890ab";
    let lead = crate::grants::Caller {
        id: crate::machines::forwarded_caller_id(epoch, "lead"),
        project: meta.project.clone(),
    };
    meta.parent = Some(lead.id.clone());
    meta.remote_worker = true;
    meta.start_receipt = Some("r-1".into());
    s.grants.parents.insert(id.into(), lead.id.clone());
    lead
}
fn reaches(s: &mut Sessions, lead: &crate::grants::Caller, id: &str) -> bool {
    let get = crate::api::SessionReq::AgentGet { id: id.into() };
    s.check_remote_agent(lead, &get.into()).is_ok()
}

/// The stored sessions of `home`.
fn stored(home: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(home.join("sessions.json")).unwrap()).unwrap()
}
/// `serve` as the owner's move to the "plan" account, with `look` after each of its saves.
fn move_looking(core: &Mutex<Sessions>, id: &str, look: impl FnMut(&Path) + 'static) -> Response {
    use crate::sessions::persist::AFTER_SAVE;
    AFTER_SAVE.set(Some(Box::new(look)));
    let moved = serve(core, None, id, Some("plan".into()), None);
    AFTER_SAVE.set(None);
    moved
}

/// A core that is killed right after the replacement was first stored does not give the replaced run back.
#[test]
fn the_replacements_first_save_takes_the_replaced_run_from_its_forwarded_lead() {
    let _home;
    let (core, _, id) = running("first-save");
    let home = core.lock().unwrap().home.clone();
    _home = Home(home.clone());
    let lead = given_to_a_forwarded_lead(&core, &id);
    let first = std::rc::Rc::new(std::cell::OnceCell::new());
    let seen = first.clone();
    let moved = move_looking(&core, &id, move |home| {
        let rows = stored(home);
        if rows["sessions"].as_array().unwrap().len() == 2 {
            let _ = seen.set(rows);
        }
    });
    let mut s = core.into_inner().unwrap();
    let _ = s.handle(Request::Stop);
    drop(s);
    assert!(moved.is_ok(), "{moved:?}");
    // What that core left on disk; the agents it ran are gone.
    let mut rows = first.get().expect("no save with both runs").clone();
    rows.as_object_mut().unwrap().remove("live");
    std::fs::write(home.join("sessions.json"), rows.to_string()).unwrap();
    let mut s = Sessions::open(&home).unwrap();
    assert_eq!(s.entries.len(), 2);
    assert!(!reaches(&mut s, &lead, &id));
}

/// A replacement that could not be stored replaces nothing: the Lead keeps the run it was given, also after a restart.
#[test]
fn a_replacement_that_is_not_stored_leaves_the_run_with_its_forwarded_lead() {
    let _home;
    let (core, _, id) = running("not-stored");
    let home = core.lock().unwrap().home.clone();
    _home = Home(home.clone());
    let lead = given_to_a_forwarded_lead(&core, &id);
    let moved = move_looking(&core, &id, |home| {
        // The new run's token is stored before its row: from then on no save works.
        let rows = stored(home);
        let row = |id: &String| {
            rows["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == **id)
        };
        if rows["live"]
            .as_object()
            .is_some_and(|live| !live.keys().all(row))
        {
            std::fs::rename(home.join("sessions.json"), home.join("kept.json")).unwrap();
            std::fs::create_dir(home.join("sessions.json")).unwrap();
        }
    });
    let mut s = core.into_inner().unwrap();
    let blocked = std::fs::remove_dir(home.join("sessions.json"))
        .and_then(|()| std::fs::rename(home.join("kept.json"), home.join("sessions.json")));
    // The next tick writes what the failed save left; no Stop, which writes every row.
    let ticked = s.refresh();
    let rows = blocked.is_ok().then(|| stored(&home));
    let _ = s.handle(Request::Stop);
    drop(s);
    assert!(moved.is_err(), "{moved:?}");
    ticked.unwrap();
    let rows = rows.expect("the store was never blocked");
    let rows = rows["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["remote_worker"], true);
    let mut s = Sessions::open(&home).unwrap();
    assert!(reaches(&mut s, &lead, &id));
}

/// A Codex failover starts a new conversation, so the replaced run's row stays. A restart of this Mac's core does not
/// give it back to the Lead on another Mac that started it.
#[test]
fn a_replaced_run_is_out_of_its_forwarded_leads_reach_after_a_restart() {
    let _home;
    let (core, _, id) = running("forwarded");
    _home = Home(core.lock().unwrap().home.clone());
    let lead = given_to_a_forwarded_lead(&core, &id);
    let reaches = |s: &mut Sessions, id: &str| reaches(s, &lead, id);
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

/// A Reviewer moved to another account is sent the review message again, with the links of the task's package.
#[test]
fn a_replacement_reviewer_is_told_the_packages_mockups() {
    use crate::ledger::review::review_tests::{link, names_the_links};
    names_the_links(&replaced_reviewer("reviewer-mockup", |home, task| {
        link(home, task, "mockup", "docs/design/yes.html", true);
        link(home, task, "mockup", "docs/design/no.html", false);
        link(home, task, "doc", "docs/spec.md", false);
    }));
}

#[test]
fn a_replacement_reviewer_keeps_the_rules_beside_long_words() {
    use crate::ledger::review::review_tests::{crowd, keeps_the_rules};
    for links in [true, false] {
        let name = format!("reviewer-crowd-{links}");
        let sent = replaced_reviewer(&name, |home, task| crowd(home, task, links));
        keeps_the_rules(&sent, crate::ledger::BUILTIN_REVIEW_MD, links);
    }
}

/// The message a replacement Reviewer is sent for a task that `fill` filled.
fn replaced_reviewer(name: &str, fill: impl Fn(&std::path::Path, &str)) -> String {
    let (core, ledger, id) = standalone_run(name);
    let home = Home(core.lock().unwrap().home.clone());
    let task = ledger.list().unwrap().remove(0).id;
    ledger
        .change_task_with_wakes(&task, |t, _| {
            t.seats.push(
                serde_json::from_value(serde_json::json!({
                    "session": &id, "name": "Reviewer", "role": "Reviewer", "writes": false, "verdict": true,
                    "at": 2, "kind": "codex", "brief_delivery": {"acked": false}
                }))
                .unwrap(),
            );
            Ok(true)
        })
        .unwrap();
    fill(&home.0, &task);
    let moved = serve(&core, None, &id, Some("plan".into()), None);
    let mut s = core.lock().unwrap();
    let sent = moved.as_ref().ok().and_then(|r| match r {
        Reply::Started { session, .. } => {
            let meta = &s.entries[&session.id].meta;
            let mut rows = meta.send_queue.iter().chain(meta.send_log.iter());
            rows.next().map(|r| r.content.clone())
        }
        _ => None,
    });
    let _ = s.handle(Request::Stop);
    sent.unwrap_or_else(|| panic!("no message: {moved:?}"))
}
