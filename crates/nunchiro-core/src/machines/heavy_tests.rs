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
fn scratch() -> PathBuf {
    let home = std::env::temp_dir().join(format!("ns-heavy-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    home
}
/// When the last readings were taken, once no refresh runs.
fn settled(home: &Path) -> Option<Instant> {
    let began = Instant::now();
    loop {
        let all = READINGS.lock().unwrap();
        let readings = &all[home];
        if !readings.refreshing {
            return readings.last.as_ref().map(|(at, _)| *at);
        }
        drop(all);
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "the refresh does not end"
        );
        thread::sleep(Duration::from_millis(5));
    }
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

/// The readings are taken only for a rule that needs them, beside the ask, and serve the asks that follow; settings
/// that cannot be read leave the automatic number.
#[test]
fn an_ask_measures_only_for_a_rule_and_not_each_time() {
    let home = scratch();
    let automatic = slots(&home);
    let mut file = policy::MetaFileV2::new();
    file.this_machine.heavy_jobs = Some(3);
    file.this_machine.disk_low_gb = Some(u32::MAX);
    file.this_machine.when = Some(vec![rule("memory_tight", 2)]);
    policy::save_v2(&home, &file).unwrap();
    assert_eq!(slots(&home), 3);
    assert!(
        !READINGS.lock().unwrap().contains_key(&home),
        "no rule needs a reading"
    );

    file.this_machine.when = Some(vec![rule("disk_low", 2)]);
    policy::save_v2(&home, &file).unwrap();
    assert_eq!(slots(&home), 3, "a missing reading is no condition");
    let first = settled(&home).expect("a rule needs the readings");
    assert_eq!(slots(&home), 2);
    assert_eq!(settled(&home), Some(first), "measured again at once");
    if let Some(old) = Instant::now().checked_sub(FRESH) {
        let mut all = READINGS.lock().unwrap();
        all.get_mut(&home).unwrap().last.as_mut().unwrap().0 = old;
        drop(all);
        assert_eq!(slots(&home), 2, "the last readings serve until new ones");
        assert_ne!(settled(&home), Some(old), "an old reading stayed");
    }

    std::fs::write(policy::path_v2(&home), "{").unwrap();
    assert_eq!(slots(&home), automatic);
    std::fs::remove_dir_all(home).unwrap();
}

/// A reading that never answers, as from a stuck disk, holds one thread: no ask waits and none starts another.
#[test]
fn a_stuck_reading_holds_one_thread_and_no_ask() {
    let home = scratch();
    let (free, stuck) = std::sync::mpsc::channel::<()>();
    let (tell, began) = std::sync::mpsc::channel();
    refresh(&home, move |_| {
        tell.send(Instant::now()).unwrap();
        let _ = stuck.recv();
        on("battery")
    });
    let began = began.recv().unwrap();
    for _ in 0..50 {
        refresh(&home, |_| panic!("a second refresh beside the stuck one"));
    }
    assert!(READINGS.lock().unwrap()[&home].last.is_none());
    free.send(()).unwrap();
    let taken = settled(&home).expect("the reading ended");
    assert!(taken <= began, "as old as its start, not its end");
    // One that fails does not end the refreshes for good.
    READINGS.lock().unwrap().get_mut(&home).unwrap().last = None;
    refresh(&home, |_| panic!("a reading that fails (expected)"));
    assert_eq!(settled(&home), None);
    refresh(&home, |_| on("ac"));
    assert!(settled(&home).is_some());
    std::fs::remove_dir_all(home).unwrap();
}
