use super::*;
use crate::{machines::policy::When, probe::MemoryLevel::*};

fn rule(condition: &str, heavy_jobs: u32) -> When {
    let mut rule = When {
        r#if: condition.into(),
        ..Default::default()
    };
    rule.set.heavy_jobs = Some(heavy_jobs);
    rule
}
fn on(power: &str) -> SystemHealth {
    SystemHealth {
        power: Some(health::PowerHealth {
            source: power.into(),
            pct: None,
            low_power: None,
        }),
        ..Default::default()
    }
}
fn ask(event: &str) -> Request {
    Request::Session(SessionReq::Hook {
        id: "s1".into(),
        event: event.into(),
        payload: serde_json::Value::Null,
    })
}

/// 12 cores: two slots by themselves.
#[test]
fn the_number_and_what_set_it() {
    let own = |heavy_jobs, when| MachinePolicy {
        heavy_jobs,
        when,
        ..Default::default()
    };
    let battery = Some(vec![rule("on_battery", 1)]);
    let wide = Some(vec![rule("on_battery", 9)]);
    for (policy, power, memory, expected) in [
        (own(None, None), "battery", Normal, (2, "automatic")),
        (own(None, None), "ac", Unknown, (2, "automatic")),
        (own(None, None), "ac", Warn, (1, "memory")),
        (own(Some(1), None), "ac", Normal, (1, "owner")),
        (own(Some(6), None), "ac", Normal, (6, "owner")),
        (own(Some(6), None), "ac", Warn, (1, "memory")),
        (own(Some(6), None), "ac", Critical, (1, "memory")),
        (own(Some(1), None), "ac", Critical, (1, "owner")),
        (
            own(None, battery.clone()),
            "battery",
            Normal,
            (1, "condition"),
        ),
        (own(None, battery.clone()), "ac", Normal, (2, "automatic")),
        (own(Some(6), battery), "ac", Normal, (6, "owner")),
        (own(None, wide), "battery", Normal, (2, "automatic")),
    ] {
        assert_eq!(
            limit(&policy, &on(power), 12, memory),
            expected,
            "{policy:?} on {power}, memory {memory:?}"
        );
    }
}

/// The readings are taken only for a rule that needs them and serve the asks that follow; settings that cannot be read
/// leave the automatic number.
#[test]
fn an_ask_measures_only_for_a_rule_and_not_each_time() {
    let home = std::env::temp_dir().join(format!("ns-heavy-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let taken = || LAST.lock().unwrap().get(&home).map(|(at, _)| *at);
    let automatic = slots(&home);

    before_ask(&home, &ask("MacWait"));
    assert_eq!(taken(), None, "no rule needs a reading");

    let mut file = policy::MetaFileV2::new();
    file.this_machine.heavy_jobs = Some(3);
    file.this_machine.disk_low_gb = Some(u32::MAX);
    file.this_machine.when = Some(vec![rule("disk_low", 2)]);
    policy::save_v2(&home, &file).unwrap();
    before_ask(&home, &ask("MacDone"));
    assert_eq!(taken(), None, "only a call that asks for a slot");
    assert_eq!(slots(&home), 3, "a missing reading is no condition");
    before_ask(&home, &ask("MacWait"));
    let first = taken().expect("a rule needs the readings");
    assert_eq!(slots(&home), 2);
    before_ask(&home, &ask("MacWait"));
    assert_eq!(taken(), Some(first), "measured again at once");
    if let Some(old) = Instant::now().checked_sub(FRESH) {
        LAST.lock().unwrap().get_mut(&home).unwrap().0 = old;
        before_ask(&home, &ask("MacWait"));
        assert_ne!(taken(), Some(old), "an old reading stayed");
    }

    std::fs::write(policy::path_v2(&home), "{").unwrap();
    assert_eq!(slots(&home), automatic);
    std::fs::remove_dir_all(home).unwrap();
}
