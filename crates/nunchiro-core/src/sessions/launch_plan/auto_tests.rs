// The list "Auto may use" at the choice, the reservation and the last check before a start.
use super::*;
use crate::accounts::billing::AUTO_KEY;
use crate::sessions::tests_seed_meta;

const OFF: &str = "No account is on for Auto. Turn one on in Settings > Staffing.";

fn set(core: &Registry, key: &str, value: Value) {
    let mut s = core.lock().unwrap();
    s.settings.features.insert(key.into(), value);
}
/// A home with one verified Codex plan, the default for new sessions.
fn plan_home(name: &str) -> (PathBuf, Ledger, Task, Mutex<Sessions>, String) {
    crate::sessions::tests::fake_agents();
    let (home, ledger, task) = fixture(name);
    verified(&home, &task.place, Agent::Codex);
    let core = Sessions::open(&home).unwrap();
    let id = core.settings.features["accounts.default.codex"]
        .as_str()
        .unwrap()
        .to_string();
    (home, ledger, task, Mutex::new(core), format!("codex:{id}"))
}
fn winner(core: &Registry, home: &Path, task: &Task) -> Value {
    let report = explain(core, home, task, "Builder", None).unwrap();
    report["winner"]["pool"].clone()
}
fn refusal(core: &Registry, home: &Path, task: &Task) -> String {
    let role = crate::roles::Roles::open(home).preview("Builder").unwrap();
    plan(core, home, request(task, &role, "refused")).unwrap_err()
}

/// Stored values that are no list of accounts.
fn unreadable() -> [Value; 3] {
    [json!("codex:own"), json!(["codex own"]), json!({})]
}

#[test]
fn auto_unreadable_list_chooses_no_plan() {
    let (home, _, task, core, pool) = plan_home("auto-unread-plan");
    assert_eq!(winner(&core, &home, &task), pool.as_str());
    for broken in unreadable() {
        set(&core, AUTO_KEY, broken.clone());
        assert_eq!(winner(&core, &home, &task), Value::Null, "{broken}");
        assert_eq!(refusal(&core, &home, &task), OFF);
    }
}

#[test]
fn auto_unreadable_list_stops_a_reserved_plan_before_its_start() {
    let (home, _, task, core, _) = plan_home("auto-unread-held");
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    let launch = planned(&core, &home, request(&task, &role, "held"))
        .prepare()
        .unwrap();
    validate(&core.lock().unwrap(), &launch).unwrap();
    for broken in unreadable() {
        set(&core, AUTO_KEY, broken.clone());
        let checked = validate(&core.lock().unwrap(), &launch);
        assert!(checked.is_err(), "{broken}");
    }
}

#[test]
fn auto_unreadable_list_chooses_nothing_paid() {
    let (home, core, task) = paid("auto-unread-paid", "claude");
    assert_eq!(winner(&core, &home, &task), meter::POOL);
    for broken in unreadable() {
        set(&core, AUTO_KEY, broken.clone());
        assert_eq!(winner(&core, &home, &task), Value::Null, "{broken}");
        assert_eq!(refusal(&core, &home, &task), OFF);
    }
}

#[test]
fn auto_unreadable_list_reserves_nothing_paid() {
    let (home, core, task) = paid("auto-unread-reserve", "claude");
    let launch = paid_launch(&home, &core, &task, "held").prepare().unwrap();
    let held = launch.routing.as_ref().unwrap().plan.pool.clone();
    drop(launch);
    openrouter::test_balance(&home, 200, false);
    drop(metered::reserve(&core.lock().unwrap(), &held).unwrap());
    for broken in unreadable() {
        set(&core, AUTO_KEY, broken.clone());
        let reserved = metered::reserve(&core.lock().unwrap(), &held);
        assert_eq!(reserved.err().as_deref(), Some("overflow_off"), "{broken}");
    }
}

#[test]
fn auto_unreadable_list_stops_a_reserved_paid_seat_before_its_start() {
    let (home, core, task) = paid("auto-unread-start", "claude");
    let launch = paid_launch(&home, &core, &task, "held").prepare().unwrap();
    openrouter::test_balance(&home, 200, false);
    validate(&core.lock().unwrap(), &launch).unwrap();
    for broken in unreadable() {
        set(&core, AUTO_KEY, broken.clone());
        let checked = validate(&core.lock().unwrap(), &launch);
        assert_eq!(checked.unwrap_err(), "overflow_off", "{broken}");
    }
}

#[test]
fn auto_everything_off_says_so_and_waits_for_no_quota() {
    let (home, ledger, task, core, pool) = plan_home("auto-off");
    let at = crate::queue::now_ms() + 60_000;
    let cooling = PoolId(pool);
    core.lock()
        .unwrap()
        .worker_slots
        .cooldowns
        .block(cooling, at);
    set(&core, AUTO_KEY, json!([]));
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    // The task names the account, whose plan is full.
    let mut named = request(&task, &role, "named");
    named.account = Some("plan".into());
    named.pin = true;
    assert_eq!(plan(&core, &home, named).unwrap_err(), OFF);
    assert_eq!(refusal(&core, &home, &task), OFF);
    assert!(ledger.owed_wakes().unwrap().is_empty());
    assert!(ledger.list().unwrap()[0].wait.is_none());
}

