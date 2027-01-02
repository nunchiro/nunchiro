// The model table at a start: which row a task reads, and what happens when no model of the row can work.
use super::*;
use crate::ledger::work::{KINDS, Work};
use crate::staffing::rows::{DEFAULT_KEY, ON_HERE, OnHere, on_here};
use crate::team::LEVELS_KEY;

struct Home {
    dir: PathBuf,
    ledger: Ledger,
    task: Task,
    core: Mutex<Sessions>,
    _on: OnHere,
}

/// A home where `agents` have a verified plan. The table is on for this test's thread.
fn home(name: &str, agents: &[Agent]) -> Home {
    let on = on_here();
    crate::sessions::tests::fake_agents();
    let (dir, ledger, task) = fixture(name);
    let (mut accounts, mut features) = (String::from("version = 1\n"), serde_json::Map::new());
    for agent in agents {
        verified(&dir, &task.place, *agent);
        let text = std::fs::read_to_string(dir.join("accounts.toml")).unwrap();
        accounts += text.strip_prefix("version = 1\n").unwrap();
        let settings: Value =
            serde_json::from_slice(&std::fs::read(dir.join("settings.json")).unwrap()).unwrap();
        features.extend(settings["features"].as_object().unwrap().clone());
    }
    std::fs::write(dir.join("accounts.toml"), accounts).unwrap();
    let settings = json!({ "features": features }).to_string();
    std::fs::write(dir.join("settings.json"), settings).unwrap();
    let core = Mutex::new(Sessions::open(&dir).unwrap());
    Home {
        dir,
        ledger,
        task,
        core,
        _on: on,
    }
}

impl Home {
    fn set(&self, key: &str, value: Value) {
        let mut core = self.core.lock().unwrap();
        core.settings.features.insert(key.into(), value);
    }

    /// Only this Claude model for the work: with a Codex plan alone, no model of the row can work.
    fn only_opus(&self, id: &str) {
        let models = json!({"models": [{"agent": "claude", "model": "opus"}]});
        self.set(&format!("team.work.{id}"), models);
    }

    fn kind(&mut self, word: &str) {
        self.task.work = Some(Work {
            row: word.into(),
            by_owner: false,
        });
    }

    fn start(&self, role: &str, level: Level) -> Result<nunchiro_vocab::RouteStamp, String> {
        let role = crate::roles::Roles::open(&self.dir).preview(role).unwrap();
        let request = Request {
            level: Some(level),
            ..request(&self.task, &role, "")
        };
        match plan(&self.core, &self.dir, request)? {
            Reply::Staff {
                route: Some(stamp), ..
            } => Ok(stamp),
            other => panic!("not staffed: {other:?}"),
        }
    }

    fn model(&self, role: &str, level: Level) -> Option<String> {
        self.start(role, level).unwrap().model
    }

    fn cross(&self, on: bool) {
        let rule = |p: &mut Place| {
            p.reviewer_family = on;
            Ok(())
        };
        self.ledger.set_rule(&self.task.place, rule).unwrap();
    }

    fn built_by(&mut self, kind: AgentKind) {
        let id = &self.task.id;
        (self.ledger)
            .seat_as(id, "b", "Builder · X", None, 2, &|_| false, false, None)
            .unwrap();
        self.ledger.seat_kind("b", kind).unwrap();
        let work = self.task.work.take();
        self.task = self.ledger.list().unwrap().remove(0);
        self.task.work = work;
    }
}

const SIZES: [Level; 3] = [Level::Light, Level::Standard, Level::Deep];

