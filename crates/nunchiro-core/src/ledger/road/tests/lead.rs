use super::*;
use crate::api::{AgentKind, Reply, Request};
use crate::grants::Caller;
use crate::ledger::{Ledger, dispatch, item_ops::ItemParams, item_ops_tests::task_req};
use crate::sessions::{Sessions, tests_seed_meta};
use std::sync::Mutex;

const LEAD: &str = "10000000-0000-4000-8000-000000000001";
const WORKER: &str = "10000000-0000-4000-8000-000000000002";
const NEXT: &str = "10000000-0000-4000-8000-000000000003";
const MOVE: &[&str] = &["move", "t1", "One", "--before", "i1"];

#[test]
fn road_locate_lead_move_keeps_the_warning_until_the_user_saves() {
    let p = Project::new();
    let note = p
        .home
        .path()
        .join(p.path.file_name().unwrap())
        .with_extension("road-locate");
    let warning = "Project not moved. Copy failed";
    fs::write(&note, warning).unwrap();

    p.call(LEAD, MOVE).unwrap();
    assert_eq!(p.call("", &["show"]).unwrap()["repair_error"], warning);
    let saved = p.call("", &["stage", "add", "Next"]).unwrap();
    assert!(saved["repair_error"].is_null());
    assert!(!note.exists());
}

#[test]
fn road_round8_bot_must_work_in_the_project_it_leads() {
    let p = Project::new();
    let other = tempfile::tempdir().unwrap();
    let bot =
        json!({"id":"","name":"Boss","job":"Lead","kind":"claude","project":p.root,"lead":true});
    let id = crate::team::Team::open(p.home.path())
        .save(None, serde_json::from_value(bot).unwrap())
        .unwrap()
        .remove(0)
        .id;
    let mut session = tests_seed_meta(NEXT, AgentKind::Claude, other.path(), false, false, None);
    session.teammate = Some(id);
    p.sessions.lock().unwrap().insert_test_entry(session);
    let pair =
        || ["json", "previous.json"].map(|ext| fs::read(p.path.with_extension(ext)).unwrap());
    let before = pair();
    assert!(p.call(NEXT, MOVE).is_err());
    assert_eq!(pair(), before);
}

#[test]
fn road_round8_restored_placements_stay_with_the_user() {
    let p = Project::new();
    for lead in [false, true] {
        if lead {
            p.call(
                "",
                &[
                    "place",
                    "t1",
                    r#"{"stage":"Someday","former":{"by":"lead"}}"#,
                ],
            )
            .unwrap();
        }
        p.call("", MOVE).unwrap();
        fs::remove_file(&p.path).unwrap();
        let view = p.call("", &["show"]).unwrap();
        assert_eq!(view["stages"][1]["cards"][0]["card"]["id"], "t1@10");
        assert!(
            view["repair_error"]
                .as_str()
                .unwrap()
                .contains("earlier plan")
        );
        assert!(p.call(LEAD, MOVE).is_err());
    }
    p.call("", MOVE).unwrap();
}

struct Project {
    home: tempfile::TempDir,
    root: PathBuf,
    sessions: Mutex<Sessions>,
    ledger: Ledger,
    path: PathBuf,
}

impl Project {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("project");
        fs::create_dir(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut sessions = Sessions::open(home.path()).unwrap();
        for id in [LEAD, WORKER, NEXT] {
            let mut meta = tests_seed_meta(id, AgentKind::Claude, &root, false, false, None);
            meta.parent = match id {
                WORKER => Some(LEAD.into()),
                NEXT => Some(WORKER.into()),
                _ => None,
            };
            meta.label = "Lead".into();
            sessions.insert_test_entry(meta);
        }
        let path = file(home.path(), &root);
        let mut plan = sample();
        let task = plan["stages"][0]["cards"]
            .as_array_mut()
            .unwrap()
            .pop()
            .unwrap();
        plan["stages"][1]["cards"] = json!([task]);
        save(&path, None, &parse(&plan).unwrap()).unwrap();
        let ledger = Ledger::open(home.path());
        let p = Self {
            home,
            root,
            sessions: Mutex::new(sessions),
            ledger,
            path,
        };
        p.name(Some(LEAD));
        p
    }