#[test]
fn auto_entries_without_an_account_are_everything_off() {
    let (home, _, task, core, _) = plan_home("auto-gone");
    for list in [
        json!(["codex:gone"]),
        json!(["openrouter", "acp:antigravity"]),
    ] {
        set(&core, AUTO_KEY, list);
        assert_eq!(refusal(&core, &home, &task), OFF);
    }
    // While the registry is not whole nobody knows that the account is gone.
    set(&core, AUTO_KEY, json!(["codex:gone"]));
    std::fs::write(home.join("accounts.toml"), "version = 9\n").unwrap();
    assert_ne!(refusal(&core, &home, &task), OFF);
    set(&core, AUTO_KEY, json!([]));
    assert_eq!(refusal(&core, &home, &task), OFF);
}

#[test]
fn auto_everything_off_leaves_a_local_agent_that_the_task_names() {
    let (home, _, task, core, _) = plan_home("auto-acp");
    set(&core, AUTO_KEY, json!([]));
    let mut role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    role.kind = AgentKind::Acp;
    role.agent = Some("antigravity".into());
    role.model = Some("gemini-pro".into());
    let mut req = request(&task, &role, "local");
    req.pin = true;
    assert_eq!(planned(&core, &home, req).start.kind, AgentKind::Acp);
}

#[test]
fn auto_paid_use_depends_on_its_own_switch_only() {
    let (home, core, task) = paid("auto-paid", "claude");
    for list in [json!([]), json!(["openrouter"]), json!(["acp:antigravity"])] {
        set(&core, AUTO_KEY, list.clone());
        assert_eq!(winner(&core, &home, &task), meter::POOL, "{list}");
    }
    // Turned off after the reservation: refused before the start, and the limits stay.
    let launch = paid_launch(&home, &core, &task, "held").prepare().unwrap();
    openrouter::test_balance(&home, 200, false);
    let mut off = core.lock().unwrap().settings.features[OVERFLOW_KEY].clone();
    off["enabled"] = json!(false);
    set(&core, OVERFLOW_KEY, off);
    let s = core.lock().unwrap();
    assert_eq!(validate(&s, &launch).unwrap_err(), "overflow_off");
}

#[test]
fn auto_plan_taken_off_after_the_reservation_does_not_start() {
    let (home, _, task, core, pool) = plan_home("auto-removed");
    set(&core, AUTO_KEY, json!([pool]));
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    let launch = planned(&core, &home, request(&task, &role, "held"))
        .prepare()
        .unwrap();
    validate(&core.lock().unwrap(), &launch).unwrap();
    set(&core, AUTO_KEY, json!(["claude:own"]));
    assert!(validate(&core.lock().unwrap(), &launch).is_err());
}

fn accepts_existing(core: &Registry, task: &Task, meta: Session) -> bool {
    let rows = current_rows(core).unwrap();
    let mut s = core.lock().unwrap();
    let role = crate::roles::Roles::open(&s.home)
        .preview("Builder")
        .unwrap();
    s.insert_test_entry(meta);
    admit_existing(&s, "worker", task, &Place::default(), &role, false, &rows).is_ok()
}

#[test]
fn next_uses_staffed_effort_instead_of_the_workers_preference() {
    let (home, _, task, core, _) = plan_home("next-effort");
    let (dir, _) = accounts::folder_by_label(&home, Agent::Codex, "plan").unwrap();
    let accepted = [
        (Some(Level::Light), Some("low")),
        (None, None),
        (None, Some("medium")),
    ]
    .map(|(level, effort)| {
        let mut m = tests_seed_meta("worker", AgentKind::Codex, &task.place, false, false, None);
        m.config_dir = Some(dir.clone());
        m.level = level;
        m.effort = effort.map(String::from);
        accepts_existing(&core, &task, m)
    });
    assert_eq!(accepted, [false, false, true]);
}

#[test]
fn next_never_reuses_a_paid_launch() {
    let (home, core, task) = paid("next-overflow", "claude");
    let launch = paid_launch(&home, &core, &task, "held");
    let mut m = tests_seed_meta("worker", AgentKind::Claude, &task.place, false, false, None);
    m.route = Some(launch.routing.as_ref().unwrap().plan.stamp.clone());
    m.model = launch.start.model.clone();
    drop(launch);
    openrouter::test_balance(&home, 200, false);
    assert_eq!(winner(&core, &home, &task), meter::POOL);
    assert!(!accepts_existing(&core, &task, m));
}
