// The model table and a seat that moves to another account or model.
use super::*;
use crate::ledger::work::Work;
use crate::staffing::rows::{ON_HERE, OnHere, on_here};
use serde_json::json;

/// A running Codex seat on a task, with the model table on. The core stops and the home goes when it is dropped.
pub(super) struct Run {
    pub(super) core: Mutex<Sessions>,
    ledger: Ledger,
    task: String,
    pub(super) id: String,
    _on: OnHere,
}

impl Drop for Run {
    fn drop(&mut self) {
        let mut s = self.core.lock().unwrap_or_else(|e| e.into_inner());
        let _ = s.handle(Request::Stop);
        let _ = std::fs::remove_dir_all(&s.home);
    }
}

impl Run {
    pub(super) fn new(tag: &str, role: &str, kind: &str) -> Self {
        let on = on_here();
        let (core, ledger, id) = standalone_run(&format!("row-{tag}"));
        let task = ledger.list().unwrap().remove(0).id;
        let run = Self {
            core,
            ledger,
            task,
            id: id.clone(),
            _on: on,
        };
        run.seat(&id, role, "codex");
        run.kind(kind);
        run
    }

    fn change(&self, change: impl Fn(&mut Task)) {
        self.ledger
            .change_task_with_wakes(&self.task, |t, _| {
                change(t);
                Ok(true)
            })
            .unwrap();
    }

    fn seat(&self, id: &str, role: &str, agent: &str) {
        let writes = role != "Reviewer";
        self.change(|t| {
            let seat = json!({
                "session": id, "name": role, "role": role, "writes": writes, "verdict": !writes, "at": 2, "kind": agent
            });
            t.seats.push(serde_json::from_value(seat).unwrap());
        });
    }

    fn kind(&self, word: &str) {
        self.change(|t| {
            t.work = Some(Work {
                row: word.into(),
                by_owner: false,
            });
        });
    }

    /// The path of the change is protected from now on.
    fn touch(&self) {
        self.change(|t| {
            t.protected_seen = Some(crate::ledger::ProtectedSeen {
                revision: String::new(),
                files: vec!["src/lock/key.rs".into()],
            });
        });
    }

    /// What the running seat was started with.
    fn runs(&self, model: Option<&str>, effort: Option<&str>) {
        let mut s = self.core.lock().unwrap();
        let meta = &mut s.entries.get_mut(&self.id).unwrap().meta;
        (meta.model, meta.effort) = (model.map(String::from), effort.map(String::from));
    }

    pub(super) fn place(&self) -> PathBuf {
        self.ledger.list().unwrap().remove(0).place
    }

    fn caller(&self) -> crate::grants::Caller {
        crate::grants::Caller {
            id: self.id.clone(),
            project: self.place(),
        }
    }

    /// The seat itself asks, not the user.
    fn asks(&self, account: Option<&str>, model: &str) -> Result<PlanResult, String> {
        let caller = self.caller();
        let auth = Authority::Session(&caller);
        let (account, model) = (account.map(String::from), Some(model.into()));
        build_plan(&self.core, &auth, &self.id, account, model)
    }

    /// The user moves the seat to the other account.
    pub(super) fn planned(&self) -> Result<(Box<Plan>, Launch), String> {
        let to = Some("plan".into());
        match build_plan(&self.core, &Authority::Owner, &self.id, to, None)? {
            PlanResult::Account(mut plan) => {
                let launch = plan.launch.take().unwrap().prepare()?;
                Ok((plan, launch))
            }
            PlanResult::ModelOnly { .. } => panic!("the account stayed"),
        }
    }
}

/// Astra is in every row that waits and names Codex. The other one is in none of them.
fn models() -> (String, String) {
    let all = crate::agent_models::codex().into_iter().map(|m| m.value);
    let (astra, others): (Vec<_>, Vec<_>) = all.partition(|name| name.ends_with("astra"));
    (astra[0].clone(), others[0].clone())
}