    fn name(&self, id: Option<&str>) {
        self.ledger
            .set_rule(&self.root, |rules| {
                rules.coordinator = id.map(str::to_owned);
                Ok(())
            })
            .unwrap();
    }

    fn caller(&self, id: &str) -> Caller {
        Caller {
            id: id.into(),
            project: self.root.clone(),
        }
    }

    fn at(&self, id: &str, path: &Path, args: &[&str]) -> Result<Value, String> {
        let mut req = task_req("road", None, "", path, None);
        if let Request::Task { accept, .. } = &mut req {
            *accept = args.iter().map(|s| (*s).into()).collect();
        }
        let caller = self.caller(id);
        let Reply::Text { text } =
            dispatch(&self.sessions, (!id.is_empty()).then_some(&caller), req)?
        else {
            panic!("expected road")
        };
        Ok(serde_json::from_str(&text).unwrap())
    }

    fn call(&self, id: &str, args: &[&str]) -> Result<Value, String> {
        self.at(id, &self.root, args)
    }
}

#[test]
fn road_worker_cannot_claim_lead() {
    let p = Project::new();
    p.call(LEAD, &["show"]).unwrap();
    let why = p.call(WORKER, &["show"]).unwrap_err();
    assert_eq!(
        p.at(WORKER, &p.root.join("missing"), &["show"])
            .unwrap_err(),
        why
    );
    assert!(p.call(WORKER, MOVE).is_err());
    assert!(p.call(NEXT, MOVE).is_err());
}

#[test]
fn road_wrong_project_or_mac() {
    let p = Project::new();
    p.call(LEAD, &["show"]).unwrap();
    let other = p.root.join("other");
    fs::create_dir(&other).unwrap();
    assert!(p.at(LEAD, &other, &["show"]).is_err());
    let work = p.root.join("work");
    let record = json!({"path":work,"project":p.root,"label":"branch","branch":"b"});
    fs::write(
        p.home.path().join("worktrees.json"),
        json!({"version":1,"worktrees":[record]}).to_string(),
    )
    .unwrap();
    p.at(LEAD, &work, &["show"]).unwrap();
    p.name(None);
    let home = crate::team::Team::open(p.home.path()).home();
    for denied in [&other, &home] {
        save(
            &file(p.home.path(), denied),
            None,
            &parse(&sample()).unwrap(),
        )
        .unwrap();
        p.ledger
            .set_rule(denied, |rules| {
                rules.coordinator = Some(LEAD.into());
                Ok(())
            })
            .unwrap();
        assert!(p.at(LEAD, denied, &["show"]).is_err());
        p.ledger
            .set_rule(denied, |rules| {
                rules.coordinator = None;
                Ok(())
            })
            .unwrap();
    }
    p.name(Some(LEAD));
    p.sessions.lock().unwrap().mark_remote_grant_for_test(LEAD);
    assert!(p.call(LEAD, MOVE).is_err());
    assert!(p.call(LEAD, &["show"]).is_err());
}

#[test]
fn road_named_lead_beats_bot() {
    let p = Project::new();
    let team = crate::team::Team::open(p.home.path());
    let bot =
        json!({"id":"","name":"Boss","job":"Lead","kind":"claude","project":p.root,"lead":true});
    let bot = team
        .save(None, serde_json::from_value(bot).unwrap())
        .unwrap()
        .remove(0)
        .id;
    // The save itself gave the bot the role of the named Lead (team.rs `new_lead`). Then the user names a session again.
    assert_eq!(p.ledger.coordinator(&p.root), None);
    p.name(Some(LEAD));
    p.sessions
        .lock()
        .unwrap()
        .seat_session(NEXT, &bot, None)
        .unwrap();
    assert!(p.call(NEXT, MOVE).is_err());
    p.call(LEAD, MOVE).unwrap();
    p.name(None);
    p.call(NEXT, &["move", "t1", "Someday", "--end"]).unwrap();
    assert!(p.call(LEAD, MOVE).is_err());
    fs::write(p.home.path().join("ledger.json"), "{").unwrap();
    assert!(p.call(NEXT, MOVE).is_err());
}