#[test]
fn nothing_changes_while_the_table_is_off() {
    let mut h = home("table-off", &[Agent::Claude, Agent::Codex]);
    ON_HERE.set(false);
    h.set(DEFAULT_KEY, json!("order"));
    for role in ["Builder", "Reviewer"] {
        for level in SIZES {
            let pick = |h: &Home| {
                let mut stamp = h.start(role, level).unwrap();
                stamp.at_ms = 0;
                stamp
            };
            h.task.work = None;
            let today = pick(&h);
            let noted = (&today.work, &today.row, today.protected);
            assert_eq!(noted, (&None, &None, None));
            if role == "Builder" {
                let before = ["haiku", "sonnet", "opus"][level as usize];
                assert_eq!(today.model.as_deref(), Some(before));
            }
            for (kind, _) in KINDS {
                h.only_opus(kind);
                h.kind(kind);
                assert_eq!(pick(&h), today, "{role} {level:?} {kind}");
            }
        }
    }
}

/// A row that was stored before a rule became stricter must not block the other settings of a save. Only a model that
/// this save brings into the row is judged, and the row is judged again when it is used.
#[test]
fn stored_work_row_does_not_refuse_a_save() {
    use crate::{api::LifetimePatch, staffing::rows};
    let (key, pace) = ("team.work.security", "team.pace_learn");
    let cell = |agent: &str, model: &str| json!({"agent": agent, "model": model});
    let (old, opus) = (
        cell("codex", "gpt-7-astra[1m]-mini"),
        cell("claude", "opus"),
    );
    for table_on in [false, true] {
        let h = home(&format!("old-row-{table_on}"), &[]);
        ON_HERE.set(table_on);
        let stored = json!({"models": [old]});
        h.set(key, stored.clone());
        let save = |row: serde_json::Value, learn: bool| {
            let patch = LifetimePatch {
                features: Some([(key.to_string(), row), (pace.to_string(), learn.into())].into()),
                ..Default::default()
            };
            let mut core = h.core.lock().unwrap();
            let saved = core
                .handle(crate::api::Request::QuitSettings { patch })
                .map(drop);
            (saved, core.settings.features.clone())
        };
        let (saved, _) = save(stored, false);
        assert_eq!(saved, Ok(()), "unchanged, table {table_on}");
        let (saved, features) = save(
            json!({"models": [old, opus], "prefer": "claude/opus"}),
            false,
        );
        assert_eq!(saved, Ok(()), "only Opus is new, table {table_on}");
        assert!(rows::row(&features, "security").is_err(), "not for use");
        let helium = cell("acp:antigravity", "helium");
        let (saved, features) = save(json!({"models": [old, helium]}), true);
        assert!(saved.unwrap_err().contains("helium"), "table {table_on}");
        assert_eq!(features[pace], false, "a refused save writes nothing");
    }
}

#[test]
fn existing_home_keeps_haiku_sonnet_opus_without_a_kind() {
    let mut h = home("table-existing", &[Agent::Claude, Agent::Codex]);
    let models = || SIZES.map(|level| h.model("Builder", level).unwrap());
    assert_eq!(models(), ["haiku", "sonnet", "opus"]);
    h.set(
        LEVELS_KEY,
        json!({"claude": {"light": {"model": "sonnet"}}}),
    );
    assert_eq!(models(), ["sonnet", "sonnet", "opus"]);
    h.set(
        DEFAULT_KEY,
        json!({"claude": {"standard": {"model": "opus"}}}),
    );
    assert_eq!(models(), ["sonnet", "opus", "opus"]);
    h.kind("other");
    assert_eq!(h.model("Builder", Level::Light).unwrap(), "sonnet");
}

#[test]
fn new_home_starts_with_opus() {
    let h = home("table-new", &[Agent::Claude, Agent::Codex]);
    h.set(DEFAULT_KEY, json!("order"));
    for level in SIZES {
        assert_eq!(h.model("Builder", level).unwrap(), "opus");
    }
}

#[test]
fn kind_gives_the_first_model_of_its_row() {
    let mut h = home("table-kind", &[Agent::Claude, Agent::Codex]);
    h.kind("code");
    let stamp = h.start("Builder", Level::Deep).unwrap();
    assert!(stamp.model.as_deref().unwrap().ends_with("astra"));
    assert_eq!(stamp.effort.as_deref(), Some("high"));
    assert!(stamp.why.contains("Work: code"), "{}", stamp.why);
    h.kind("web");
    assert_eq!(h.model("Builder", Level::Light).unwrap(), "sonnet");
}

