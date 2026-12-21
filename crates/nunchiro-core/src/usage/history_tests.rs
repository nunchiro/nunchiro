use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ns-history-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

#[test]
fn usage_history_round_trip_mode_0600_and_forget() {
    let home = temp_home("round-trip");
    let updated = record_sample(
        &home,
        "claude:own",
        1_790_000_000,
        4,
        BurnOrigin::Organic,
        5.5,
        140.0,
        Some("pro"),
        true,
    )
    .unwrap();
    assert_eq!(updated.pools["claude:own"].weeks.len(), 1);

    let file = path(&home);
    let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let loaded = load(&home);
    assert_eq!(loaded.pools["claude:own"].weeks.len(), 1);
    assert!((loaded.pools["claude:own"].weeks[0].buckets[4].organic_pts() - 5.5).abs() < 1e-9);

    forget(&home).unwrap();
    assert!(!file.exists());
    assert!(load(&home).pools.is_empty());
    // Idempotent when already missing.
    forget(&home).unwrap();
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn usage_history_corrupt_or_oversized_falls_back_cleanly() {
    let home = temp_home("corrupt");
    let file = path(&home);
    fs::write(&file, b"{not valid json").unwrap();
    assert!(load(&home).pools.is_empty());

    // Oversized file (> 512 KiB) falls back cleanly.
    fs::write(&file, vec![b' '; 600 * 1024]).unwrap();
    assert!(load(&home).pools.is_empty());

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn observe_pools_respects_enabled_in_progress_vs_completed_week_and_seat_burn() {
    use crate::accounts::{SignedIn, billing::Overage};
    use crate::usage::pools::WindowFacts;
    use nunchiro_vocab::{Harness, PoolId};

    let home = temp_home("observe-lifecycle");
    let make_pool = |left: u8, resets_at: i64, seen_at: i64| PoolFacts {
        folder_trusted: true,
        id: PoolId("claude:own".into()),
        harnesses: vec![Harness("claude".into())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![
            WindowFacts {
                key: "session".into(),
                left_pct: Some(80),
                resets_at: Some(seen_at + 3600),
                seen_at: Some(seen_at),
                freshness: Freshness::Fresh,
            },
            WindowFacts {
                key: "weekly".into(),
                left_pct: Some(left),
                resets_at: Some(resets_at),
                seen_at: Some(seen_at),
                freshness: Freshness::Fresh,
            },
        ],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    };

    let t0 = 1_800_000_000i64;
    let reset1 = t0 + 7 * 86_400;
    let flight1 = InFlight::from_seats([(&PoolId("claude:own".into()), None)]);

    // Disabled: never writes usage-history.json.
    observe_pools(&home, &[make_pool(95, reset1, t0)], &flight1, t0, 0, false);
    assert!(!path(&home).exists());
    record_sample(
        &home,
        "claude:own",
        t0,
        0,
        BurnOrigin::Organic,
        5.0,
        140.0,
        None,
        false,
    )
    .unwrap();
    record_seat_burn(&home, "claude:own", 4.0, false).unwrap();
    evaluate_cycle_end(&home, "claude:own", 20.0, 50.0, false).unwrap();
    assert!(!path(&home).exists());

    // Enabled: observe every 6h across 6 days (144h >= 80% of 168h) within week 1 -> STILL in-progress, NOT valid yet!
    let mut mid = observe_pools(&home, &[make_pool(95, reset1, t0)], &flight1, t0, 0, true);
    for step in 1..=24 {
        let ts = t0 + step * 6 * 3600;
        let left = 95u8.saturating_sub(step as u8);
        mid = observe_pools(&home, &[make_pool(left, reset1, ts)], &flight1, ts, 0, true);
    }
    assert!(path(&home).exists());
    let ph = &mid.pools["claude:own"];
    assert_eq!(ph.weeks.len(), 1);
    assert!(!ph.weeks[0].completed);
    assert!(
        ph.valid_weeks().is_empty(),
        "in-progress week with 144h known must NOT be counted as valid yet"
    );
    assert!(
        !ph.seat_burns.is_empty(),
        "seat burn deltas must be recorded"
    );

    // Weekly reset advances into week 2 -> week 1 completes with 144h >= 134.4h and becomes valid!
    let t3 = reset1 + 3600;
    let reset2 = reset1 + 7 * 86_400;
    let after_reset = observe_pools(&home, &[make_pool(98, reset2, t3)], &flight1, t3, 0, true);
    let ph2 = &after_reset.pools["claude:own"];
    assert_eq!(ph2.valid_weeks().len(), 1);
    assert!(ph2.valid_weeks()[0].completed);
    assert!(ph2.valid_weeks()[0].known_hours >= 144.0);

    // Forget wipes file cleanly.
    forget(&home).unwrap();
    assert!(!path(&home).exists());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn observe_pools_records_ordinary_usage_as_organic_even_during_expiring_window() {
    use crate::accounts::{SignedIn, billing::Overage};
    use crate::usage::pools::WindowFacts;
    use nunchiro_vocab::{Harness, PoolId};

    let home = temp_home("observe-organic");
    let make_pool = |left: u8, resets_at: i64, seen_at: i64| PoolFacts {
        folder_trusted: true,
        id: PoolId("claude:own".into()),
        harnesses: vec![Harness("claude".into())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![
            WindowFacts {
                key: "session".into(),
                left_pct: Some(80),
                resets_at: Some(seen_at + 3600),
                seen_at: Some(seen_at),
                freshness: Freshness::Fresh,
            },
            WindowFacts {
                key: "weekly".into(),
                left_pct: Some(left),
                resets_at: Some(resets_at),
                seen_at: Some(seen_at),
                freshness: Freshness::Fresh,
            },
        ],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    };

    let t0 = 1_800_000_000i64;
    let resets_at = t0 + 48 * 3600;
    let flight = InFlight::from_seats([(&PoolId("claude:own".into()), None)]);

    observe_pools(&home, &[make_pool(70, resets_at, t0)], &flight, t0, 0, true);
    let t1 = t0 + 3600;
    let hist = observe_pools(&home, &[make_pool(65, resets_at, t1)], &flight, t1, 0, true);

    let week = &hist.pools["claude:own"].weeks[0];
    let boost_burn: f64 = week.buckets.iter().map(|b| b.boost_pts).sum();
    let organic_burn: f64 = week.buckets.iter().map(|b| b.organic_pts()).sum();
    assert!(
        (boost_burn - 0.0).abs() < 1e-9,
        "ordinary observed usage must not be misclassified as SurplusBoost (boost_burn={boost_burn})"
    );
    assert!(
        (organic_burn - 5.0).abs() < 1e-9,
        "all 5.0 points must be recorded as Organic demand (organic_burn={organic_burn})"
    );

    let _ = fs::remove_dir_all(&home);
}