#[test]
fn road_handoff_during_move() {
    let p = Project::new();
    p.call(LEAD, &["show"]).unwrap();
    let before = fs::read(&p.path).unwrap();
    std::thread::scope(|scope| {
        let gate = GATE.lock().unwrap();
        let pending = scope.spawn(|| p.call(LEAD, MOVE));
        // Once dispatch holds the session registry it cannot pass the road lock yet.
        while p.sessions.try_lock().is_ok() && !pending.is_finished() {
            std::thread::yield_now();
        }
        p.name(Some(NEXT));
        drop(gate);
        assert!(pending.join().unwrap().is_err());
    });
    assert_eq!(fs::read(&p.path).unwrap(), before);
    p.call(NEXT, MOVE).unwrap();
}

#[test]
fn road_lead_places_later() {
    let p = Project::new();
    let moved = p.call(LEAD, MOVE).unwrap();
    assert_eq!(
        moved["stages"][0]["cards"],
        json!([{"id":"t1@10","by":"lead"},{"id":"i1","by":"user"}])
    );
    let last = p.call(LEAD, &["move", "t1@10", "One", "--end"]).unwrap();
    assert_eq!(last["stages"][0]["cards"][1]["id"], "t1@10");
    let stored = load(&p.path).unwrap().unwrap().1;
    assert_eq!(stored.stages[0].cards[1].by.as_deref(), Some("lead"));
    assert_eq!(
        stored.stages[0].cards[0].not_now.as_deref(),
        Some("Next month")
    );
}