#[test]
fn stale_replacement_leaves_the_working_seat_alone() {
    let run = Run::new("stale", "Builder", "code");
    let stale = run.planned().unwrap();
    run.kind("security");
    let moved = {
        // The refused move gives its place on the account back.
        let (plan, mut prepared) = stale;
        commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared)
    };
    let live = run.core.lock().unwrap().seat_now(&run.id).live;
    assert!(live, "{moved:?}");
    let refused = moved.unwrap_err();
    assert!(refused.contains("work_changed"), "{refused}");
    // Asked again, the core decides for the work as it is now, and the seat moves.
    let (plan, mut prepared) = run.planned().unwrap();
    commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared).unwrap();
}

#[test]
fn kind_change_after_the_stop_does_not_lose_the_seat() {
    let run = Run::new("after-stop", "Builder", "code");
    let (_plan, prepared) = run.planned().unwrap();
    let mut s = run.core.lock().unwrap();
    stop_prior_seat(&mut s, &run.id, true).unwrap();
    run.kind("security");
    let started = replace_run(&mut s, &prepared, &run.id);
    drop(s);
    assert!(started.is_ok(), "{started:?}");
}

/// The switch "another company reviews" is off, and `builder` built the change.
fn reviewer(tag: &str, builder: &str) -> Run {
    let run = Run::new(tag, "Reviewer", "code");
    run.seat("b", "Builder", builder);
    let rule = |p: &mut crate::ledger::Place| {
        (p.reviewer_family, p.review_paths) = (false, vec!["src/lock".into()]);
        Ok(())
    };
    run.ledger.set_rule(&run.place(), rule).unwrap();
    // The test folder lies in the repository of this code. Work in a checkout itself counts as protected.
    run.change(|t| t.checkout_base = None);
    run
}

#[test]
fn replaced_reviewer_of_a_protected_path_needs_another_maker() {
    let same = reviewer("path-same", "codex");
    assert!(same.planned().is_ok(), "an ordinary path obeys the switch");
    same.touch();
    let refused = same.planned().err().expect("the builder's company reviews");
    assert!(refused.contains("security_review"), "{refused}");
    assert!(same.core.lock().unwrap().seat_now(&same.id).live);

    let other = reviewer("path-other", "claude");
    other.touch();
    let (_, launch) = other.planned().unwrap();
    let held = &launch.routing.as_ref().unwrap().plan;
    assert!(held.strict, "another model must not take the seat later");
    assert_eq!(held.stamp.protected, Some(true));
}

/// The model was chosen for an ordinary review, and then the change was found to touch a protected path.
#[test]
fn path_protected_after_the_choice_leaves_the_running_reviewer_alone() {
    let run = reviewer("path-late", "codex");
    let (plan, mut prepared) = run.planned().unwrap();
    crate::sessions::launch_plan::kind_still(&prepared).unwrap();
    run.touch();
    // The last check under the lock sees it too, from the record alone.
    let last = crate::sessions::launch_plan::kind_still(&prepared);
    let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
    let live = run.core.lock().unwrap().seat_now(&run.id).live;
    assert!(live, "{moved:?}");
    for refused in [last.unwrap_err(), moved.unwrap_err()] {
        assert!(refused.contains("work_changed"), "{refused}");
    }
}

/// Only git can tell that the path is protected now, and the lock comes late: the path result is read again. The hook
/// runs after each path result and before its lock, so each case has one known order.
#[test]
fn path_is_read_again_after_a_long_wait() {
    let cases = [
        ("wait-late", true, true, false, 1),
        ("wait-same", true, false, true, 2),
        ("wait-off", false, true, true, 1),
    ];
    for (tag, table_on, touched, moves, reads) in cases {
        let run = reviewer(tag, "codex");
        ON_HERE.set(table_on);
        let (plan, mut prepared) = run.planned().unwrap();
        let (home, task) = (run.core.lock().unwrap().home.clone(), run.task.clone());
        let seen = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = seen.clone();
        PATH_READ.set(Some(Box::new(move || {
            count.set(count.get() + 1);
            if count.get() > 1 {
                return;
            }
            if touched {
                // Work in a checkout itself counts as protected, and the record of the seen files does not say it.
                let late = |t: &mut Task, _: &mut Vec<crate::ledger::OwedWake>| {
                    t.checkout_base = Some("0".repeat(40));
                    Ok(true)
                };
                let ledger = Ledger::open(&home);
                ledger.change_task_with_wakes(&task, late).unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(1100));
        })));
        let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
        PATH_READ.take();
        assert_eq!(moved.is_ok(), moves, "{tag}: {moved:?}");
        assert_eq!(seen.get(), reads, "{tag}");
        if let Err(refused) = moved {
            assert!(refused.contains("work_changed"), "{refused}");
            assert!(run.core.lock().unwrap().seat_now(&run.id).live);
        }
    }
}