/// A Codex plan with a usable default, and a row that has only a Claude model.
fn waits(id: &str, role: &str) {
    let mut h = home(&format!("table-waits-{id}"), &[Agent::Codex]);
    h.only_opus(id);
    assert!(h.start(role, Level::Deep).is_ok(), "the default works");
    h.kind(id);
    let refused = h.start(role, Level::Deep).unwrap_err();
    assert!(refused.contains(&format!("\"{id}\"")), "{refused}");
}

#[test]
fn review_waits_and_never_uses_everything_else() {
    waits("review", "Reviewer");
}

#[test]
fn security_waits_and_never_uses_everything_else() {
    waits("security", "Builder");
}

#[test]
fn security_review_waits_and_never_uses_everything_else() {
    waits("security_review", "Reviewer");
}

#[test]
fn research_waits_and_never_uses_everything_else() {
    waits("research", "Builder");
}

#[test]
fn small_and_read_fall_back_to_the_users_default() {
    let mut h = home("table-small", &[Agent::Codex]);
    for id in ["small", "read"] {
        h.only_opus(id);
        h.kind(id);
        let stamp = h.start("Builder", Level::Light).unwrap();
        // The level cell of Codex names no model.
        assert_eq!((stamp.model, stamp.effort.as_deref()), (None, Some("low")));
        assert!(stamp.why.contains("Your default"), "{}", stamp.why);
    }
}

#[test]
fn other_rows_never_fall_back_to_a_weaker_default() {
    let mut h = home("table-order", &[Agent::Codex]);
    for id in ["code", "screens", "web", "writing", "stuck", "apps"] {
        h.only_opus(id);
        h.kind(id);
        let stamp = h.start("Builder", Level::Light).unwrap();
        assert!(stamp.model.as_deref().unwrap().ends_with("astra"), "{id}");
        assert!(stamp.why.contains(id), "{}", stamp.why);
    }
}

#[test]
fn avoid_holds_in_the_fallback() {
    let mut h = home("table-avoid", &[Agent::Codex]);
    let models = json!([{"agent": "claude", "model": "opus"}]);
    for id in ["code", "small"] {
        h.set(
            &format!("team.work.{id}"),
            json!({"models": models, "avoid": ["codex/astra"]}),
        );
        h.kind(id);
        assert!(h.start("Builder", Level::Deep).is_err(), "{id}");
    }
}

#[test]
fn unreadable_row_waits_and_names_itself() {
    let mut h = home("table-unread", &[Agent::Claude, Agent::Codex]);
    h.set("team.work.code", json!({"models": "opus"}));
    h.kind("code");
    let refused = h.start("Builder", Level::Deep).unwrap_err();
    assert!(refused.contains("team.work.code"), "{refused}");
    h.kind("web");
    assert!(h.start("Builder", Level::Deep).is_ok());
}

#[test]
fn review_of_a_task_without_a_kind_is_as_today() {
    let mut h = home("table-review", &[Agent::Claude, Agent::Codex]);
    h.built_by(AgentKind::Codex);
    let review = |h: &Home| h.model("Reviewer", Level::Light).unwrap();
    ON_HERE.set(false);
    let today = review(&h);
    ON_HERE.set(true);
    assert_eq!(review(&h), today);
    h.kind("other");
    assert_eq!(
        review(&h),
        "opus",
        "`other` was named, so its review has a row"
    );
}

#[test]
fn review_of_code_obeys_the_switch() {
    let mut h = home("table-switch", &[Agent::Claude]);
    h.kind("code");
    h.built_by(AgentKind::Claude);
    assert!(h.start("Reviewer", Level::Deep).is_err());
    h.cross(false);
    assert_eq!(h.model("Reviewer", Level::Deep).unwrap(), "opus");
}

