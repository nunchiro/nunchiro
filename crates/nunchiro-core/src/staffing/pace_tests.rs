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
            rem_5h: Some(80.0),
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
            rem_5h: Some(60.0),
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
            rem_5h: Some(60.0),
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
            rem_5h: Some(80.0),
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
            rem_5h: Some(80.0),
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
                rem_5h: Some(90.0),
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
            rem_5h: Some(19.0),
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
            rem_5h: Some(80.0),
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
            rem_5h: Some(80.0),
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
            rem_5h: Some(80.0),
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
            rem_5h: Some(80.0),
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
            rem_5h: Some(80.0),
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

#[test]
fn pace_learning_disabled_or_fallback_bypasses_all_learned_history() {
    let mut hist = PoolPaceHistory::default();
    // 3 valid weeks where Mon-Tue (buckets 0..8) are active and Wed-Sun (buckets 8..28) are idle.
    for i in 0..3 {
        let mut w = WeekRecord::new(i);
        w.known_hours = 168.0;
        for b in 0..8 {
            w.buckets[b].record(BurnOrigin::Organic, 8.0);
        }
        hist.push_week(w);
    }
    // 20 low seat burns would adapt spread_threshold from 15 down to 10 when learning is active.
    for _ in 0..20 {
        hist.record_seat_burn(2.0);
    }
    assert_eq!(hist.spread_threshold(), 10);

    // With learning enabled and no fallback, hours_left = 100 (> 72) opens adaptive window (active_hours_left = 0).
    let learned = forecast(
        &hist,
        PaceInput {
            current_bucket: 11,
            hours_left: 100.0,
            rem_7d: 80.0,
            rem_5h: Some(80.0),
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(learned.window_open);
    assert!(learned.expiring_push);
    assert_eq!(learned.spread_threshold, 10);

    // learning_enabled = false MUST bypass ALL learned history: no adaptive window, static spread 15.
    let disabled = forecast(
        &hist,
        PaceInput {
            current_bucket: 11,
            hours_left: 100.0,
            rem_7d: 80.0,
            rem_5h: Some(80.0),
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: false,
        },
    );
    assert!(!disabled.window_open);
    assert!(!disabled.expiring_push);
    assert_eq!(disabled.spread_threshold, DEFAULT_SPREAD_THRESHOLD);

    // fallback_next_cycle = true MUST also bypass ALL learned history: no adaptive window, static spread 15.
    hist.fallback_next_cycle = true;
    let fallback = forecast(
        &hist,
        PaceInput {
            current_bucket: 11,
            hours_left: 100.0,
            rem_7d: 80.0,
            rem_5h: Some(80.0),
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(!fallback.window_open);
    assert!(!fallback.expiring_push);
    assert_eq!(fallback.spread_threshold, DEFAULT_SPREAD_THRESHOLD);
}

#[test]
fn pace_unknown_5h_session_window_never_triggers_expiring_push() {
    use crate::accounts::{SignedIn, billing::Overage};
    use crate::usage::pools::WindowFacts;
    use nunchiro_vocab::Harness;

    let now = 1_800_000_000i64;
    let pool = PoolFacts {
        folder_trusted: true,
        id: PoolId("claude:own".into()),
        harnesses: vec![Harness("claude".into())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![
            WindowFacts {
                key: "session".into(),
                left_pct: None,
                resets_at: None,
                seen_at: None,
                freshness: Freshness::Unknown,
            },
            WindowFacts {
                key: "weekly".into(),
                left_pct: Some(60),
                resets_at: Some(now + 48 * 3600),
                seen_at: Some(now - 60),
                freshness: Freshness::Fresh,
            },
        ],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    };
    let list = forecasts_for_pools(&BTreeMap::new(), &[pool], now, 0, true, false);
    assert_eq!(list.len(), 1);
    assert!(
        !list[0].1.expiring_push,
        "unknown 5h session window must never trigger expiring_push"
    );
}

#[test]
fn pace_supervisor_seat_uses_3_percent_reserve_floor_vs_10_percent_worker() {
    use crate::accounts::{SignedIn, billing::Overage};
    use crate::staffing::facts::RoleFacts;
    use crate::usage::pools::WindowFacts;
    use nunchiro_vocab::Harness;

    let now = 1_800_000_000i64;
    let pool = PoolFacts {
        folder_trusted: true,
        id: PoolId("claude:own".into()),
        harnesses: vec![Harness("claude".into())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![
            WindowFacts {
                key: "session".into(),
                left_pct: Some(80),
                resets_at: Some(now + 3600),
                seen_at: Some(now - 60),
                freshness: Freshness::Fresh,
            },
            WindowFacts {
                key: "weekly".into(),
                left_pct: Some(5),
                resets_at: Some(now + 24 * 3600),
                seen_at: Some(now - 60),
                freshness: Freshness::Fresh,
            },
        ],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    };
    let worker = RoleFacts {
        name: "Builder".into(),
        writes: true,
        verdict: false,
        coordinates: false,
        pinned: false,
        harness: Harness("claude".into()),
        model: None,
        effort: None,
        level: None,
        tags: vec![],
    };
    let supervisor = RoleFacts {
        name: "Lead".into(),
        coordinates: true,
        ..worker.clone()
    };
    let empty = PoolPaceHistory::default();
    let worker_f = forecast_pool(&empty, &pool, now, 0, true, worker.is_supervisor()).unwrap();
    let sup_f = forecast_pool(&empty, &pool, now, 0, true, supervisor.is_supervisor()).unwrap();
    assert!((worker_f.reserve_floor - WEEKLY_RESERVE_FLOOR).abs() < 1e-9);
    assert!(worker_f.reserve_only);
    assert!((sup_f.reserve_floor - SUPERVISOR_RESERVE_FLOOR).abs() < 1e-9);
    assert!(!sup_f.reserve_only);
}

#[test]
fn pace_sanitize_clamps_extreme_values_without_nan_or_inf() {
    let mut hist = PoolPaceHistory::default();
    for i in 0..4 {
        let mut w = WeekRecord::new(i);
        w.known_hours = 1e308;
        w.buckets[0] = BucketBurn {
            total_pts: 1e308,
            boost_pts: 1e308,
        };
        w.buckets[1] = BucketBurn {
            total_pts: 1e308,
            boost_pts: 0.0,
        };
        hist.push_week(w);
    }
    for _ in 0..20 {
        hist.record_seat_burn(1e308);
    }
    hist.sanitize_in_place();
    for w in &hist.weeks {
        assert!(w.known_hours <= WEEK_HOURS);
        for b in &w.buckets {
            assert!(b.total_pts.is_finite() && b.total_pts <= 100.0);
            assert!(b.boost_pts.is_finite() && b.boost_pts <= 100.0);
        }
    }
    assert!(hist.seat_burns.iter().all(|v| v.is_finite() && *v <= 100.0));
    let f = forecast(
        &hist,
        PaceInput {
            current_bucket: 0,
            hours_left: 72.0,
            rem_7d: 50.0,
            rem_5h: Some(80.0),
            billing: Billing::Plan,
            is_supervisor: false,
            learning_enabled: true,
        },
    );
    assert!(f.need.is_finite());
    assert!(f.surplus.is_finite());
    assert!(f.replay_p80.is_finite());
    assert!(f.live_run_rate.is_finite());
}

#[test]
fn observe_weekly_snapshot_caps_gap_credit_at_one_bucket_and_handles_i64_min() {
    let mut hist = PoolPaceHistory::default();
    let t0 = 1_800_000_000i64;
    let reset1 = t0 + 7 * 86_400;

    // Observe at t=0, pause for 6 days (144h), then observe before reset and advance reset.
    assert!(hist.observe_weekly_snapshot(t0, reset1, 90.0, 0, 1));
    let t1 = t0 + 6 * 86_400;
    assert!(hist.observe_weekly_snapshot(t1, reset1, 40.0, 0, 1));
    let week1_before_reset = hist
        .weeks
        .iter()
        .find(|w| w.week_start_secs == reset1 - WEEK_SECS)
        .expect("week 1 record before reset");
    assert!(
        week1_before_reset.known_hours < WEEK_HOURS * MIN_VALID_COVERAGE,
        "6-day gap must not credit known_hours (got {})",
        week1_before_reset.known_hours
    );
    let t2 = reset1 + 3600;
    let reset2 = reset1 + 7 * 86_400;
    assert!(hist.observe_weekly_snapshot(t2, reset2, 98.0, 0, 1));
    assert!(
        hist.valid_weeks().is_empty(),
        "week with 6-day unmonitored gap must not become valid"
    );

    // Extreme prev.seen_at = i64::MIN must not panic on subtraction.
    hist.last_obs = Some(LastObservation {
        seen_at: i64::MIN,
        resets_at: reset2,
        left_pct: 95.0,
        cycle_predicted_need: 10.0,
        in_flight: 1,
    });
    assert!(hist.observe_weekly_snapshot(t2 + 3600, reset2, 90.0, 0, 1));
}

#[test]
fn observe_weekly_snapshot_does_not_dump_unobserved_post_reset_burn_into_one_bucket() {
    let mut h = PoolPaceHistory::default();
    let t0 = 1_800_000_000i64;
    let reset1 = t0 + 24 * 3600;
    let reset2 = reset1 + 7 * 86_400;
    // Observe 24h before reset1.
    assert!(h.observe_weekly_snapshot(t0, reset1, 80.0, 0, 0));
    // Disable learning for 48h across reset1, resuming 24h into the new week with 60% left.
    assert!(h.observe_weekly_snapshot(reset1 + 24 * 3600, reset2, 60.0, 0, 0));
    let new_week = h
        .weeks
        .iter()
        .find(|w| w.week_start_secs == reset2 - WEEK_SECS)
        .expect("new week created");
    assert_eq!(new_week.known_hours, 0.0);
    let total_organic: f64 = new_week.buckets.iter().map(|b| b.total_pts).sum();
    assert_eq!(
        total_organic, 0.0,
        "40 unobserved post-reset points must not be dumped into one bucket"
    );
}
