//! Plans whose records carry a weekly window and no 5-hour one. Each test starts from what the agent itself writes, so
//! it holds whatever way the core keeps "this plan has no such window".
use super::*;

/// 60% of the week is left and it resets in 48 hours; no 5-hour window is in the record.
const WEEKLY_USED: f64 = 40.0;
const WEEKLY_AHEAD: i64 = 48 * 3600;

/// A home with one signed-in plan of `agent`, whose newest record was written just now.
fn weekly_only(name: &str, agent: Agent) -> (std::path::PathBuf, Task, PoolId) {
    let (home, _ledger, task) = fixture(name);
    verified(&home, &task.place, agent);
    let accounts = accounts::registered(&home).unwrap();
    let id = accounts.into_iter().find(|(a, _)| *a == agent).unwrap().1;
    let folder = accounts::real_folder(&home, agent, &id, false).unwrap();
    let now = (crate::queue::now_ms() / 1000) as i64;
    let resets_at = now + WEEKLY_AHEAD;
    match agent {
        Agent::Claude => {
            let limits =
                json!({"seven_day": {"used_percentage": WEEKLY_USED, "resets_at": resets_at}});
            assert!(crate::usage::observe_status(
                &home,
                Some(&folder),
                &limits,
                now
            ));
        }
        Agent::Codex => {
            let (y, m, d) = crate::usage::civil_from_days(now.div_euclid(86_400));
            let s = now.rem_euclid(86_400);
            let (hh, mm, ss) = (s / 3600, s / 60 % 60, s % 60);
            let record = json!({
                "timestamp": format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z"),
                "type": "event_msg",
                "payload": {"type": "token_count", "rate_limits": {
                    "primary": {"used_percent": WEEKLY_USED, "window_minutes": 10_080, "resets_at": resets_at},
                    "secondary": null
                }}
            });
            let day = folder.join(format!("sessions/{y:04}/{m:02}/{d:02}"));
            std::fs::create_dir_all(&day).unwrap();
            std::fs::write(day.join("rollout-a.jsonl"), format!("{record}\n")).unwrap();
        }
    }
    (home, task, billing::pool_id(agent, &id))
}

/// The choice while `running` other seats spend the same plan.
fn choice(name: &str, agent: Agent, running: u32) -> (PoolId, Value) {
    let (home, task, pool) = weekly_only(name, agent);
    let core = Mutex::new(Sessions::open(&home).unwrap());
    let _held: Vec<_> = (0..running)
        .map(|_| {
            let core = core.lock().unwrap();
            let pools = &core.worker_slots.pools;
            pools
                .reserve(&pool, fingerprint(&pool).as_deref(), u32::MAX)
                .unwrap()
        })
        .collect();
    let said = explain(&core, &home, &task, "Builder", None).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    (pool, said)
}

fn has_room(name: &str, agent: Agent) {
    for running in [0, 1, 3] {
        let (pool, said) = choice(&format!("{name}-{running}"), agent, running);
        assert_eq!(
            said["winner"]["pool"],
            pool.as_str(),
            "{running} running: {said}"
        );
    }
}

#[test]
fn claude_plan_with_only_a_weekly_limit_takes_more_than_one_seat() {
    has_room("weekly-claude", Agent::Claude);
}

#[test]
fn codex_plan_with_only_a_weekly_limit_takes_more_than_one_seat() {
    has_room("weekly-codex", Agent::Codex);
}

#[test]
fn plan_with_only_a_weekly_limit_is_used_before_the_week_resets() {
    for (name, agent) in [
        ("weekly-push-claude", Agent::Claude),
        ("weekly-push-codex", Agent::Codex),
    ] {
        let (home, task, pool) = weekly_only(name, agent);
        let core = Sessions::open(&home).unwrap();
        let now = crate::queue::now_ms();
        let mut rows = load_rows(&home).unwrap();
        let forecast = |rows: &[crate::usage::Row]| {
            let pools = supply(&core, &task.place, rows, now).pools;
            let now = (now / 1000) as i64;
            let all = pace::forecasts_for_pools(&Default::default(), &pools, now, 0, true, false);
            all.into_iter().find(|(id, _)| *id == pool).unwrap().1
        };
        let f = forecast(&rows);
        assert!(f.window_open && f.surplus >= pace::EXPIRING_SURPLUS_MIN);
        assert!(f.expiring_push, "{name}: {f:?}");
        // The agent printed "limit reached": the account takes no work now, whatever its numbers say.
        for row in &mut rows {
            row.limit_resets = Some("11pm".into());
        }
        assert!(!forecast(&rows).expiring_push, "{name}: limit reached");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
