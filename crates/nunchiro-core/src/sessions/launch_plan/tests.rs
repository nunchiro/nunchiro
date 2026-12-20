use super::*;
use crate::accounts::{SignedIn, billing::Overage};
use crate::machines::admission::SlotTable;
fn request<'a>(task: &'a Task, role: &'a crate::roles::Role, key: &'a str) -> Request<'a> {
    Request {
        task,
        role,
        key,
        folder: None,
        caller: None,
        prior: None,
        level: None,
        effort: None,
        account: None,
        pin: false,
    }
}

fn fixture(name: &str) -> (std::path::PathBuf, Ledger, Task) {
    let home = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("routing-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join("project")).unwrap();
    let home = home.canonicalize().unwrap();
    let ledger = Ledger::open(&home);
    let (task, _) = ledger
        .make(&home.join("project"), None, "Implement", &[], false, 1)
        .unwrap();
    (home, ledger, task)
}
#[test]
fn one_use_account_permit_allows_core_staffed_plan_seat_once_and_refuses_replay_or_metered() {
    let mut pool = PoolFacts {
        folder_trusted: true,
        id: PoolId("codex:own".into()),
        harnesses: vec![Harness("codex".into())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    };
    let mut permit = AccountPermit::mint("task", "seat", &pool).unwrap();
    assert!(!permit.consume("other", "seat", &pool.id));
    assert!(!permit.consume("task", "seat", &PoolId("claude:own".into())));
    assert!(permit.consume("task", "seat", &pool.id));
    assert!(!permit.consume("task", "seat", &pool.id));
    for billing in [Billing::Unknown, Billing::Metered] {
        pool.billing = billing;
        assert!(AccountPermit::mint("task", "seat", &pool).is_none());
    }
}
#[test]
fn pool_lease_drops_on_failed_launch_and_blocks_double_reservation() {
    let table = SlotTable::default();
    let pool = PoolId("codex:own".into());
    {
        let _hold = table.pools.reserve(&pool, Some("same"), 1).unwrap();
        assert!(
            table
                .pools
                .reserve(&PoolId("codex:another".into()), Some("same"), 1)
                .is_none()
        );
    }
    assert!(table.pools.reserve(&pool, Some("same"), 1).is_some());
}
#[test]
fn task_writer_facts_survive_40_seat_trim_for_cross_maker_review() {
    let (home, ledger, task) = fixture("writers");
    for i in 0..42 {
        let session = format!("writer-{i}");
        ledger
            .seat_as(
                &task.id,
                &session,
                "Builder · Implement",
                None,
                i + 2,
                &|_| false,
                false,
                None,
            )
            .unwrap();
        ledger
            .seat_kind(
                &session,
                if i == 0 {
                    AgentKind::Claude
                } else {
                    AgentKind::Codex
                },
            )
            .unwrap();
    }
    let saved = Ledger::open(&home).list().unwrap().remove(0);
    assert_eq!(saved.seats.len(), 40);
    let core = Sessions::open(&home).unwrap();
    let writers = task_facts(&core, &saved).writers;
    assert_eq!(writers.len(), 42);
    assert!(writers.iter().any(|w| w.maker.as_str() == "anthropic"));
    assert!(writers.iter().any(|w| w.maker.as_str() == "openai"));
    let facts = &serde_json::to_value(saved).unwrap()["writer_facts"];
    assert_eq!(facts[0]["session"], "writer-0");
    assert_eq!(facts[0]["maker"], "anthropic");
}
#[test]
fn durable_staffing_receipt_survives_restart_without_duplicate_seat() {
    let (home, ledger, task) = fixture("restart");
    let first = ledger.ensure_staff_receipt(&task.id, "Builder").unwrap();
    let other = ledger.ensure_staff_receipt(&task.id, "Reviewer").unwrap();
    assert_ne!(first, other);
    assert_eq!(
        Ledger::open(&home)
            .ensure_staff_receipt(&task.id, "Builder")
            .unwrap(),
        first
    );
    verified(&home, &task.place, Agent::Codex);
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    let core = Mutex::new(Sessions::open(&home).unwrap());
    let Reply::Staff {
        receipt: Some(token),
        route: Some(stamp),
        ..
    } = plan(&core, &home, request(&task, &role, "key")).unwrap()
    else {
        panic!("missing receipt")
    };
    ledger
        .bind_route(&task.id, &token, "started", &stamp, None, false)
        .unwrap();
    drop(core);
    let restarted = Ledger::open(&home);
    let role_id = role.id.as_deref().unwrap_or(&role.name);
    assert_eq!(
        restarted.staffing_key(&task.id, role_id, "key").unwrap(),
        token
    );
    assert!(
        restarted
            .bind_route(&task.id, &token, "duplicate", &stamp, None, false)
            .is_err()
    );
    let task = restarted.list().unwrap().remove(0);
    assert!(
        task.staffing
            .iter()
            .any(|r| r.session.as_deref() == Some("started"))
    );
}
#[test]
fn model_strict_fails_closed_on_unknown_or_conflicting_acp_maker() {
    let h = Harness("acp:antigravity".into());
    let p = PoolId(h.0.clone());
    let check = |actual| observe(&h, &p, Some("gemini-pro"), actual, true);
    assert!(check(Some("unverified")).is_err());
    assert!(check(Some("claude-opus")).is_err());
    assert!(check(None).is_err());
    assert!(check(Some("gemini-other")).is_err());
    assert_eq!(check(Some("gemini-pro")).unwrap().as_str(), "google");
}
#[test]
fn lead_explain_is_pure_dry_run_and_reserves_no_lease() {
    let (home, ledger, task) = fixture("explain");
    verified(&home, &task.place, Agent::Codex);
    let core = Mutex::new(Sessions::open(&home).unwrap());
    let before = ledger.list().unwrap();
    let answer = explain(&core, &home, &task, "Builder", None).unwrap();
    assert_eq!(answer["winner"]["harness"], "codex", "{answer}");
    assert!(answer["rejected"].is_array());
    assert_eq!(ledger.list().unwrap(), before);
    assert_eq!(core.lock().unwrap().worker_slots.pools.snapshot().len(), 0);
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    let Reply::Staff {
        receipt,
        mut session,
        ..
    } = plan(&core, &home, request(&task, &role, "first")).unwrap()
    else {
        panic!("not staffed")
    };
    assert!(plan(&core, &home, request(&task, &role, "second")).is_err());
    let mut s = core.lock().unwrap();
    let account = session.account.take();
    assert!(take(&mut s, receipt.as_deref(), None, &session, None).is_err());
    session.account = account;
    let reservation = take(&mut s, receipt.as_deref(), None, &session, None)
        .unwrap()
        .unwrap();
    assert!(take(&mut s, receipt.as_deref(), None, &session, None).is_err());
    drop(reservation);
    assert!(s.worker_slots.pools.snapshot().is_empty());
}
#[test]
fn stop_first_failover_skips_cooling_pool_and_records_owed_wake_when_all_cooling() {
    let (home, ledger, task) = fixture("quota");
    verified(&home, &task.place, Agent::Codex);
    let role = crate::roles::Roles::open(&home).preview("Builder").unwrap();
    let core = Mutex::new(Sessions::open(&home).unwrap());
    let at = crate::queue::now_ms() + 60000;
    let answer = explain(&core, &home, &task, "Builder", None).unwrap();
    let pool = PoolId(answer["winner"]["pool"].as_str().unwrap().into());
    {
        let mut s = core.lock().unwrap();
        assert!(
            super::super::failover::stop_prior_seat_for_test(&mut s, "missing", false).is_err()
        );
        s.worker_slots.cooldowns.block(pool, at);
    }
    assert!(plan(&core, &home, request(&task, &role, "retry")).is_err());
    assert!(
        core.lock()
            .unwrap()
            .worker_slots
            .pools
            .snapshot()
            .is_empty()
    );
    assert_eq!(ledger.owed_wakes().unwrap()[0].at, at);
    assert_eq!(
        ledger.list().unwrap()[0].wait.as_ref().unwrap().on,
        crate::ledger::WaitOn::Until(at)
    );
    assert_eq!(
        cooldown::retry_at_ms("API Error: 429 Too Many Requests", None, 100),
        Some(60100)
    );
    assert_eq!(cooldown::retry_at_ms("HTTP 429", Some(400), 100), Some(400));
    assert_eq!(cooldown::retry_at_ms("try line 429", None, 100), None);
    let mut store = cooldown::Cooldowns::default();
    store.block(PoolId("codex:own".into()), 300);
    store.block(PoolId("claude:own".into()), 200);
    let retry = store.active(100).iter().map(|c| c.until_ms).min().unwrap();
    assert_eq!(retry, 200);
    wait_quota(&ledger, &task, "lead", retry).unwrap();
    let reopened = Ledger::open(&home);
    assert_eq!(
        reopened.list().unwrap()[0].wait.as_ref().unwrap().on,
        crate::ledger::WaitOn::Until(200)
    );
    assert_eq!(reopened.owed_wakes().unwrap()[0].at, 200);
    assert_eq!(store.active(200).len(), 1);
}

pub(crate) fn verified(home: &Path, project: &Path, agent: Agent) {
    let id = crate::store::new_id().unwrap();
    let name = accounts::agent_name(agent);
    let folder = accounts::real_folder(home, agent, &id, true).unwrap();
    std::fs::write(
        home.join("accounts.toml"),
        format!("version = 1\n[[accounts]]\nagent = \"{name}\"\nid = \"{id}\"\nlabel = \"plan\"\n"),
    )
    .unwrap();
    match agent {
        Agent::Claude => std::fs::write(
            folder.join(".claude.json"),
            json!({"projects":{(project.display().to_string()):{"hasTrustDialogAccepted":true}}})
                .to_string(),
        )
        .unwrap(),
        Agent::Codex => std::fs::write(
            folder.join("config.toml"),
            format!(
                "[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
                project.display()
            ),
        )
        .unwrap(),
    }
    std::fs::write(
        home.join("settings.json"),
        json!({"features":{(format!("accounts.default.{name}")):&id}}).to_string(),
    )
    .unwrap();
    billing::record(agent, id, SignedIn::Yes, billing::SignIn::Subscription);
}
