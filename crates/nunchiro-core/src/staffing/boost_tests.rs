use super::*;
use crate::staffing::boost::{BoostPlan, BoostTask, plan_boost};

fn surplus() -> World {
    let mut w = World::new();
    w.style = Style::QualityBoost;
    w.role.writes = true;
    w.role.verdict = false;
    w.task.writers.clear();
    w.pools.push(pool("acp:third", 80));
    w.pools[2].harnesses = vec![h("acp:third")];
    let mut third = harness("acp:third");
    third.declared_maker = Some("google".into());
    w.harnesses.push(third);
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    w
}

fn preview(w: &World, tag: &str, level: Level, stall_rounds: u32) -> BoostPlan {
    let ranked = w.choose().unwrap().ranked;
    plan_boost(
        w.style,
        BoostTask {
            tags: &[tag.to_string()],
            kind: None,
            level,
            stall_rounds,
        },
        &ranked,
        &ranked,
        &w.pools,
        &w.pace,
    )
}

fn standard(w: &World) -> BoostPlan {
    preview(w, "coding", Level::Standard, 0)
}

#[test]
fn only_verified_plan_pools_fund_boosts() {
    let w = surplus();
    assert!(matches!(standard(&w), BoostPlan::ExtraCrossReview { .. }));
    let ranked = w.choose().unwrap().ranked;
    for billing in [Billing::Metered, Billing::Unknown, Billing::Plan] {
        let mut pools = w.pools.clone();
        let mut seats = ranked.clone();
        for pool in &mut pools {
            pool.billing = billing;
            if billing == Billing::Plan {
                pool.id = p("openrouter:local");
            }
        }
        let mut forecasts = w.pace.clone();
        for (id, f) in &mut forecasts {
            f.surplus = 100.0;
            if billing == Billing::Plan {
                *id = p("openrouter:local");
            }
        }
        for seat in &mut seats {
            seat.billing = billing;
            if billing == Billing::Plan {
                seat.key.pool = p("openrouter:local");
            }
        }
        let task = BoostTask {
            tags: &[],
            kind: None,
            level: Level::Standard,
            stall_rounds: 0,
        };
        assert!(matches!(
            plan_boost(w.style, task, &seats, &seats, &pools, &forecasts),
            BoostPlan::None { .. }
        ));
    }
}

#[test]
fn thresholds_are_inclusive_and_missing_windows_fail_closed() {
    for (short, weekly, surplus, expiring, expected) in [
        (Some(35.0), 25.0, 20.0, false, true),
        (Some(34.9), 80.0, 70.0, true, false),
        (None, 80.0, 70.0, true, false),
        (Some(80.0), 24.9, 25.0, true, false),
        (Some(80.0), 80.0, 19.9, false, false),
        (Some(80.0), 80.0, 19.9, true, true),
    ] {
        let mut w = self::surplus();
        for (_, f) in &mut w.pace {
            f.rem_5h = short;
            f.rem_7d = weekly;
            f.surplus = surplus;
            f.expiring_push = expiring;
        }
        assert_eq!(
            matches!(standard(&w), BoostPlan::ExtraCrossReview { .. }),
            expected
        );
    }
    for flag in ["reserve", "low", "unverified"] {
        let mut w = surplus();
        for (_, f) in &mut w.pace {
            f.reserve_only = flag == "reserve";
            f.low_5h = flag == "low";
            f.verified_plan = flag != "unverified";
        }
        assert!(matches!(standard(&w), BoostPlan::None { .. }));
    }
}

#[test]
fn review_requires_a_known_other_maker_and_respects_cooldown() {
    let mut w = surplus();
    w.harnesses[2].declared_maker = None;
    let BoostPlan::ExtraCrossReview { reviewer } = standard(&w) else {
        panic!()
    };
    assert!(
        reviewer
            .maker
            .differs_from(&w.choose().unwrap().stamp.maker)
    );
    assert!(matches!(
        preview(&w, "coding", Level::Light, 0),
        BoostPlan::None { .. }
    ));
    w.cooldowns.push(Cooldown {
        pool: reviewer.key.pool,
        family: None,
        until_ms: NOW_MS + 1,
    });
    assert!(matches!(standard(&w), BoostPlan::None { .. }));
}