/// The task has no kind and the user chose "order": the start names the model that the core chose.
#[test]
fn moved_seat_without_a_kind_gets_the_chosen_model() {
    let run = Run::new("no-kind", "Builder", "code");
    run.change(|t| t.work = None);
    run.runs(None, None);
    let order = (rows::DEFAULT_KEY.to_string(), json!("order"));
    let features = [order];
    run.core.lock().unwrap().settings.features.extend(features);
    let (plan, mut prepared) = run.planned().unwrap();
    assert_eq!(prepared.start.model.as_ref(), Some(&models().0));
    let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
    assert!(moved.is_ok(), "{moved:?}");
}

/// A Codex reviewer of Claude's work that wears the bot Checker, the id of this bot, and its folder.
fn checker(tag: &str, table_on: bool, model: Option<&str>) -> (Run, String, PathBuf) {
    let run = reviewer(&format!("{tag}-{table_on}"), "claude");
    ON_HERE.set(table_on);
    let home = run.core.lock().unwrap().home.clone();
    let team = crate::team::Team::open(&home);
    let mate = json!({
        "id": "", "kind": "codex", "name": "Checker", "job": "Check", "project": run.place(), "model": model,
    });
    let bot = team
        .save(None, serde_json::from_value(mate).unwrap())
        .unwrap()[0]
        .id
        .clone();
    let soul = team.soul(&bot);
    std::fs::write(&soul, "notes").unwrap();
    let dir = soul.parent().unwrap().to_path_buf();
    let ack = json!({
        "enabled": true, "reviews_only": true, "project": run.place(), "install": home,
        "soul_ack": crate::library::scan::sha256_hex(b"notes"),
    });
    std::fs::write(dir.join("delegation.json"), ack.to_string()).unwrap();
    let mut s = run.core.lock().unwrap();
    s.entries.get_mut(&run.id).unwrap().meta.skill_seat = Some(crate::api::SkillSeat {
        key: run.id.clone(),
        reason: "skills".into(),
        hat: Some(bot.clone()),
        ..Default::default()
    });
    drop(s);
    (run, bot, dir)
}

#[test]
fn moved_reviewer_goes_on_as_its_bot() {
    let worn = [false, true].map(|table_on| {
        let (run, bot, _) = checker("bot", table_on, None);
        let (plan, mut prepared) = run.planned().unwrap();
        let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
        let Ok(Reply::Started { session, .. }) = moved else {
            panic!("{moved:?}")
        };
        let home = run.core.lock().unwrap().home.clone();
        crate::team::hat::remove(&home, &session.id);
        session.skill_seat.and_then(|seat| seat.hat) == Some(bot)
    });
    assert_eq!(worn, [true, true], "the table off, and on");
}

/// The user took the bot away from this work before the move.
#[test]
fn reviewer_whose_bot_may_not_work_does_not_move() {
    let stays = [false, true].map(|table_on| {
        let (run, _, dir) = checker("bot-away", table_on, None);
        std::fs::write(dir.join("delegation.json"), "{}").unwrap();
        let refused = run.planned().err();
        let live = run.core.lock().unwrap().seat_now(&run.id).live;
        live && refused.is_some_and(|why| why.contains("works as the bot Checker"))
    });
    assert_eq!(stays, [true, true], "the table off, and on");
}