#[test]
fn road_not_now_blocks_the_lead_until_the_user_resumes() {
    let p = Project::new();
    let pair =
        || ["json", "previous.json"].map(|ext| fs::read(p.path.with_extension(ext)).unwrap());
    let denied = "only the user can move this card";
    // First unplaced, then arranged by the Lead. Neither gives the Lead a say during Not now.
    p.call("", &["defer", "t1", "Friday"]).unwrap();
    let before = pair();
    assert_eq!(p.call(LEAD, MOVE).unwrap_err(), denied);
    assert!(
        p.call(LEAD, &["place", "t1", r#"{"stage":"One"}"#])
            .is_err()
    );
    assert!(p.call(LEAD, &["resume", "t1"]).is_err());
    assert_eq!(pair(), before);
    p.call("", &["resume", "t1"]).unwrap();
    p.call(LEAD, MOVE).unwrap();

    let last = &["move", "t1@10", "One", "--end"];
    p.call("", &["defer", "t1", "Saturday"]).unwrap();
    let before = pair();
    assert_eq!(p.call(LEAD, last).unwrap_err(), denied);
    assert_eq!(pair(), before);
    p.call("", last).unwrap();
    assert_eq!(
        p.call("", &["show", "t1"]).unwrap()["card"]["not_now"],
        "Saturday"
    );
    p.call("", &["resume", "t1"]).unwrap();
    assert_eq!(
        p.call(LEAD, MOVE).unwrap_err(),
        denied,
        "now placed by the user"
    );
}

#[test]
fn road_window_move_keeps_a_stage_ending_in_token_colon() {
    let p = Project::new();
    p.call("", &["stage", "rename", "One", "Check token:"])
        .unwrap();
    let seen = p.call("", &["show", "t1"]).unwrap();
    let target = r#"{"stage":"Check token:","before":["i1"]}"#;
    p.call(
        "",
        &[
            "--expect",
            seen["rev"].as_str().unwrap(),
            "place",
            "t1",
            target,
        ],
    )
    .unwrap();
    let moved = p.call("", &["show"]).unwrap();
    assert_eq!(moved["stages"][0]["name"], "Check token:");
    assert_eq!(moved["stages"][0]["cards"][0]["card"]["id"], "t1@10");
}

#[test]
fn road_place_masks_decoded_text_in_undo_and_errors() {
    let p = Project::new();
    let undo = r#"{"stage":"Someday","former":{"by":"\u0074oken: example","not_now":"\u0070assword: sample"}}"#;
    p.call("", &["place", "t1", undo]).unwrap();
    let shown = p.call("", &["show", "t1"]).unwrap();
    for field in ["by", "not_now"] {
        assert!(
            shown["card"][field]
                .as_str()
                .unwrap()
                .contains(crate::ledger::REDACTED)
        );
    }
    let bad = r#"{"stage":"\u0074oken: example"}"#;
    let err = p.call("", &["place", "t1", bad]).unwrap_err();
    assert!(!err.contains("example"));
    assert!(!fs::read_to_string(&p.path).unwrap().contains("sample"));
}

#[test]
fn road_user_move_back_wins() {
    let p = Project::new();
    p.call(LEAD, MOVE).unwrap();
    p.call("", &["move", "t1", "Someday", "--end"]).unwrap();
    p.call("", &["defer", "t1", "Friday"]).unwrap();
    p.call("", &["resume", "t1"]).unwrap();
    let mut plan: Value = serde_json::from_slice(&fs::read(&p.path).unwrap()).unwrap();
    assert_eq!(plan["stages"][1]["cards"][0]["by"], "user");
    for marker in ["user", "", "future"] {
        plan["stages"][1]["cards"][0]["by"] = json!(marker);
        fs::write(&p.path, plan.to_string()).unwrap();
        p.call(LEAD, &["show"]).unwrap();
        assert!(p.call(LEAD, MOVE).is_err());
        assert_eq!(fs::read_to_string(&p.path).unwrap(), plan.to_string());
    }
}

#[test]
fn road_lead_summary_only() {
    let p = Project::new();
    fs::write(p.path.with_extension("json.v1.old.aside"), "cut").unwrap();
    assert_eq!(
        p.call(LEAD, &["show"]).unwrap(),
        json!({"stages":[
            {"name":"One","cards":[{"id":"i1","by":"user"}]},
            {"name":"Someday","cards":[{"id":"t1@10","by":null}]}
        ]})
    );
    assert!(p.call(LEAD, &["show", "i1"]).is_err());
    let user = p.call("", &["show", "i1"]).unwrap();
    assert_eq!(user["card"]["title"], "Plan");
    assert!(user["repair_error"].as_str().unwrap().contains(".aside"));
}

#[test]
fn road_lead_only_moves() {
    let p = Project::new();
    let before = fs::read(&p.path).unwrap();
    p.call(LEAD, &["show"]).unwrap();
    for words in [
        &["stage", "add", "Next"][..],
        &["stage", "rename", "One", "Two"],
        &["stage", "delete", "One"],
        &["idea", "add", "More"],
        &["idea", "note", "i1", "Note"],
        &["unlink", "t1"],
        &["resume", "i1"],
        &["defer", "t1", "Later"],
        &["needs", "i1", "--none"],
        &["move", "i1", "Someday", "--end"],
        &["move", "t1", "Missing", "--end"],
        &["move", "t1", "Someday", "--before", "i1"],
    ] {
        assert!(p.call(LEAD, words).is_err(), "{words:?}");
    }
    assert_eq!(fs::read(&p.path).unwrap(), before);
}

#[test]
fn road_proposal_never_edits() {
    let p = Project::new();
    let before = fs::read(&p.path).unwrap();
    let (task, _) = p
        .ledger
        .make(&p.root, Some(LEAD), "Preview", &[], false, 10)
        .unwrap();
    let ask = task_req("ask", Some(&task.id), "Rename One to Pilot?", &p.root, None);
    let Reply::Tasks { tasks, .. } = dispatch(&p.sessions, Some(&p.caller(LEAD)), ask).unwrap()
    else {
        panic!("expected question")
    };
    let item = ItemParams {
        ask_id: Some(tasks[0].task.ask.as_ref().unwrap().id.clone()),
        ..Default::default()
    };
    let yes = task_req("answer", Some(&task.id), "Yes", &p.root, Some(item));
    dispatch(&p.sessions, None, yes).unwrap();
    assert_eq!(p.call(LEAD, &["show"]).unwrap()["stages"][0]["name"], "One");
    assert!(p.call(LEAD, &["stage", "rename", "One", "Pilot"]).is_err());
    assert_eq!(fs::read(&p.path).unwrap(), before);
}

#[test]
fn road_lead_leaves_damage_alone() {
    let p = Project::new();
    p.call(LEAD, &["show"]).unwrap();
    let copy = p.path.with_extension("previous.json");
    let good = fs::read(&p.path).unwrap();
    for damaged in [&p.path, &copy] {
        fs::write(damaged, b"{").unwrap();
        let pair = || [fs::read(&p.path).unwrap(), fs::read(&copy).unwrap()];
        let before = pair();
        for words in [&["show"][..], MOVE] {
            let why = p.call(LEAD, words).unwrap_err();
            assert!(!why.contains(p.home.path().to_str().unwrap()));
            assert_eq!(pair(), before);
            assert_eq!(fs::read_dir(p.path.parent().unwrap()).unwrap().count(), 2);
        }
        fs::write(damaged, &good).unwrap();
    }
}

#[test]
fn road_idea_convert_is_owner_only_and_plan_task_attaches_via_assign() {
    let p = Project::new();
    let before = fs::read(&p.path).unwrap();
    assert!(p.call(LEAD, &["idea", "convert", "i1"]).is_err());
    assert!(p.call(WORKER, &["idea", "convert", "i1"]).is_err());
    assert_eq!(fs::read(&p.path).unwrap(), before);
    assert!(p.ledger.list().unwrap().is_empty());

    let converted = p.call("", &["idea", "convert", "i1"]).unwrap();
    let dated = converted["id"].as_str().unwrap().to_string();
    let short = converted["task"].as_str().unwrap().to_string();
    assert_eq!(p.ledger.list().unwrap().len(), 1);

    // Promote to a code item (ever_code) so board_task_put would refuse it, then attach via task assign.
    p.ledger
        .change_task_with_wakes(&short, |t, _| {
            t.ever_code = true;
            Ok(true)
        })
        .unwrap();

    let mut assign = task_req("assign", Some(&dated), "worker", &p.root, None);
    if let Request::Task { session, .. } = &mut assign {
        *session = Some(NEXT.into());
    }
    // Worker still cannot assign; wrong dated key is refused; owner attaches via dated plan key.
    assert!(dispatch(&p.sessions, Some(&p.caller(WORKER)), assign.clone()).is_err());
    let mut wrong = assign.clone();
    if let Request::Task { id, .. } = &mut wrong {
        *id = Some(format!("{short}@999999"));
    }
    assert!(dispatch(&p.sessions, None, wrong).is_err());

    let Reply::Tasks { tasks, .. } = dispatch(&p.sessions, None, assign).unwrap() else {
        panic!("expected task reply");
    };
    assert_eq!(tasks[0].task.id, short);
    let seat = tasks[0]
        .task
        .seats
        .iter()
        .find(|s| s.session == NEXT)
        .expect("started session attached as seat");
    assert!(seat.writes);
    assert_eq!(seat.briefed_by, Some(crate::ledger::BriefBy::Owner));
}