#[test]
fn security_review_needs_another_maker_with_the_switch_off() {
    let mut h = home("table-security", &[Agent::Claude, Agent::Codex]);
    h.kind("security");
    h.built_by(AgentKind::Claude);
    h.cross(false);
    let model = h.model("Reviewer", Level::Deep).unwrap();
    assert!(model.ends_with("astra"), "{model}");
    let core = h.core.lock().unwrap();
    let held = core.worker_slots.pending.values().next().unwrap();
    assert!(held.strict, "another model must not take the seat later");
}

#[test]
fn security_verdict_of_the_builders_maker_is_refused() {
    let mut h = home("table-verdict", &[Agent::Claude]);
    h.built_by(AgentKind::Claude);
    h.cross(false);
    let place = h.ledger.try_place(&h.task.place).unwrap();
    let seat = crate::ledger::Seat {
        session: "r".into(),
        writes: false,
        ..h.task.seats[0].clone()
    };
    let verdict = |h: &Home| verify_reviewer(&h.core.lock().unwrap(), &h.task, &seat, &place);
    h.kind("code");
    verdict(&h).unwrap();
    for kind in ["security", "security_review"] {
        h.kind(kind);
        assert!(verdict(&h).is_err(), "{kind}");
    }
}

#[test]
fn review_path_uses_security_review() {
    let mut h = home("table-path", &[Agent::Claude, Agent::Codex]);
    h.kind("code");
    h.built_by(AgentKind::Claude);
    let rule = |p: &mut Place| {
        (p.reviewer_family, p.review_paths) = (false, vec!["src/lock".into()]);
        Ok(())
    };
    h.ledger.set_rule(&h.task.place, rule).unwrap();
    // The test folder lies in the repository of this code. Work in a checkout itself counts as protected.
    h.task.checkout_base = None;
    assert_eq!(h.model("Reviewer", Level::Deep).unwrap(), "opus");
    h.task.protected_seen = Some(crate::ledger::ProtectedSeen {
        revision: String::new(),
        files: vec!["src/lock/key.rs".into()],
    });
    let stamp = h.start("Reviewer", Level::Deep).unwrap();
    assert!(stamp.why.contains("security_review"), "{}", stamp.why);
    assert_eq!(stamp.harness.as_str(), "codex");
}

#[test]
fn account_off_for_auto_is_never_the_default() {
    let mut h = home("table-off-account", &[Agent::Claude, Agent::Codex]);
    let codex = h.core.lock().unwrap().settings.features["accounts.default.codex"].clone();
    let only = json!([format!("codex:{}", codex.as_str().unwrap())]);
    h.set(billing::AUTO_KEY, only);
    for kind in [None, Some("other"), Some("small"), Some("read")] {
        h.task.work = None;
        if let Some(kind) = kind {
            h.kind(kind);
        }
        let stamp = h.start("Builder", Level::Light).unwrap();
        assert_eq!(stamp.harness.as_str(), "codex", "{kind:?}");
    }
    h.set(billing::AUTO_KEY, json!([]));
    assert!(h.start("Builder", Level::Light).is_err());
}

impl Home {
    /// Changes the stored task, as another program does while a start is on its way.
    fn change(&self, change: impl Fn(&mut Task)) {
        let write = |t: &mut Task, _: &mut Vec<crate::ledger::OwedWake>| {
            change(t);
            Ok(true)
        };
        (self.ledger)
            .change_task_with_wakes(&self.task.id, write)
            .unwrap();
    }

    fn stored_kind(&mut self, word: &str) {
        self.kind(word);
        self.change(|t| t.work.clone_from(&self.task.work));
    }

    fn reserved(&self, role: &str) -> Launch {
        let role = crate::roles::Roles::open(&self.dir).preview(role).unwrap();
        planned(&self.core, &self.dir, request(&self.task, &role, ""))
    }

    fn refused(&self, launch: &Launch) -> String {
        let mut core = self.core.lock().unwrap();
        let started = core.start_with_parent(launch, None);
        let _ = core.handle(crate::api::Request::Stop);
        started.map(|s| s.id).unwrap_err()
    }
}