/// The bot changed between the choice and the move. The running reviewer stays, and nothing takes its seat.
#[test]
fn bot_changed_after_the_choice_stops_nothing() {
    let mut lost = vec![];
    for (file, text) in [("delegation.json", "{}"), ("SOUL.md", "other notes")] {
        for table_on in [false, true] {
            let (run, _, dir) = checker(&format!("late-{}", text.len()), table_on, None);
            let (plan, mut prepared) = run.planned().unwrap();
            assert!(dir.join(file).is_file(), "{file}");
            std::fs::write(dir.join(file), text).unwrap();
            let task = || serde_json::to_value(run.ledger.list().unwrap().remove(0)).unwrap();
            let before = task();
            let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
            let s = run.core.lock().unwrap();
            let stays = s.seat_now(&run.id).live
                && !s.entries.contains_key(&prepared.id)
                && task() == before;
            crate::team::hat::remove(&s.home, &prepared.id);
            drop(s);
            if !stays || !moved.as_ref().is_err_and(|why| why.contains("Checker")) {
                lost.push(format!("{file}, table {table_on}: {moved:?}"));
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

/// A kept bot is who the seat is. Nobody asked for its model, so a model outside the row does not take waiting work.
#[test]
fn kept_bot_is_no_exception_from_the_row() {
    let (astra, other) = models();
    for (tag, kind, row) in [
        ("row", "code", "review"),
        ("row-sec", "security", "security_review"),
    ] {
        let (run, _, _) = checker(tag, true, Some(&other));
        run.kind(kind);
        run.runs(Some(&astra), None);
        let refused = run.planned().err().expect(row);
        assert!(refused.contains("works as the bot Checker"), "{refused}");
        assert!(refused.contains(&other), "{refused}");
        assert!(run.core.lock().unwrap().seat_now(&run.id).live);
    }
    let (run, bot, _) = checker("row-in", true, Some(&astra));
    let (_plan, prepared) = run.planned().unwrap();
    let stamp = &prepared.routing.as_ref().unwrap().plan.stamp;
    assert_eq!(
        (stamp.bot.as_ref(), stamp.model.as_ref()),
        (Some(&bot), Some(&astra))
    );
}

/// A Security review was chosen for its kind, not for the path. A path on record changes nothing for it.
#[test]
fn reviewer_of_security_work_moves_with_a_protected_path_on_record() {
    let run = reviewer("path-security", "claude");
    run.kind("security");
    run.touch();
    let (plan, mut prepared) = run.planned().unwrap();
    commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared).unwrap();
}

/// Nobody asks for the model of the old seat again. On work that waits the row decides, on other work the seat keeps it.
#[test]
fn moved_seat_keeps_its_model_only_where_the_row_allows_it() {
    let (astra, other) = models();
    for (kind, model, effort) in [("code", &other, "low"), ("security", &astra, "high")] {
        let run = Run::new(&format!("inherited-{kind}"), "Builder", kind);
        run.runs(Some(&other), Some("low"));
        let (plan, mut prepared) = run.planned().unwrap();
        let stamp = &prepared.routing.as_ref().unwrap().plan.stamp;
        let chosen = (stamp.model.as_ref(), stamp.effort.as_deref());
        assert_eq!(chosen, (Some(model), Some(effort)), "{kind}");
        let start = &prepared.start;
        let started = (start.model.as_ref(), start.effort.as_deref());
        assert_eq!(started, (Some(model), Some(effort)), "{kind}");
        let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
        assert!(moved.is_ok(), "{kind}: {moved:?}");
    }
}

/// A strict seat takes no model that somebody asks for, but the model of the row is not such a one.
#[test]
fn strict_seat_on_a_waiting_row_moves_to_a_model_of_the_row() {
    let (astra, other) = models();
    let run = Run::new("inherited-strict", "Builder", "security");
    run.runs(Some(&other), None);
    {
        let mut s = run.core.lock().unwrap();
        s.entries.get_mut(&run.id).unwrap().meta.model_strict = true;
    }
    let (plan, mut prepared) = run.planned().unwrap();
    assert_eq!(prepared.start.model.as_ref(), Some(&astra));
    commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared).unwrap();
}

#[test]
fn moved_seat_takes_the_thinking_level_with_the_model() {
    let run = Run::new("unnamed-low", "Builder", "security");
    run.runs(None, Some("low"));
    let (_plan, prepared) = run.planned().unwrap();
    let stamp = &prepared.routing.as_ref().unwrap().plan.stamp;
    assert_eq!(stamp.model.as_ref(), Some(&models().0));
    assert_eq!(stamp.effort.as_deref(), Some("high"));
    assert_eq!(prepared.start.effort.as_deref(), Some("high"));
}

/// The user wrote this model into the role, so it is the user's choice also after a move.
#[test]
fn model_of_the_role_moves_with_its_seat() {
    let run = Run::new("role-model", "Builder", "security");
    let other = models().1;
    let home = run.core.lock().unwrap().home.clone();
    let roles = crate::roles::Roles::open(&home);
    let mut role = roles.get("Builder").unwrap();
    (role.kind, role.model) = (AgentKind::Codex, Some(other.clone()));
    roles.save(role).unwrap();
    run.runs(Some(&other), None);
    let (_plan, prepared) = run.planned().unwrap();
    assert_eq!(prepared.start.model, Some(other));
}

#[test]
fn failover_model_outside_a_waiting_row_is_refused() {
    let (astra, other) = models();
    for kind in ["security", "code"] {
        let run = Run::new(&format!("model-{kind}"), "Builder", kind);
        assert!(run.asks(None, &astra).is_ok(), "{kind}");
        let got = run.asks(None, &other).map(drop);
        if kind == "code" {
            got.unwrap();
            // The kind changes while the switch waits for the lock.
            run.kind("security");
            let caller = run.caller();
            let auth = Authority::Session(&caller);
            let mut s = run.core.lock().unwrap();
            assert!(recheck_model_only(&mut s, &auth, &run.id, &astra, false).is_ok());
            assert!(recheck_model_only(&mut s, &auth, &run.id, &other, false).is_err());
        } else {
            let refused = got.unwrap_err();
            assert!(refused.contains("model_outside_row"), "{refused}");
        }
    }
}

#[test]
fn failover_with_account_and_model_obeys_the_row() {
    let run = Run::new("account-model", "Builder", "security");
    let refused = run.asks(Some("plan"), &models().1).map(drop).unwrap_err();
    assert!(refused.contains("model_outside_row"), "{refused}");
}

/// A Lead can start a seat itself, or give the task a seat that runs already. Nothing chose the model of that seat.
#[test]
fn seat_outside_the_row_is_named_on_the_task() {
    let (astra, other) = models();
    for (kind, model, named) in [
        ("security", &other, true),
        ("security", &astra, false),
        ("code", &other, false),
    ] {
        let run = Run::new(&format!("off-{kind}-{named}"), "Builder", kind);
        let home = {
            let mut s = run.core.lock().unwrap();
            let meta = &mut s.entries.get_mut(&run.id).unwrap().meta;
            meta.model = Some(model.clone());
            s.home.clone()
        };
        let task = run.ledger.list().unwrap().remove(0);
        let explain = crate::sessions::launch_plan::explain;
        let explained = explain(&run.core, &home, &task, "Builder", None).unwrap();
        let view = crate::ledger::views(&run.core, &home, vec![task], false)
            .unwrap()
            .remove(0);
        assert_eq!(explained["off_row"].as_str(), view.off_row.as_deref());
        let said = view.off_row.is_some_and(|line| line.contains(model));
        assert_eq!(said, named, "{kind} {model}");
    }
}

#[test]
fn user_can_choose_a_model_outside_the_row() {
    let run = Run::new("user-model", "Builder", "security");
    let other = models().1;
    let id = &run.id;
    let plan = build_plan(&run.core, &Authority::Owner, id, None, Some(other.clone()));
    assert!(plan.is_ok(), "{:?}", plan.err());
    let mut s = run.core.lock().unwrap();
    recheck_model_only(&mut s, &Authority::Owner, id, &other, false).unwrap();
}

/// A Codex reviewer that runs without a model name keeps its conversation on the other account, as with the table off.
#[test]
fn rows_breaker_reviewer_without_a_model_name_can_move() {
    for on in [false, true] {
        let run = Run::new(&format!("unnamed-review-{on}"), "Reviewer", "code");
        ON_HERE.set(on);
        run.seat("b", "Builder", "claude");
        let rule = |p: &mut crate::ledger::Place| {
            p.reviewer_family = true;
            Ok(())
        };
        run.ledger.set_rule(&run.place(), rule).unwrap();
        let (plan, mut prepared) = run.planned().unwrap();
        let moved = commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared);
        assert!(moved.is_ok(), "table on: {on}: {moved:?}");
    }
}

/// The same for a seat that was strict before. The start names the model that the stamp names.
#[test]
fn strict_reviewer_without_a_model_name_moves_to_the_chosen_model() {
    let run = Run::new("unnamed-strict", "Reviewer", "code");
    run.seat("b", "Builder", "claude");
    let rule = |p: &mut crate::ledger::Place| {
        p.reviewer_family = true;
        Ok(())
    };
    run.ledger.set_rule(&run.place(), rule).unwrap();
    {
        let mut s = run.core.lock().unwrap();
        let meta = &mut s.entries.get_mut(&run.id).unwrap().meta;
        (meta.model, meta.model_strict) = (None, true);
    }
    let asked = run.asks(Some("plan"), &models().0).map(drop);
    assert!(asked.is_err(), "an asked model does not get this way");
    let (plan, mut prepared) = run.planned().unwrap();
    let chosen = &prepared.routing.as_ref().unwrap().plan.stamp.model;
    assert_eq!(chosen.as_ref(), Some(&models().0));
    assert_eq!(&prepared.start.model, chosen);
    commit_failover(&run.core, &Authority::Owner, &plan, &mut prepared).unwrap();
}

/// A Lead started Codex without a model name. Nobody knows the model, so the task must not look as if all is well.
#[test]
fn rows_breaker_seat_without_a_model_name_is_named_on_the_task() {
    let run = Run::new("off-unnamed", "Builder", "security");
    let home = {
        let mut s = run.core.lock().unwrap();
        s.entries.get_mut(&run.id).unwrap().meta.model = None;
        s.home.clone()
    };
    let task = run.ledger.list().unwrap().remove(0);
    let view = crate::ledger::views(&run.core, &home, vec![task], false)
        .unwrap()
        .remove(0);
    assert!(view.off_row.is_some());
}

/// `agent start` lets the core choose, and gives the seat its own name and a new worktree. The Lead works in the checkout
/// of the task, so a seat without a worktree of its own may not write there.
#[test]
fn own_worktree_start_is_reserved_beside_a_working_writer() {
    use crate::ledger::{OwnSeat, StaffFor, staff_plan};
    let run = Run::new("own-seat", "Builder", "code");
    let home = {
        // The working writer uses no place on the Codex plan, which has room for one seat.
        let mut s = run.core.lock().unwrap();
        s.entries.get_mut(&run.id).unwrap().meta.kind = AgentKind::Claude;
        s.home.clone()
    };
    let (task, _) = (run.ledger)
        .make(&run.place(), None, "Second", &[], false, 2)
        .unwrap();
    let staff = |purpose: StaffFor| {
        staff_plan(
            &run.core, &home, &task, "Builder", None, None, None, None, None, purpose,
        )
    };
    let refused = staff(StaffFor::Keyed(None, "first")).unwrap_err();
    assert!(refused.contains("checkout"), "{refused}");
    let own = |name: &str| OwnSeat {
        name: name.into(),
        worktree: true,
        ..OwnSeat::default()
    };
    let take = |reply: &Reply, name: &str| {
        let Reply::Staff {
            session, receipt, ..
        } = reply
        else {
            panic!("not staffed: {reply:?}")
        };
        assert!(session.worktree);
        let start = crate::api::StartSession {
            label: name.into(),
            ..session.clone()
        };
        let mut s = run.core.lock().unwrap();
        crate::sessions::launch_plan::take(&mut s, receipt.as_deref(), None, &start, None)
    };
    let first = staff(StaffFor::Own(None, "first", &own("w1"))).unwrap();
    // The same request again gets the same place. Another request gets none: the plan had one place left.
    let again = staff(StaffFor::Own(None, "first", &own("w1"))).unwrap();
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&again).unwrap()
    );
    let second = staff(StaffFor::Own(None, "second", &own("w2")));
    assert!(second.is_err(), "{second:?}");
    assert!(take(&first, "other").is_err(), "only the exact start");
    assert!(take(&first, "w1").unwrap().is_some());
}
