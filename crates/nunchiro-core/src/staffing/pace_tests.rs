use super::*;
use nunchiro_vocab::Billing;

fn make_week(start: i64, known_hours: f64, mon_thu_per_bucket: f64) -> WeekRecord {
    let mut w = WeekRecord::new(start);
    w.known_hours = known_hours;
    // Mon..Thu = days 0..4 (buckets 0..16), Fri..Sun = days 4..7 (buckets 16..28) idle.
    for b in 0..16 {
        w.buckets[b].record(BurnOrigin::Organic, mon_thu_per_bucket);
    }
    w
}

#[test]
fn pace_cold_start_uses_linear_even_baseline_below_three_valid_weeks() {
    let mut hist = PoolPaceHistory::default();
    hist.push_week(make_week(1, 168.0, 4.0));
    hist.push_week(make_week(2, 168.0, 4.0));
    // A 3rd week with < 80% coverage (100h < 134.4h) is ignored.
    hist.push_week(make_week(3, 100.0, 4.0));

    let f = forecast(
        &hist,
        PaceInput {
            current_bucket: 16, // Fri 00:00
            hours_left: 72.0,
            rem_7d: 55.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert_eq!(f.valid_weeks, 2);
    assert!((f.weight - 0.0).abs() < 1e-9);
    let even = (72.0 / 168.0) * 100.0;
    assert!((f.even - even).abs() < 1e-6);
    assert!((f.need - even).abs() < 1e-6);
    assert!((f.surplus - (55.0 - even)).abs() < 1e-6);
    assert!(f.window_open);
    assert!(f.expiring_push);
}

#[test]
fn pace_dirichlet_blending_p80_asymmetric_floor_and_regime_shift() {
    let mut hist = PoolPaceHistory::default();
    // 8 valid weeks: Mon-Thu user, Fri-Sun completely idle (0 organic burn).
    for i in 0..8 {
        hist.push_week(make_week(i, 168.0, 5.0)); // 80 pts Mon-Thu, 0 Fri-Sun
    }
    assert_eq!(hist.valid_weeks().len(), 8);

    // At Fri 00:00 (bucket 16), 72h left: even = 42.857%, replay_p80 = 0%, live_run_rate = 0%.
    // Blended = (1 - 8/12) * 42.857 + 0 = 14.286, which is < even - 25 = 17.857 -> clamped to even - 25!
    let f = forecast(
        &hist,
        PaceInput {
            current_bucket: 16,
            hours_left: 72.0,
            rem_7d: 40.0,
            rem_5h: 60.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert_eq!(f.valid_weeks, 8);
    assert!((f.weight - (8.0 / 12.0)).abs() < 1e-6);
    assert!((f.replay_p80 - 0.0).abs() < 1e-6);
    let even = (72.0 / 168.0) * 100.0;
    assert!((f.need - (even - 25.0)).abs() < 1e-6);
    assert!((f.active_hours_left - 0.0).abs() < 1e-6);

    // Adaptive window opens early (at 108h left <= 120h) when active_hours_left <= 24h!
    // Thu 12:00 (bucket 14) -> buckets 14, 15 are active (12h <= 24h), buckets 16..27 idle; 84h left.
    let early = forecast(
        &hist,
        PaceInput {
            current_bucket: 14,
            hours_left: 84.0,
            rem_7d: 60.0,
            rem_5h: 60.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!((early.active_hours_left - 12.0).abs() < 1e-6);
    assert!(early.window_open);
    assert!(early.expiring_push);

    // Intra-cycle regime shift (vacation -> sprint): heavy used_7d early raises live_run_rate & need!
    // Mon 12:00 (bucket 2): 14 of 16 active buckets remain -> rem_demand_share = 14/16 = 0.875.
    // used_7d = 40.0 -> live_run_rate = 0.875 * (40.0 / max(0.15, 0.125)) = 0.875 * (40/0.15) = 233.33!
    let sprint = forecast(
        &hist,
        PaceInput {
            current_bucket: 2,
            hours_left: 156.0,
            rem_7d: 60.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(sprint.live_run_rate > sprint.replay_p80);
    assert!(sprint.need > sprint.even);
    assert!(sprint.surplus < 0.0);
    assert!(!sprint.expiring_push);
}

#[test]
fn pace_post_cycle_self_correction_and_plan_change_reset() {
    let mut hist = PoolPaceHistory {
        plan_tag: Some("pro-20".into()),
        ..Default::default()
    };
    for i in 0..5 {
        hist.push_week(make_week(i, 168.0, 4.0));
    }
    // Actual organic burn exceeded predicted need by > 15 pts -> fallback next cycle forces w = 0.
    hist.evaluate_cycle_end(20.0, 36.0);
    assert!(hist.fallback_next_cycle);
    let fb = forecast(
        &hist,
        PaceInput {
            current_bucket: 16,
            hours_left: 72.0,
            rem_7d: 50.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!((fb.weight - 0.0).abs() < 1e-9);
    assert!(fb.fallback_active);
    assert!((fb.need - fb.even).abs() < 1e-6);

    // Next cycle within 15 pts clears fallback.
    hist.evaluate_cycle_end(20.0, 30.0);
    assert!(!hist.fallback_next_cycle);

    // Plan tier change resets learned weeks cleanly.
    hist.check_plan_tag(Some("max-100"));
    assert!(hist.weeks.is_empty());
    assert_eq!(hist.plan_tag.as_deref(), Some("max-100"));
}

#[test]
fn pace_feedback_loop_isolation_subtracts_surplus_boost_only() {
    let mut b = BucketBurn::default();
    // External standalone CLI usage counts conservatively as Organic.
    b.record_observed_total(6.0);
    b.record(BurnOrigin::Organic, 4.0);
    // SurplusBoost is isolated and never inflates organic demand.
    b.record(BurnOrigin::SurplusBoost, 12.0);
    assert!((b.organic_pts() - 10.0).abs() < 1e-9);

    // Subtracting a boost attribution from an observed total also isolates cleanly and never goes negative.
    let mut b2 = BucketBurn::default();
    b2.record_observed_total(15.0);
    b2.record_boost_attribution(9.0);
    assert!((b2.organic_pts() - 6.0).abs() < 1e-9);
    b2.record_boost_attribution(20.0);
    assert!((b2.organic_pts() - 0.0).abs() < 1e-9);
}

#[test]
fn pace_static_hard_invariants_billing_plan_only_and_floors() {
    let mut hist = PoolPaceHistory::default();
    for i in 0..6 {
        hist.push_week(make_week(i, 168.0, 4.0));
    }

    // Metered or Unknown billing NEVER gets expiring push ($0 metered spend).
    for billing in [Billing::Metered, Billing::Unknown] {
        let f = forecast(
            &hist,
            PaceInput {
                current_bucket: 16,
                hours_left: 48.0,
                rem_7d: 90.0,
                rem_5h: 90.0,
                billing,
                is_supervisor: false,
                learning_enabled: true,
            },
        );
        assert!(!f.verified_plan);
        assert!(!f.expiring_push);
    }

    // rem_5h < 20 blocks expiring push even with huge weekly surplus.
    let low_5h = forecast(
        &hist,
        PaceInput {
            current_bucket: 16,
            hours_left: 24.0,
            rem_7d: 80.0,
            rem_5h: 19.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(!low_5h.expiring_push);

    // 10% weekly reserve floor (3% for supervisor).
    let at_floor = forecast(
        &hist,
        PaceInput {
            current_bucket: 26,
            hours_left: 12.0,
            rem_7d: 10.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!((at_floor.reserve_floor - 10.0).abs() < 1e-9);
    assert!(at_floor.reserve_only);
    assert!(!at_floor.expiring_push);

    let sup = forecast(
        &hist,
        PaceInput {
            current_bucket: 26,
            hours_left: 12.0,
            rem_7d: 5.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: true,
            learning_enabled: true,
        },
    );
    assert!((sup.reserve_floor - 3.0).abs() < 1e-9);
    assert!(!sup.reserve_only);
}

#[test]
fn pace_spread_threshold_bounds_and_hysteresis() {
    let mut hist = PoolPaceHistory::default();
    // Fewer than 20 observed seats -> default 15, return 7.
    for _ in 0..19 {
        hist.record_seat_burn(2.0);
    }
    assert_eq!(hist.spread_threshold(), 15);
    assert_eq!(hist.return_threshold(), 7);

    // 20 seats with median 2.0 -> 2*2 = 4 -> clamped to min 10, return 5.
    hist.record_seat_burn(2.0);
    assert_eq!(hist.spread_threshold(), 10);
    assert_eq!(hist.return_threshold(), 5);

    // 20 seats with median 20.0 -> 2*20 = 40 -> clamped to max 25, return 12.
    let mut noisy = PoolPaceHistory::default();
    for _ in 0..20 {
        noisy.record_seat_burn(20.0);
    }
    assert_eq!(noisy.spread_threshold(), 25);
    assert_eq!(noisy.return_threshold(), 12);

    // Shift and return hysteresis.
    let p1 = forecast(
        &PoolPaceHistory::default(),
        PaceInput {
            current_bucket: 4,
            hours_left: 100.0,
            rem_7d: 55.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    let p2_far = forecast(
        &PoolPaceHistory::default(),
        PaceInput {
            current_bucket: 4,
            hours_left: 100.0,
            rem_7d: 75.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    let p2_close = forecast(
        &PoolPaceHistory::default(),
        PaceInput {
            current_bucket: 4,
            hours_left: 100.0,
            rem_7d: 60.0,
            rem_5h: 80.0,
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(should_shift_pool(&p1, &p2_far, 15));
    assert!(!should_shift_pool(&p1, &p2_close, 15));
    // Hysteresis: return_threshold = 7 -> delta 5 returns, delta 20 does not.
    assert!(should_return_to_primary(&p1, &p2_close, 7));
    assert!(!should_return_to_primary(&p1, &p2_far, 7));
}