#[test]
fn stamp_says_what_the_model_was_chosen_for() {
    let mut h = home("table-stamp", &[Agent::Claude, Agent::Codex]);
    let noted = |h: &Home, role: &str| {
        let stamp = h.start(role, Level::Deep).unwrap();
        (stamp.work, stamp.row, stamp.protected)
    };
    assert_eq!(noted(&h, "Builder"), (None, None, None));
    h.kind("code");
    let code = || Some(String::from("code"));
    assert_eq!(noted(&h, "Builder"), (code(), code(), None));
    let review = Some("review".into());
    assert_eq!(noted(&h, "Reviewer"), (code(), review, Some(false)));
}

#[test]
fn reserved_seat_does_not_start_after_the_kind_changed() {
    let mut h = home("table-reserved", &[Agent::Claude, Agent::Codex]);
    h.stored_kind("code");
    let launch = h.reserved("Builder").prepare().unwrap();
    h.stored_kind("security");
    let refused = h.refused(&launch);
    assert!(refused.contains("work_changed"), "{refused}");
}

#[test]
fn changed_kind_with_the_same_row_decides_again() {
    // Both kinds are reviewed by the row `review`.
    let mut h = home("table-same-row", &[Agent::Claude, Agent::Codex]);
    h.stored_kind("code");
    let launch = h.reserved("Reviewer").prepare().unwrap();
    h.stored_kind("small");
    let refused = h.refused(&launch);
    assert!(refused.contains("work_changed"), "{refused}");
}

#[test]
fn path_protected_after_the_reservation_decides_again() {
    let mut h = home("table-path-late", &[Agent::Claude, Agent::Codex]);
    let rule = |p: &mut Place| {
        p.review_paths = vec!["src/lock".into()];
        Ok(())
    };
    h.ledger.set_rule(&h.task.place, rule).unwrap();
    // Else the path counts as protected from the start: the test folder lies in the repository of this code.
    h.task.checkout_base = None;
    h.change(|t| t.checkout_base = None);
    h.stored_kind("code");
    let launch = h.reserved("Reviewer");
    h.change(|t| {
        t.protected_seen = Some(crate::ledger::ProtectedSeen {
            revision: String::new(),
            files: vec!["src/lock/key.rs".into()],
        });
    });
    let refused = launch.prepare().map(|l| l.id.clone()).unwrap_err();
    assert!(refused.contains("work_changed"), "{refused}");
}

#[test]
fn keyed_retry_decides_again_after_the_kind_changed() {
    let mut h = home("table-keyed", &[Agent::Claude, Agent::Codex]);
    let role = crate::roles::Roles::open(&h.dir)
        .preview("Builder")
        .unwrap();
    let ask = |h: &Home| match plan(&h.core, &h.dir, request(&h.task, &role, "k")).unwrap() {
        Reply::Staff {
            route: Some(stamp),
            receipt: Some(receipt),
            ..
        } => (stamp, receipt),
        other => panic!("not staffed: {other:?}"),
    };
    h.kind("code");
    let first = ask(&h);
    assert_eq!(ask(&h), first, "a retry gets the same answer");
    h.kind("screens");
    let (stamp, receipt) = ask(&h);
    assert_eq!(stamp.model.as_deref(), Some("opus"));
    assert_eq!(receipt, first.1);
}

#[test]
fn verdict_of_a_seat_chosen_for_a_protected_path_needs_another_maker() {
    let mut h = home("table-path-verdict", &[Agent::Claude]);
    h.kind("code");
    h.built_by(AgentKind::Claude);
    h.cross(false);
    let place = h.ledger.try_place(&h.task.place).unwrap();
    let mut route = h.start("Reviewer", Level::Deep).unwrap();
    let mut verdict = |protected| {
        route.protected = Some(protected);
        let seat = crate::ledger::Seat {
            session: "r".into(),
            writes: false,
            route: Some(route.clone()),
            ..h.task.seats[0].clone()
        };
        verify_reviewer(&h.core.lock().unwrap(), &h.task, &seat, &place)
    };
    verdict(false).unwrap();
    assert!(verdict(true).is_err());
}