#[test]
fn deep_security_or_repeated_stalls_use_three_makers_or_degrade() {
    for (tag, level, rounds) in [
        ("architecture", Level::Deep, 0),
        ("Security", Level::Standard, 0),
        ("coding", Level::Standard, 2),
    ] {
        let mut w = surplus();
        w.asked.level = Some(level);
        let BoostPlan::JudgeCollapsedMoA {
            candidates: [a, b],
            judge,
        } = preview(&w, tag, level, rounds)
        else {
            panic!()
        };
        assert!(
            a.maker.differs_from(&b.maker)
                && judge.maker.differs_from(&a.maker)
                && judge.maker.differs_from(&b.maker)
        );
        w.harnesses[2].declared_maker = Some("openai".into());
        assert!(matches!(
            preview(&w, tag, level, rounds),
            BoostPlan::ExtraCrossReview { .. }
        ));
    }
}

#[test]
fn creative_drafts_are_blind_owner_choices_only() {
    for tag in ["writing", "visual-video", "creative", "ui-exploration"] {
        let mut w = surplus();
        let BoostPlan::ParallelDivergentDrafts {
            drafts: [a, b],
            blind_owner_pick: true,
        } = preview(&w, tag, Level::Deep, 0)
        else {
            panic!()
        };
        assert!(a.maker.differs_from(&b.maker));
        w.harnesses[2].declared_maker = None;
        w.pools.remove(1);
        assert!(matches!(
            preview(&w, tag, Level::Deep, 0),
            BoostPlan::None { .. }
        ));
    }
}

#[test]
fn boost_is_opt_in_and_preserves_balanced_ranking() {
    let mut w = surplus();
    let ranked = w.choose().unwrap().ranked;
    assert!(matches!(standard(&w), BoostPlan::ExtraCrossReview { .. }));
    for style in [
        Style::Balanced,
        Style::Save,
        Style::OnePlan,
        Style::AllPlans,
    ] {
        w.style = style;
        if style == Style::Balanced {
            assert_eq!(ranked, w.choose().unwrap().ranked);
        }
        assert!(matches!(standard(&w), BoostPlan::None { .. }));
        assert!(matches!(
            preview(&w, "writing", Level::Deep, 0),
            BoostPlan::None { .. }
        ));
    }
}

#[test]
fn stalled_writing_keeps_blind_owner_pick() {
    let w = surplus();
    assert!(matches!(
        preview(&w, "writing", Level::Standard, 2),
        BoostPlan::ParallelDivergentDrafts {
            blind_owner_pick: true,
            ..
        }
    ));
}

#[test]
fn local_surplus_cannot_fund_unknown_stale_or_demoted_reviewers() {
    let w = surplus();
    let ranked = w.choose().unwrap().ranked;
    let BoostPlan::ExtraCrossReview { reviewer } = standard(&w) else {
        panic!()
    };
    let eligible = ranked.iter().find(|c| c.key == reviewer.key).unwrap();
    let mut funded = Vec::new();
    for (freshness, demotions) in [
        (Freshness::Unknown, vec![]),
        (Freshness::Stale, vec![]),
        (Freshness::Fresh, vec!["low_headroom"]),
        (Freshness::Fresh, vec!["provider_unverified"]),
    ] {
        let mut candidate = eligible.clone();
        candidate.freshness = freshness;
        candidate.demoted_by = demotions;
        let task = BoostTask {
            tags: &[],
            kind: None,
            level: Level::Standard,
            stall_rounds: 0,
        };
        let reviewers = std::slice::from_ref(&candidate);
        let plan = plan_boost(w.style, task, &ranked, reviewers, &w.pools, &w.pace);
        if !matches!(plan, BoostPlan::None { .. }) {
            funded.push((freshness, candidate.demoted_by));
        }
    }
    assert!(funded.is_empty(), "unexpectedly funded {funded:?}");
}