impl Home {
    fn pin(&self, agent: Option<AgentKind>) {
        let rule = |p: &mut Place| {
            p.pins.clear();
            for role in ["builder", "reviewer"] {
                p.pins.extend(agent.map(|kind| (role.into(), kind)));
            }
            Ok(())
        };
        self.ledger.set_rule(&self.task.place, rule).unwrap();
    }

    /// The slot that an earlier start holds would count in the next choice.
    fn free(&self) {
        self.core.lock().unwrap().worker_slots.pending.clear();
    }

    /// What `task explain` says and what `task staff` then starts, or why nothing can start.
    fn both(&self, role: &str) -> [Value; 2] {
        let short = |stamp: &Value| {
            let of = |key: &str| stamp[key].clone();
            json!([of("harness"), of("model"), of("effort"), of("row")])
        };
        self.free();
        let said = explain(&self.core, &self.dir, &self.task, role, None).unwrap();
        let purpose = crate::ledger::StaffFor::Keyed(None, "");
        let (core, dir, task) = (&self.core, &self.dir, &self.task);
        let real =
            crate::ledger::staff_plan(core, dir, task, role, None, None, None, None, None, purpose);
        let real = match real {
            Ok(Reply::Staff { route, .. }) => short(&serde_json::to_value(route).unwrap()),
            Ok(other) => panic!("not staffed: {other:?}"),
            Err(why) => why.into(),
        };
        let said = match &said["winner"] {
            Value::Null => said["line"].clone(),
            winner => short(winner),
        };
        [said, real]
    }
}

#[test]
fn preview_equals_the_real_start() {
    let mut h = home("table-preview", &[Agent::Claude, Agent::Codex]);
    for pin in [None, Some(AgentKind::Codex), Some(AgentKind::Claude)] {
        h.pin(pin);
        for default in [Value::Null, json!("order")] {
            h.set(DEFAULT_KEY, default.clone());
            h.task.work = None;
            h.free();
            let page = simulate(&h.core.lock().unwrap(), &h.task.place).unwrap();
            let [said, _] = h.both("Builder");
            assert_eq!(page["winner"]["harness"], said[0], "{pin:?} {default}");
            assert_eq!(page["winner"]["model"], said[1], "{pin:?} {default}");
            for role in ["Builder", "Reviewer"] {
                h.task.work = None;
                let [said, real] = h.both(role);
                assert_eq!(said, real, "{role} {pin:?} {default}");
                for (kind, _) in KINDS {
                    h.kind(kind);
                    let [said, real] = h.both(role);
                    assert_eq!(said, real, "{role} {pin:?} {default} {kind}");
                }
            }
        }
    }
}

/// The project names Codex and its account, and this account is off for Auto.
fn account_off(name: &str) -> Home {
    let h = home(name, &[Agent::Claude, Agent::Codex]);
    let claude = h.core.lock().unwrap().settings.features["accounts.default.claude"].clone();
    let only = json!([format!("claude:{}", claude.as_str().unwrap())]);
    h.set(billing::AUTO_KEY, only);
    h.pin(Some(AgentKind::Codex));
    let rule = |p: &mut Place| {
        p.account = Some("plan".into());
        Ok(())
    };
    h.ledger.set_rule(&h.task.place, rule).unwrap();
    h
}

/// A start says first what is wrong with the asked thinking level, and then that the account is off.
#[test]
fn start_on_an_account_that_is_off_keeps_the_order_of_its_refusals() {
    let h = account_off("table-off-effort");
    let place = h.ledger.try_place(&h.task.place).unwrap();
    let mut role = crate::roles::Roles::open(&h.dir)
        .preview("Builder")
        .unwrap();
    let pin = crate::ledger::project_pin(&place, &mut role);
    let refused = |effort: Option<&str>| {
        let request = Request {
            effort: effort.map(String::from),
            pin,
            ..request(&h.task, &role, "")
        };
        plan(&h.core, &h.dir, request).map(drop).unwrap_err()
    };
    for on in [false, true] {
        ON_HERE.set(on);
        let wrong = refused(Some("no such level"));
        assert_eq!(wrong, "unknown effort for this model", "table on: {on}");
        assert_eq!(refused(None), "operation not granted", "table on: {on}");
    }
}

/// No start takes this account, so no preview may offer it.
#[test]
fn preview_refuses_the_account_that_the_start_refuses() {
    let h = account_off("table-off-refused");
    for on in [false, true] {
        ON_HERE.set(on);
        let [said, real] = h.both("Builder");
        assert_eq!(real, "operation not granted", "table on: {on}");
        assert_eq!(said, real, "table on: {on}");
        let why = explain(&h.core, &h.dir, &h.task, "Builder", None).unwrap();
        assert!(why["rejected"].to_string().contains("not_auto"), "{why}");
        let page = simulate(&h.core.lock().unwrap(), &h.task.place).unwrap();
        assert_eq!(page["winner"], Value::Null, "table on: {on}");
    }
}

/// The seat runs Opus. A bot of the project with Sonnet could work, but the conversation goes on with Opus or not at all.
#[test]
fn seat_does_not_move_when_its_model_has_no_room_left() {
    use crate::usage::{ExtraLimit, Limit};
    let mut h = home("table-no-room", &[Agent::Claude]);
    h.kind("web");
    h.built_by(AgentKind::Claude);
    let team = crate::team::Team::open(&h.dir);
    let bot = json!({"id": "", "kind": "claude", "model": "sonnet", "name": "Editor", "job": "Edit", "project": h.task.place});
    let bots = team.save(None, serde_json::from_value(bot).unwrap());
    let soul = team.soul(&bots.unwrap()[0].id);
    let seen = crate::library::scan::sha256_hex(&std::fs::read(&soul).unwrap());
    let grant =
        json!({"enabled": true, "project": h.task.place, "install": h.dir, "soul_ack": seen});
    std::fs::write(soul.with_file_name("delegation.json"), grant.to_string()).unwrap();

    let place = h.ledger.try_place(&h.task.place).unwrap();
    let now = (crate::queue::now_ms() / 1000) as i64;
    let mut core = h.core.lock().unwrap();
    stopped_writer(&mut core, "b", &h.task.place, "auto");
    let mut meta = core.entries["b"].meta.clone();
    meta.model = Some("opus".into());
    let mut moves = |left_pct| {
        let limit = |left_pct| Limit {
            left_pct,
            resets_at: now + 3600,
        };
        let mut rows = load_rows(&h.dir).unwrap();
        for row in &mut rows {
            (row.session, row.weekly) = (Some(limit(80)), Some(limit(80)));
            (row.session_at, row.weekly_at, row.limits_at) = (Some(now), Some(now), Some(now));
            row.extra_limits = vec![ExtraLimit {
                key: "seven_day_opus".into(),
                limit: limit(left_pct),
                window_mins: None,
            }];
        }
        let account = Some("plan");
        let got = replacement(
            &mut core, &h.task, &meta, &place, account, None, None, true, false, &rows,
        );
        got.map(|(_, held)| held.plan.stamp.model.clone())
    };
    let refused = moves(0);
    assert!(refused.is_err(), "{refused:?}");
    assert!(refused.unwrap_err().contains("out of room"));
    assert_eq!(moves(60), Ok(Some("opus".into())));
}

/// Antigravity takes only a name from its own list. For another one it runs on its own choice.
#[test]
fn antigravity_starts_security_only_on_a_model_that_it_listed() {
    let mut h = home("table-antigravity", &[Agent::Claude]);
    h.kind("security");
    let mut role = crate::roles::Roles::open(&h.dir)
        .preview("Builder")
        .unwrap();
    (role.kind, role.agent) = (AgentKind::Acp, Some("antigravity".into()));
    (role.model, role.effort) = (None, None);
    let start = || plan(&h.core, &h.dir, request(&h.task, &role, ""));
    assert!(start().is_err(), "no list is known");
    let listed = json!({"antigravity": [{"value": "gemini-4-neon", "label": "Neon"}]});
    std::fs::write(h.dir.join("acp-models.json"), listed.to_string()).unwrap();
    let Reply::Staff { route, session, .. } = start().unwrap() else {
        panic!("not staffed");
    };
    assert_eq!(route.unwrap().model.as_deref(), Some("gemini-4-neon"));
    assert_eq!(session.model.as_deref(), Some("gemini-4-neon"));
}

/// `agent start`: a seat that the core cannot give as asked is refused before a place is reserved.
#[test]
fn own_seat_is_what_the_caller_asked_or_nothing() {
    use crate::ledger::{OwnSeat, StaffFor, staff_plan};
    let mut h = home("table-own-seat", &[Agent::Claude]);
    let [fix, second, other] = ["fix", "second", "other"].map(|name| h.dir.join(name));
    for dir in [&fix, &second, &other] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (config, ..) = accounts::folder_by_label(&h.dir, Agent::Claude, "plan").unwrap();
    let trusted =
        json!({"projects": {(h.dir.display().to_string()): {"hasTrustDialogAccepted": true}}});
    std::fs::write(config.join(".claude.json"), trusted.to_string()).unwrap();
    let place = h.task.place.clone();
    for (role, worktrees, project, wants) in [
        // The Builder writes, so it is no answer to `--read-only`.
        ("Builder", &[] as &[&PathBuf], &place, Err("only reads")),
        ("Scout", &[], &place, Ok(None)),
        // The caller names the worktree of the task, which lies outside the project.
        ("Scout", &[&fix], &fix, Ok(Some(&fix))),
        ("Scout", &[&fix], &place, Ok(Some(&fix))),
        ("Scout", &[&fix, &second], &second, Ok(Some(&second))),
        ("Scout", &[&fix], &other, Err("belongs to")),
    ] {
        h.free();
        h.task.worktrees = worktrees.iter().map(|dir| dir.to_path_buf()).collect();
        let own = OwnSeat {
            name: "w".into(),
            read_only: true,
            project: Some(project.clone()),
            ..OwnSeat::default()
        };
        let (purpose, account) = (StaffFor::Own(None, "", &own), Some("plan".into()));
        let (core, dir, task) = (&h.core, &h.dir, &h.task);
        let got = staff_plan(
            core, dir, task, role, None, None, None, account, None, purpose,
        );
        let held = core.lock().unwrap().worker_slots.pending.len();
        let case = format!("{role} {worktrees:?} {project:?}: {got:?}");
        match (&got, wants) {
            (
                Ok(Reply::Staff {
                    folder, session, ..
                }),
                Ok(wanted),
            ) => {
                assert_eq!(folder.as_ref(), wanted, "{case}");
                assert_eq!(session.account.as_deref(), Some("plan"), "{case}");
                assert_eq!(held, 1, "{case}");
            }
            (Err(why), Err(wanted)) => {
                assert!(why.contains(wanted), "{case}");
                assert_eq!(held, 0, "{case}");
            }
            _ => panic!("{case}"),
        }
    }
}

#[test]
fn project_pin_is_in_the_preview_while_the_table_is_off() {
    let h = home("table-off-pin", &[Agent::Claude, Agent::Codex]);
    ON_HERE.set(false);
    let page = |h: &Home| simulate(&h.core.lock().unwrap(), &h.task.place).unwrap();
    assert_eq!(page(&h)["winner"]["harness"], "claude");
    h.pin(Some(AgentKind::Codex));
    let [said, real] = h.both("Builder");
    assert_eq!(said, real);
    assert_eq!(said[0], "codex", "{said}");
    h.free();
    assert_eq!(page(&h)["winner"]["harness"], "codex");
}
