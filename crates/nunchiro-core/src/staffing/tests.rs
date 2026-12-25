use super::facts::{authority_of, overflow, reach_of, slot_authority, style};
use super::makers::{binds, level_of};
use super::*;
use crate::accounts::SignedIn;
use crate::accounts::billing::{AUTO_KEY, METERED_KEY, Overage};
use crate::machines::health::PoolAd;
use crate::machines::place::{Candidate, MachineRef};
use crate::team::Level;
use crate::usage::pools::WindowFacts;
use nunchiro_safety::authority::{Authority, Need, Web};
use nunchiro_vocab::{Billing, Freshness, Harness, Maker, PoolId};
use serde_json::json;

const NOW_MS: u64 = 1_800_000_000_000;
const NOW: i64 = 1_800_000_000;

fn h(word: &str) -> Harness {
    Harness(word.into())
}

fn p(word: &str) -> PoolId {
    PoolId(word.into())
}

fn window(key: &str, left: u8, freshness: Freshness) -> WindowFacts {
    WindowFacts {
        key: key.into(),
        left_pct: (freshness != Freshness::Unknown).then_some(left),
        resets_at: Some(NOW + 3600),
        seen_at: (freshness != Freshness::Unknown).then_some(NOW - 120),
        freshness,
    }
}

fn pool(id: &str, left: u8) -> PoolFacts {
    PoolFacts {
        folder_trusted: true,
        id: p(id),
        harnesses: vec![h(id.split(':').next().unwrap())],
        billing: Billing::Plan,
        signed_in: SignedIn::Yes,
        windows: vec![
            window("session", 100, Freshness::Fresh),
            window("weekly", left, Freshness::Fresh),
        ],
        fingerprint: None,
        auto: true,
        overage: Overage::Unknown,
    }
}

fn cell(model: Option<&str>, effort: Option<&str>, level: Level) -> ModelFacts {
    ModelFacts {
        model: model.map(str::to_string),
        effort: effort.map(str::to_string),
        level: Some(level),
    }
}

fn harness(word: &str) -> HarnessFacts {
    let models = match word {
        "claude" => vec![
            cell(Some("haiku"), None, Level::Light),
            cell(Some("sonnet"), None, Level::Standard),
            cell(Some("opus"), None, Level::Deep),
        ],
        _ => vec![
            cell(None, Some("low"), Level::Light),
            cell(None, Some("medium"), Level::Standard),
            cell(None, Some("high"), Level::Deep),
        ],
    };
    HarnessFacts {
        harness: h(word),
        models,
        folder_trusted: true,
        isolation_proved: false,
        declared_maker: None,
    }
}

fn machine(machine: MachineRef) -> Candidate {
    Candidate {
        machine,
        eligible: true,
        blocked_by: vec![],
        tier: 0,
        demoted_by: vec![],
        applied_conditions: vec![],
        free_share: 1.0,
        active: None,
        starting: None,
        owner_max: None,
        suggested: None,
        missing_needs: vec![],
    }
}

fn reviewer() -> RoleFacts {
    RoleFacts {
        name: "Reviewer".into(),
        writes: false,
        verdict: true,
        coordinates: false,
        pinned: false,
        harness: h("claude"),
        model: None,
        effort: None,
        level: None,
        tags: vec!["review".into()],
    }
}

/// A task a Claude builder wrote on, at the deep level.
fn built() -> TaskFacts {
    TaskFacts {
        writers: vec![Writer {
            session: "s-build".into(),
            bot: Some("ada".into()),
            maker: Maker("anthropic".into()),
            level: Some(Level::Deep),
        }],
    }
}

/// Everything one `choose` reads, owned, so a test changes one fact at a time.
struct World {
    role: RoleFacts,
    task: TaskFacts,
    place: PlaceFacts,
    asked: Asked,
    style: Style,
    pools: Vec<PoolFacts>,
    harnesses: Vec<HarnessFacts>,
    bots: Vec<BotFacts>,
    machines: Vec<Candidate>,
    ads: Vec<(MachineRef, Vec<PoolAd>)>,
    in_flight: InFlight,
    cooldowns: Vec<Cooldown>,
    overflow: Option<OverflowFacts>,
    pace: Vec<(PoolId, pace::PaceForecast)>,
    top: Authority,
    need: Need,
}

impl World {
    fn new() -> Self {
        Self {
            role: reviewer(),
            task: built(),
            place: PlaceFacts {
                cross_maker: true,
                different_maker: false,
                pin: Pin::default(),
                lead_pool: None,
            },
            asked: Asked::default(),
            style: Style::Balanced,
            pools: vec![pool("claude:own", 80), pool("codex:own", 60)],
            harnesses: vec![harness("claude"), harness("codex")],
            bots: vec![],
            machines: vec![machine(MachineRef::Local)],
            ads: vec![],
            in_flight: InFlight::default(),
            cooldowns: vec![],
            overflow: None,
            pace: vec![],
            top: Authority::top(),
            need: Need::default(),
        }
    }

    fn choose(&self) -> Result<RouteDecision, RouteRefusal> {
        self.choose_from(&choose::Table::default())
    }

    fn choose_from(&self, table: &choose::Table) -> Result<RouteDecision, RouteRefusal> {
        let ask = Ask {
            role: &self.role,
            task: &self.task,
            place: &self.place,
            asked: &self.asked,
            style: self.style,
            slot: &self.top,
            place_authority: &self.top,
            parent: &self.top,
            prior: None,
            need: &self.need,
            now_ms: NOW_MS,
        };
        let facts = Facts {
            pools: &self.pools,
            harnesses: &self.harnesses,
            bots: &self.bots,
            machines: &self.machines,
            ads: &self.ads,
            in_flight: &self.in_flight,
            cooldowns: &self.cooldowns,
            overflow: self.overflow.as_ref(),
            pace: &self.pace,
        };
        choose::choose_from(&ask, &facts, table)
    }

    /// The codes that removed the candidate on `pool`.
    fn codes(&self, pool: &str) -> Vec<String> {
        let rejected = match self.choose() {
            Ok(decision) => decision.rejected,
            Err(refusal) => refusal.rejected,
        };
        rejected
            .into_iter()
            .filter(|r| r.cand.pool.as_str() == pool)
            .flat_map(|r| r.codes)
            .collect()
    }
}

fn bot(id: &str) -> BotFacts {
    BotFacts {
        id: id.into(),
        rev: Some("r1".into()),
        home: false,
        private: false,
        lead: false,
        harness: h("codex"),
        pinned: None,
        delegation: Delegation {
            enabled: true,
            roles: vec!["Reviewer".into()],
            tags: vec!["review".into()],
            soul_ok: true,
        },
        authority: Authority::top(),
        skill_ceilings: vec![],
        needs_mcp: false,
        refusals: vec![],
    }
}

#[test]
fn two_macs_one_subscription_is_one_pool() {
    // One subscription under two account names on two Macs: its seats are counted together.
    let (work, own) = (p("claude:work"), p("claude:own"));
    let seats = InFlight::from_seats([(&work, Some("fp-1")), (&own, Some("fp-1"))]);
    assert_eq!(seats.count(&work, Some("fp-1")), 2);
    assert_eq!(seats.count(&own, Some("fp-2")), 0, "another subscription");
    // No fingerprint: two pools of one harness are taken as one subscription, never counted as two.
    let blind = InFlight::from_seats([(&work, None), (&own, None)]);
    assert_eq!(blind.count(&own, None), 2);
    assert_eq!(blind.count(&p("codex:own"), None), 0);

    // The router sees it: two deep seats on the other Mac lower what this Mac's candidate has left.
    let mut w = World::new();
    w.role = RoleFacts {
        writes: true,
        verdict: false,
        ..reviewer()
    };
    w.task = TaskFacts::default();
    w.asked.level = Some(Level::Deep);
    w.pools = vec![PoolFacts {
        fingerprint: Some("fp-1".into()),
        ..pool("claude:own", 50)
    }];
    w.harnesses = vec![harness("claude")];
    w.in_flight = InFlight::from_seats([(&work, Some("fp-1")), (&work, Some("fp-1"))]);
    assert_eq!(w.choose().unwrap().ranked[0].headroom_pct, 50 - 2 * 6);

    // The other Mac says it is signed in to another subscription: this pool's numbers say nothing about it.
    let macbook = MachineRef::alias("macbook");
    let ad = |fingerprint: &str| PoolAd {
        harness: "claude".into(),
        fingerprint: Some(fingerprint.into()),
        signed_in: SignedIn::Yes,
        billing: Billing::Plan,
        models: vec![],
        runtime_version: None,
        layout: None,
    };
    w.machines = vec![machine(macbook.clone())];
    w.ads = vec![(macbook.clone(), vec![ad("fp-9")])];
    let other = w.choose().unwrap();
    assert_eq!(other.ranked[0].freshness, Freshness::Unknown);
    assert_eq!(
        other.ranked[0].headroom_pct, 0,
        "unknown is never unlimited"
    );
    w.ads = vec![(macbook, vec![ad("fp-1")])];
    assert_eq!(w.choose().unwrap().ranked[0].headroom_pct, 50 - 2 * 6);
}

#[test]
fn choose_is_deterministic_enforces_cross_maker_and_applies_floor_to_pinned_roles() {
    let mut w = World::new();
    w.bots = vec![bot("zed"), bot("bea")];
    let first = w.choose().unwrap();
    // Another maker than the builder's reviews, at the builder's level, though no level was asked.
    assert_eq!(first.stamp.harness, h("codex"));
    assert_eq!(first.stamp.maker.as_str(), "openai");
    assert_eq!(first.stamp.rule, "cross_maker");
    assert_eq!(first.stamp.level.as_deref(), Some("deep"));
    assert_eq!(first.stamp.effort.as_deref(), Some("high"));
    assert!(
        first.stamp.why.chars().count() <= 160,
        "{}",
        first.stamp.why
    );
    assert!(
        first.stamp.why.contains("anthropic → openai"),
        "{}",
        first.stamp.why
    );
    // A hat whose tags match the role's goes before no hat; two such hats tie-break by id.
    assert_eq!(first.stamp.bot.as_deref(), Some("bea"));
    assert_eq!(first.stamp.bot_rev.as_deref(), Some("r1"));

    // The same facts in another order: the same answer, to the last rejected candidate.
    w.pools.reverse();
    w.harnesses.reverse();
    w.bots.reverse();
    assert_eq!(w.choose().unwrap(), first);

    // Cross-maker off: the role's own harness. Only the builder's maker left: a fresh session of it, said so.
    w.bots.clear();
    w.place.cross_maker = false;
    assert_eq!(w.choose().unwrap().stamp.harness, h("claude"));
    w.place.cross_maker = true;
    w.pools.retain(|pool| pool.id.as_str() == "claude:own");
    let same = w.choose().unwrap();
    assert_eq!(
        (same.stamp.rule.as_str(), same.stamp.model.as_deref()),
        ("same_maker_fresh", Some("opus"))
    );

    // A role that pins a light model does not review a deep build: the floor judges pinned models too.
    w.role.pinned = true;
    w.role.model = Some("claude-haiku-x".into());
    let low = w.choose().unwrap_err();
    assert_eq!(low.code, "no_candidate");
    assert_eq!(w.codes("claude:own"), ["below_floor"]);
    // A pinned model of no known level counts as the lowest.
    w.role.model = Some("some-new-model".into());
    assert_eq!(w.codes("claude:own"), ["below_floor"]);
    w.role.model = Some("claude-opus-x".into());
    let pinned = w.choose().unwrap();
    assert_eq!(
        (pinned.stamp.rule.as_str(), pinned.stamp.level.as_deref()),
        ("pin", Some("deep"))
    );
    // A pinned role never leaves its harness, and a bot's light pin is judged the same way.
    w.pools = vec![pool("claude:own", 80), pool("codex:own", 60)];
    assert_eq!(w.codes("codex:own"), ["pinned_elsewhere"]);
    w.role = reviewer();
    w.bots = vec![BotFacts {
        pinned: Some(("gpt-x".into(), Some("low".into()))),
        ..bot("bea")
    }];
    let hat = w.choose().unwrap();
    assert_eq!(hat.stamp.bot, None);
    assert!(
        hat.rejected
            .iter()
            .any(|r| r.cand.bot.is_some() && r.codes == ["below_floor"])
    );
}

#[test]
fn a_verdict_seat_is_never_the_writers_bot_or_its_own_continuation() {
    let mut w = World::new();
    w.bots = vec![bot("ada")];
    let decision = w.choose().unwrap();
    assert_eq!(
        decision.stamp.bot, None,
        "the builder's bot does not review its own work"
    );
    assert!(decision.rejected.iter().any(|r| r.codes == ["same_bot"]));
    w.asked.follows = vec!["s-build".into()];
    let refusal = w.choose().unwrap_err();
    assert!(
        refusal
            .rejected
            .iter()
            .all(|r| r.codes.contains(&"own_lineage".to_string()))
    );

    // Each hat rule is a named reason, never a silent skip.
    let mut w = World::new();
    w.bots = vec![BotFacts {
        home: true,
        private: true,
        lead: true,
        needs_mcp: true,
        harness: h("acp:antigravity"),
        delegation: Delegation {
            soul_ok: false,
            ..bot("x").delegation
        },
        refusals: vec![HatRefusal::ReservedName, HatRefusal::SkillChanged],
        ..bot("x")
    }];
    w.harnesses.push(harness("acp:antigravity"));
    w.pools.push(PoolFacts {
        harnesses: vec![h("acp:antigravity")],
        ..pool("acp:antigravity", 70)
    });
    assert_eq!(
        w.codes("acp:antigravity")[..7],
        [
            "home_bot",
            "private_bot",
            "lead_bot",
            "soul_changed",
            "mcp_not_isolated",
            "skill_changed",
            "reserved_name"
        ]
    );
    w.bots = vec![BotFacts {
        delegation: Delegation::default(),
        ..bot("x")
    }];
    assert!(
        w.choose()
            .unwrap()
            .rejected
            .iter()
            .any(|r| r.codes == ["not_delegated"])
    );
    // A hat lowers the seat and an unmet need removes it.
    w.bots = vec![BotFacts {
        authority: Authority {
            write: false,
            ..Authority::top()
        },
        ..bot("x")
    }];
    w.need.write = true;
    assert!(
        w.choose()
            .unwrap()
            .rejected
            .iter()
            .any(|r| r.codes == ["authority_short"])
    );
}

#[test]
fn choose_never_mixes_plan_and_metered_and_demotes_unknown_and_low_headroom() {
    let mut w = World::new();
    w.place.cross_maker = false;
    let paid = PoolFacts {
        billing: Billing::Metered,
        ..pool("codex:api", 90)
    };
    let cap = OverflowFacts {
        config: None,
        available_micro_usd: None,
        pool: p("codex:api"),
        harness: h("codex"),
        per_run_micro_usd: 2_000_000,
        per_day_micro_usd: 10_000_000,
        spent_micro_usd: 0,
        reserved_micro_usd: 0,
    };
    // A plan with little room still goes before paid capacity: the two never rank together.
    w.pools = vec![pool("claude:own", 5), paid.clone()];
    w.overflow = Some(cap.clone());
    let plan = w.choose().unwrap();
    assert!(plan.ranked.iter().all(|c| c.billing == Billing::Plan));
    assert_eq!(plan.ranked[0].demoted_by, ["low_headroom"]);
    assert_eq!(w.codes("codex:api"), ["metered"]);

    // The plan is out: paid capacity only inside the cap the owner set, on this Mac, and said so.
    w.pools[0].windows[1] = window("weekly", 0, Freshness::Exhausted);
    let over = w.choose().unwrap();
    assert_eq!(
        (over.stamp.rule.as_str(), over.stamp.billing),
        ("overflow", Billing::Metered)
    );
    assert_eq!(w.codes("claude:own"), ["exhausted"]);
    w.overflow = Some(OverflowFacts {
        spent_micro_usd: 9_000_000,
        reserved_micro_usd: 1_000_000,
        ..cap.clone()
    });
    assert_eq!(w.codes("codex:api"), ["overflow_spent"]);
    w.overflow = Some(OverflowFacts {
        pool: p("codex:other"),
        ..cap.clone()
    });
    assert_eq!(w.codes("codex:api"), ["metered"]);
    w.overflow = None;
    let out = w.choose().unwrap_err();
    assert_eq!(out.code, "plans_exhausted");
    assert_eq!(out.retry_at_ms, Some((NOW as u64 + 3600) * 1000));
    assert_eq!(w.codes("codex:api"), ["overflow_off"]);
    // Billing the core could not verify is paid, and paid never runs on another Mac.
    w.pools = vec![PoolFacts {
        billing: Billing::Unknown,
        ..pool("claude:own", 90)
    }];
    w.machines = vec![machine(MachineRef::alias("macbook"))];
    assert_eq!(w.choose().unwrap_err().code, "overflow_off");
    assert_eq!(
        w.codes("claude:own"),
        ["metered_local_only", "overflow_off"]
    );

    // Among plans of one harness: a pool never seen goes after a seen one, and a nearly empty one goes last of all.
    let unseen = PoolFacts {
        windows: vec![],
        ..pool("claude:a", 0)
    };
    let mut w = World::new();
    w.place.cross_maker = false;
    w.pools = vec![unseen, pool("claude:b", 7), pool("claude:c", 40)];
    let order: Vec<_> = w
        .choose()
        .unwrap()
        .ranked
        .into_iter()
        .map(|c| c.key.pool.0)
        .collect();
    assert_eq!(order, ["claude:c", "claude:a", "claude:b"]);
    // A pool never seen takes one running seat, not more; a pool not in Auto is used only when pinned.
    w.in_flight = InFlight::from_seats([(&p("claude:a"), None)]);
    assert_eq!(w.codes("claude:a"), ["unknown_busy"]);
    w.pools[2].auto = false;
    assert_eq!(w.codes("claude:c"), ["not_auto"]);
    w.asked.pin.pool = Some(p("claude:c"));
    assert_eq!(w.choose().unwrap().stamp.pool, p("claude:c"));
}

#[test]
fn a_machine_or_provider_that_is_not_ready_is_a_named_reason() {
    let mut w = World::new();
    let macbook = MachineRef::alias("macbook");
    w.pools = vec![pool("codex:own", 60)];
    w.machines = vec![machine(macbook.clone()), machine(MachineRef::Local)];
    // An older core sends no facts: nothing says its account is this plan, so the seat runs on this Mac.
    let old = w.choose().unwrap();
    assert_eq!(old.stamp.machine, "local");
    assert_eq!(old.ranked.len(), 1);
    assert_eq!(w.codes("codex:own"), ["metered_local_only", "overflow_off"]);
    let ad = |harness: &str, signed_in| PoolAd {
        harness: harness.into(),
        fingerprint: None,
        signed_in,
        billing: Billing::Plan,
        models: vec![],
        runtime_version: None,
        layout: None,
    };
    w.ads = vec![(macbook.clone(), vec![ad("codex", SignedIn::Yes)])];
    assert_eq!(
        w.choose().unwrap().stamp.machine,
        "macbook",
        "place() put it first"
    );
    w.ads = vec![(macbook.clone(), vec![ad("codex", SignedIn::No)])];
    w.harnesses[1].folder_trusted = false;
    w.machines[1].eligible = false;
    w.machines[1].blocked_by = vec!["full".into()];
    let refusal = w.choose().unwrap_err();
    assert_eq!(
        refusal.code, "no_provider",
        "one candidate was stopped by its sign-in alone"
    );
    let codes: Vec<_> = refusal.rejected.iter().map(|r| r.codes.join(" ")).collect();
    assert_eq!(codes, ["folder_untrusted machine:full", "signed_out"]);
    w.ads = vec![(macbook, vec![ad("claude", SignedIn::Yes)])];
    w.machines.truncate(1);
    assert_eq!(w.choose().unwrap_err().code, "no_provider");
    // Another Mac's word alone never turns a paid pool into a plan.
    let mut w = World::new();
    let macbook = MachineRef::alias("macbook");
    w.pools = vec![PoolFacts {
        billing: Billing::Metered,
        ..pool("codex:own", 60)
    }];
    w.machines = vec![machine(macbook.clone())];
    w.ads = vec![(macbook, vec![ad("codex", SignedIn::Yes)])];
    assert_eq!(w.codes("codex:own"), ["metered_local_only", "overflow_off"]);
    // A cooldown ahead removes the pool until it ends.
    let mut w = World::new();
    w.cooldowns = vec![Cooldown {
        pool: p("codex:own"),
        family: None,
        until_ms: NOW_MS + 5_000,
    }];
    assert_eq!(w.codes("codex:own"), ["cooldown"]);
    w.cooldowns[0].until_ms = NOW_MS;
    assert_eq!(w.choose().unwrap().stamp.harness, h("codex"));
}

#[test]
fn the_maker_table_is_closed_and_unknown_is_neither_same_nor_other() {
    let maker = |harness: &str, model: Option<&str>, pool: &str, declared: Option<&str>| {
        maker_of(&h(harness), model, &p(pool), declared).0
    };
    assert_eq!(maker("claude", None, "claude:own", None), "anthropic");
    assert_eq!(maker("codex", Some("gpt-x"), "codex:work", None), "openai");
    assert_eq!(
        maker("claude", None, "codex:own", None),
        "unknown",
        "a pool of another harness"
    );
    assert_eq!(
        maker("codex", Some("x-ai/model-x"), "openrouter", None),
        "xai"
    );
    assert_eq!(
        maker("claude", Some("somevendor/model-x"), "openrouter", None),
        "other:somevendor"
    );
    assert_eq!(
        maker("codex", Some("openrouter/auto"), "openrouter", None),
        "unknown"
    );
    assert_eq!(
        maker("codex", Some("no-vendor"), "openrouter", None),
        "unknown"
    );
    let agy = "acp:antigravity";
    assert_eq!(maker(agy, Some("gemini-x-pro"), agy, None), "google");
    assert_eq!(maker(agy, Some("claude-opus-x"), agy, None), "anthropic");
    assert_eq!(
        maker(agy, Some("gemini-pro-orchestrator-1"), agy, None),
        "unknown"
    );
    assert_eq!(
        maker(agy, None, agy, Some("google")),
        "unknown",
        "no model reported"
    );
    assert_eq!(
        maker("acp:mine", None, "acp:mine", Some("openai")),
        "openai"
    );
    assert_eq!(maker("acp:mine", None, "acp:mine", None), "unknown");
    assert_eq!(
        maker("acp:mine", None, "acp:mine", Some("Not A Word")),
        "unknown"
    );

    assert!(binds("weekly", Some("opus")) && binds("session", None));
    assert!(binds("seven_day_opus", Some("claude-opus-x")));
    assert!(!binds("seven_day_opus", Some("sonnet")));
    assert!(
        binds("seven_day_opus", None),
        "the agent's own pick may be any model"
    );
    assert!(binds("gemini-5h", Some("gemini-x-pro")) && !binds("gemini-5h", Some("claude-opus-x")));
    assert!(binds("3p-weekly", Some("claude-opus-x")) && !binds("3p-weekly", Some("gemini-x-pro")));
    assert_eq!(
        level_of(&h("claude"), Some("claude-haiku-x"), None),
        Some(Level::Light)
    );
    assert_eq!(
        level_of(&h("codex"), Some("gpt-x"), Some("xhigh")),
        Some(Level::Deep)
    );
    assert_eq!(level_of(&h("codex"), Some("gpt-x"), None), None);
    assert_eq!(
        [Level::Light, Level::Standard, Level::Deep].map(reserve_pct),
        [1, 3, 6]
    );
}

#[test]
fn the_routing_keys_are_checked_at_save_and_stay_out_of_diagnostics() {
    // Account and pool names are the owner's: none of the four keys may be copied into a diagnostics file.
    for key in [STYLE_KEY, OVERFLOW_KEY, AUTO_KEY, METERED_KEY] {
        assert!(
            !crate::api::KNOWN_FEATURES.contains(&key),
            "{key} must not be a diagnostics key"
        );
        assert_eq!(
            check_feature(key, &json!(null)),
            Ok(()),
            "null clears {key}"
        );
    }
    assert_eq!(check_feature(STYLE_KEY, &json!("one-plan")), Ok(()));
    assert_eq!(check_feature(STYLE_KEY, &json!("save")), Ok(()));
    assert!(check_feature(STYLE_KEY, &json!("fastest")).is_err());
    assert!(crate::api::KNOWN_FEATURES.contains(&PACE_LEARN_KEY));
    assert_eq!(check_feature(PACE_LEARN_KEY, &json!(true)), Ok(()));
    assert_eq!(check_feature(PACE_LEARN_KEY, &json!(false)), Ok(()));
    assert_eq!(check_feature(PACE_LEARN_KEY, &json!(null)), Ok(()));
    assert!(check_feature(PACE_LEARN_KEY, &json!("yes")).is_err());
    assert!(pace_learn(&std::collections::BTreeMap::new()));
    assert!(!pace_learn(
        &[(PACE_LEARN_KEY.to_string(), json!(false))].into()
    ));
    let cap = json!({"enabled":true, "harness":"codex","per_day_micro_usd":3_000_000,"per_run_micro_usd":2_000_000});
    assert_eq!(check_feature(OVERFLOW_KEY, &cap), Ok(()));
    for bad in [
        json!({"pool": "openrouter", "harness": "codex", "billing": "plan"}),
        json!({"pool": "openrouter", "harness": "bash"}),
        json!({"pool": "../x", "harness": "codex"}),
        json!({"pool": "openrouter", "harness": "codex", "per_day_micro_usd": -1}),
        json!("on"),
    ] {
        assert!(check_feature(OVERFLOW_KEY, &bad).is_err(), "{bad}");
    }
    assert_eq!(
        check_feature(AUTO_KEY, &json!(["claude:own", "codex:work"])),
        Ok(())
    );
    assert!(check_feature(METERED_KEY, &json!(["claude:own", "claude:own"])).is_err());
    assert!(
        check_feature("team.levels", &json!(7)).is_ok(),
        "another key is not this check's"
    );

    // Reading: absent is balanced and off; a cap of 0 is off; a value this build cannot read is off.
    let mut features = std::collections::BTreeMap::new();
    assert_eq!(
        (style(&features), overflow(&features)),
        (Style::Balanced, None)
    );
    features.insert(STYLE_KEY.to_string(), json!("all-plans"));
    features.insert(
        OVERFLOW_KEY.to_string(),
        json!({"pool": "openrouter", "harness": "codex"}),
    );
    assert_eq!(
        (style(&features), overflow(&features)),
        (Style::AllPlans, None)
    );
    features.insert(OVERFLOW_KEY.to_string(), cap);
    assert_eq!(overflow(&features).unwrap().per_run_micro_usd, 2_000_000);
}

#[test]
fn a_role_and_a_seat_become_an_authority_that_only_lowers() {
    let role = reviewer();
    let slot = slot_authority(&role, ["docs".to_string()]);
    assert!(!slot.write && slot.le(&Authority::top()));
    assert!(slot.mcp.allows(&"docs".to_string()) && !slot.mcp.allows(&"mail".to_string()));
    let writer = RoleFacts {
        writes: true,
        verdict: false,
        ..role
    };
    assert_eq!(slot_authority(&writer, []), Authority::top());
    let caps = crate::caps::Caps {
        owner_mcp: false,
        ..crate::caps::Caps::owner()
    };
    let seat = authority_of(&caps);
    assert!(seat.write && !seat.mcp.allows(&"mail".to_string()));
    let reach = crate::caps::Reach {
        private: true,
        web: crate::caps::WebReach::Sealed,
        hands: false,
    };
    assert_eq!(reach_of(reach).web, Web::Sealed);
    assert!(reach_of(reach).private);
}

#[test]
fn another_mac_that_sent_no_facts_never_runs_as_a_plan() {
    // Nothing verified the other Mac's sign-in or billing: this Mac's plan says nothing about it.
    let mut w = World::new();
    w.pools = vec![pool("codex:own", 60)];
    w.machines = vec![machine(MachineRef::alias("macbook"))];
    let refusal = w
        .choose()
        .expect_err("an unverified Mac must not run a plan seat");
    assert_eq!(refusal.code, "overflow_off");
    assert_eq!(w.codes("codex:own"), ["metered_local_only", "overflow_off"]);
    // The owner's cap for this pool does not open it either: paid capacity never runs on another Mac.
    w.overflow = Some(OverflowFacts {
        config: None,
        available_micro_usd: None,
        pool: p("codex:own"),
        harness: h("codex"),
        per_run_micro_usd: 2_000_000,
        per_day_micro_usd: 10_000_000,
        spent_micro_usd: 0,
        reserved_micro_usd: 0,
    });
    assert_eq!(w.codes("codex:own"), ["metered_local_only"]);
}

#[test]
fn an_asked_effort_below_the_review_floor_is_refused() {
    // On Codex the thinking level is the level: asking for "low" does not keep the deep cell the floor raised.
    let mut w = World::new();
    w.asked.effort = Some("low".into());
    assert_eq!(w.codes("codex:own"), ["below_floor"]);
    assert_eq!(w.choose().unwrap().stamp.harness, h("claude"));
    // An asked effort at the floor passes, and is the one the seat gets.
    w.asked.effort = Some("xhigh".into());
    let deep = w.choose().unwrap();
    assert_eq!(deep.stamp.harness, h("codex"));
    assert_eq!(
        (deep.stamp.level.as_deref(), deep.stamp.effort.as_deref()),
        (Some("deep"), Some("xhigh"))
    );
}

#[test]
fn a_nearly_empty_pool_yields_to_a_healthy_plan_before_style_and_freshness() {
    // Balanced, cross-maker off: the role's own harness at 5% gives way to another verified plan at 80%.
    let mut w = World::new();
    w.place.cross_maker = false;
    w.pools = vec![pool("claude:own", 5), pool("codex:own", 80)];
    let decision = w.choose().unwrap();
    assert_eq!(decision.stamp.pool, p("codex:own"));
    assert_eq!(decision.ranked[1].demoted_by, ["low_headroom"]);
    // A fresh 5% gives way to a stale 80%.
    let mut stale = pool("claude:b", 80);
    stale.windows[1] = window("weekly", 80, Freshness::Stale);
    w.pools = vec![pool("claude:a", 5), stale];
    assert_eq!(w.choose().unwrap().stamp.pool, p("claude:b"));

    // The retry time comes only from a candidate that its quota alone stopped.
    let mut w = World::new();
    w.asked.pin.harness = Some(h("claude"));
    w.pools[0].windows[1] = window("weekly", 0, Freshness::Exhausted);
    w.cooldowns = vec![Cooldown {
        pool: p("codex:own"),
        family: None,
        until_ms: NOW_MS + 5_000,
    }];
    assert_eq!(w.codes("codex:own"), ["pinned_elsewhere", "cooldown"]);
    let out = w.choose().unwrap_err();
    assert_eq!(out.code, "plans_exhausted");
    assert_eq!(out.retry_at_ms, Some((NOW as u64 + 3600) * 1000));
}

#[test]
fn unknown_acp_billing_requires_an_exact_local_adapter_request() {
    let mut w = World::new();
    let name = "acp:example";
    w.task = TaskFacts::default();
    w.role.harness = h(name);
    w.harnesses = vec![harness(name)];
    w.pools = vec![PoolFacts {
        harnesses: vec![h(name)],
        billing: Billing::Unknown,
        signed_in: SignedIn::Unknown,
        ..pool(name, 90)
    }];
    assert!(w.choose().is_err());
    w.asked.pin.harness = Some(h(name));
    w.asked.pin.pool = Some(p(name));
    w.pools[0].auto = false;
    assert_eq!(w.choose().unwrap().stamp.billing, Billing::Unknown);
    w.machines = vec![machine(MachineRef::alias("peer"))];
    assert!(w.choose().is_err());
}

fn openrouter_world() -> World {
    let mut w = World::new();
    w.pools = vec![PoolFacts {
        id: p("openrouter:local"),
        billing: Billing::Metered,
        ..pool("codex:api", 90)
    }];
    w.overflow = Some(OverflowFacts {
        config: Some(Overflow::default()),
        available_micro_usd: Some(100),
        pool: p("openrouter:local"),
        harness: h("codex"),
        per_run_micro_usd: 6,
        per_day_micro_usd: 10,
        spent_micro_usd: 0,
        reserved_micro_usd: 0,
    });
    w
}

#[test]
fn openrouter_off_and_plan_first() {
    let mut w = openrouter_world();
    w.pools.push(pool("claude:own", 5));
    assert_eq!(w.choose().unwrap().stamp.billing, Billing::Plan);
    w.overflow.as_mut().unwrap().per_run_micro_usd = 0;
    assert_eq!(w.codes("openrouter:local"), ["overflow_off"]);
    w.overflow = None;
    assert_eq!(w.codes("openrouter:local"), ["overflow_off"]);
}

#[test]
fn openrouter_peer_is_local_only_even_with_plan_ad() {
    let mut w = openrouter_world();
    w.machines = vec![machine(MachineRef::alias("macbook"))];
    w.pools[0].billing = Billing::Plan;
    w.ads.push((
        MachineRef::alias("macbook"),
        vec![PoolAd {
            harness: "codex".into(),
            billing: Billing::Plan,
            signed_in: SignedIn::Yes,
            fingerprint: None,
            models: vec![],
            runtime_version: None,
            layout: None,
        }],
    ));
    assert!(
        w.codes("openrouter:local")
            .contains(&"metered_local_only".into())
    );
}

#[test]
fn openrouter_requires_room_for_the_whole_run() {
    let mut w = openrouter_world();
    w.overflow.as_mut().unwrap().reserved_micro_usd = 6;
    assert_eq!(w.codes("openrouter:local"), ["overflow_spent"]);
}

#[test]
fn openrouter_maker_is_the_model_vendor() {
    for (slug, expected) in [
        ("openai/gpt-5", "openai"),
        ("anthropic/claude-sonnet-4", "anthropic"),
        ("google/model", "google"),
        ("unknown/model", "unknown"),
        ("other/model", "unknown"),
    ] {
        assert_eq!(
            maker_of(&h("claude"), Some(slug), &p("openrouter:local"), None).as_str(),
            expected
        );
    }
}

#[test]
fn openrouter_config_needs_consent_and_both_caps() {
    let enabled = json!({"enabled":true,"per_run_micro_usd":6,"per_day_micro_usd":10});
    let read = |v| overflow(&[(OVERFLOW_KEY.to_string(), v)].into());
    let cfg = read(enabled.clone()).unwrap();
    assert_eq!(cfg.harness(), h("claude"));
    for (key, value) in [
        ("enabled", json!(false)),
        ("per_run_micro_usd", json!(0)),
        ("per_day_micro_usd", json!(0)),
        ("light", json!("plain")),
        ("standard", json!("a/b:free")),
        ("deep", json!("a/b c")),
        ("harness", json!("other")),
        ("key", json!("unexpected")),
    ] {
        let mut bad = enabled.clone();
        bad[key] = value;
        assert!(read(bad).is_none());
    }
}

#[test]
fn library_cross_family_refusal_has_action() {
    let mut w = World::new();
    w.place.different_maker = true;
    w.pools.retain(|pool| pool.id.as_str() == "claude:own");
    let refusal = w.choose().unwrap_err();
    assert!(refusal.message.contains("second provider"));
    assert!(
        refusal
            .rejected
            .iter()
            .any(|r| r.codes.contains(&"same_maker".into()))
    );
}

#[test]
fn style_save_prefers_higher_surplus_verified_plan_while_keeping_review_floors() {
    let mut w = World::new();
    w.role.writes = true;
    w.role.verdict = false;
    w.role.harness = h("claude");
    w.task = TaskFacts::default();
    w.style = Style::Save;
    // Role's own harness (claude:own) has low weekly room (22%), while codex:own has ample room (88%).
    w.pools = vec![pool("claude:own", 22), pool("codex:own", 88)];
    let decision = w.choose().unwrap();
    assert_eq!(decision.stamp.pool.as_str(), "codex:own");
    assert_eq!(decision.stamp.style, "save");

    // Review floor (`below_floor`) and cross-maker rules are NEVER relaxed in Style::Save.
    let mut rev = World::new();
    rev.style = Style::Save;
    rev.place.different_maker = true;
    rev.pools = vec![pool("claude:own", 95), pool("codex:own", 25)];
    let rev_decision = rev.choose().unwrap();
    assert_eq!(
        rev_decision.stamp.pool.as_str(),
        "codex:own",
        "cross-maker review rule must stay enforced in Save style"
    );
    assert_eq!(rev_decision.stamp.level.as_deref(), Some("deep"));

    // With pace forecasts, Balanced redirects to a verified plan with expiring_push,
    // and Save picks the highest-surplus verified plan while keeping reserve-only pools last.
    let mut paced = World::new();
    paced.role.writes = true;
    paced.role.verdict = false;
    paced.role.harness = h("claude");
    paced.task = TaskFacts::default();
    paced.style = Style::Balanced;
    paced.pools = vec![pool("claude:own", 45), pool("codex:own", 70)];
    let empty_hist = pace::PoolPaceHistory::default();
    paced.pace = vec![
        (
            p("claude:own"),
            pace::forecast(
                &empty_hist,
                pace::PaceInput {
                    current_bucket: 16,
                    hours_left: 96.0,
                    rem_7d: 45.0,
                    rem_5h: Some(80.0),
                    billing: Billing::Plan,
                    is_supervisor: false,
                    learning_enabled: true,
                },
            ),
        ),
        (
            p("codex:own"),
            pace::forecast(
                &empty_hist,
                pace::PaceInput {
                    current_bucket: 16,
                    hours_left: 48.0,
                    rem_7d: 70.0,
                    rem_5h: Some(80.0),
                    billing: Billing::Plan,
                    is_supervisor: false,
                    learning_enabled: true,
                },
            ),
        ),
    ];
    assert!(paced.pace[1].1.expiring_push);
    assert_eq!(paced.choose().unwrap().stamp.pool.as_str(), "codex:own");
}

#[test]
fn style_save_demotes_low_5h_below_healthy_pool() {
    let mut w = World::new();
    w.role.writes = true;
    w.role.verdict = false;
    w.role.harness = h("claude");
    w.task = TaskFacts::default();
    w.style = Style::Save;
    let mut low_5h = pool("claude:own", 90);
    low_5h.windows[0] = window("session", 19, Freshness::Fresh);
    low_5h.windows[1].resets_at = Some(NOW + 96 * 3600);
    let mut healthy = pool("codex:own", 60);
    healthy.windows[0] = window("session", 80, Freshness::Fresh);
    healthy.windows[1].resets_at = Some(NOW + 96 * 3600);
    w.pools = vec![low_5h, healthy];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    let decision = w.choose().unwrap();
    assert_eq!(
        decision.stamp.pool.as_str(),
        "codex:own",
        "90% weekly / 19% 5h must lose to 60% weekly / 80% 5h in Style::Save"
    );
}

#[test]
fn balanced_ignores_ineligible_pool_when_computing_best_plan_surplus() {
    let mut w = World::new();
    w.role.writes = true;
    w.role.verdict = false;
    w.role.harness = h("claude");
    w.task = TaskFacts::default();
    w.style = Style::Balanced;
    let mut claude = pool("claude:own", 55);
    claude.windows[1].resets_at = Some(NOW + 96 * 3600);
    let mut codex = pool("codex:own", 65);
    codex.windows[1].resets_at = Some(NOW + 96 * 3600);
    let mut ineligible = pool("codex:work", 95);
    ineligible.auto = false;
    ineligible.windows[1].resets_at = Some(NOW + 96 * 3600);
    w.pools = vec![claude, codex, ineligible];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    let decision = w.choose().unwrap();
    assert_eq!(
        decision.stamp.pool.as_str(),
        "claude:own",
        "rejected non-Auto 95% pool must not flip Balanced away from preferred 55% vs 65%"
    );
}

#[test]
fn known_healthy_plan_beats_unknown_quota_plan_in_balanced_and_save() {
    // Balanced: known 80% weekly claude:own beats unknown-quota codex:own even when codex is preferred.
    let mut w = World::new();
    w.role.writes = true;
    w.role.verdict = false;
    w.role.harness = h("codex");
    w.task = TaskFacts::default();
    w.style = Style::Balanced;
    let mut known = pool("claude:own", 80);
    known.windows[1].resets_at = Some(NOW + 96 * 3600);
    let unknown = PoolFacts {
        windows: vec![],
        ..pool("codex:own", 0)
    };
    w.pools = vec![known, unknown.clone()];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    assert_eq!(
        w.choose().unwrap().stamp.pool.as_str(),
        "claude:own",
        "known 80% plan must beat unknown-quota plan in Balanced"
    );

    // Save: known negative-surplus healthy plan (25% weekly, 120h left) beats unknown-quota plan.
    w.style = Style::Save;
    let mut neg = pool("claude:own", 25);
    neg.windows[0] = window("session", 80, Freshness::Fresh);
    neg.windows[1].resets_at = Some(NOW + 120 * 3600);
    w.pools = vec![neg, unknown];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    assert!(w.pace[0].1.surplus < 0.0 && !w.pace[0].1.reserve_only);
    assert_eq!(
        w.choose().unwrap().stamp.pool.as_str(),
        "claude:own",
        "known healthy plan must beat unknown-quota plan in Save even with negative surplus"
    );
}

#[test]
fn reserve_only_pool_never_outranks_healthy_plan_in_balanced() {
    let mut w = World::new();
    w.role.writes = true;
    w.role.verdict = false;
    w.role.harness = h("claude");
    w.task = TaskFacts::default();
    w.style = Style::Balanced;
    // 10% weekly (reserve_only = true, unknown 5h) vs 40% weekly with 168h left (negative surplus -60)
    // and 95% weekly ineligible or healthy pool triggering penalty: reserve_only must stay strictly last.
    let mut reserve = pool("claude:own", 10);
    reserve.windows[0] = window("session", 0, Freshness::Unknown);
    reserve.windows[1].resets_at = Some(NOW + 168 * 3600);
    let mut healthy = pool("codex:own", 40);
    healthy.windows[1].resets_at = Some(NOW + 168 * 3600);
    let mut fuller = pool("codex:work", 80);
    fuller.windows[1].resets_at = Some(NOW + 168 * 3600);
    w.pools = vec![reserve.clone(), healthy.clone(), fuller];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    let ranked: Vec<_> = w
        .choose()
        .unwrap()
        .ranked
        .into_iter()
        .map(|c| c.key.pool.0)
        .collect();
    assert_eq!(
        ranked.last().map(String::as_str),
        Some("claude:own"),
        "reserve_only pool must rank strictly last: {ranked:?}"
    );

    // Also with 5% weekly, unknown 5h vs 40% weekly directly:
    let mut reserve5 = pool("claude:own", 5);
    reserve5.windows[0] = window("session", 0, Freshness::Unknown);
    reserve5.windows[1].resets_at = Some(NOW + 168 * 3600);
    w.pools = vec![reserve5, healthy];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    assert_eq!(w.choose().unwrap().stamp.pool.as_str(), "codex:own");
}

#[test]
fn balanced_hysteresis_shifts_at_spread_stays_shifted_above_return_and_returns_at_return() {
    let make = |claude_pct: u8, codex_pct: u8, prior: Option<&str>| {
        let mut w = World::new();
        w.role.writes = true;
        w.role.verdict = false;
        w.role.harness = h("claude");
        w.task = TaskFacts::default();
        w.style = Style::Balanced;
        w.asked.prior_pool = prior.map(p);
        let mut c = pool("claude:own", claude_pct);
        c.windows[1].resets_at = Some(NOW + 96 * 3600);
        let mut x = pool("codex:own", codex_pct);
        x.windows[1].resets_at = Some(NOW + 96 * 3600);
        w.pools = vec![c, x];
        w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
        w
    };
    // spread_threshold = 15, return_threshold = 7:
    // Gap 20 (>= 15) shifts to codex:own.
    assert_eq!(
        make(50, 70, None).choose().unwrap().stamp.pool.as_str(),
        "codex:own"
    );
    // Already shifted on codex:own: gap 10 (> 7) stays on codex:own.
    assert_eq!(
        make(55, 65, Some("codex:own"))
            .choose()
            .unwrap()
            .stamp
            .pool
            .as_str(),
        "codex:own",
        "already shifted pool must stay shifted while gap (10) > return_threshold (7)"
    );
    // Already shifted on codex:own: gap 6 (<= 7) returns to preferred claude:own.
    assert_eq!(
        make(57, 63, Some("codex:own"))
            .choose()
            .unwrap()
            .stamp
            .pool
            .as_str(),
        "claude:own",
        "shifted pool must return to preferred when gap (6) <= return_threshold (7)"
    );
}

#[test]
fn reserve_only_pool_never_outranks_low_5h_pool_in_balanced_and_save() {
    for style in [Style::Balanced, Style::Save] {
        let mut w = World::new();
        w.role.writes = true;
        w.role.verdict = false;
        w.role.harness = h("claude");
        w.task = TaskFacts::default();
        w.style = style;

        let mut reserve = pool("claude:own", 10);
        reserve.windows[0] = window("session", 80, Freshness::Fresh);
        reserve.windows[1].resets_at = Some(NOW + 96 * 3600);

        let mut low_5h = pool("codex:own", 60);
        low_5h.windows[0] = window("session", 9, Freshness::Fresh);
        low_5h.windows[1].resets_at = Some(NOW + 96 * 3600);

        w.pools = vec![reserve, low_5h];
        w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
        assert!(w.pace[0].1.reserve_only);
        assert!(!w.pace[1].1.reserve_only && w.pace[1].1.low_5h);

        let decision = w.choose().unwrap();
        assert_eq!(
            decision.stamp.pool.as_str(),
            "codex:own",
            "60% weekly / 9% 5h must beat 10% weekly / 80% 5h reserve_only in {style:?}"
        );
    }
}

#[test]
fn balanced_applies_hysteresis_when_both_pools_qualify_for_expiring_push() {
    let make = |claude_pct: u8, codex_pct: u8, prior: Option<&str>| {
        let mut w = World::new();
        w.role.writes = true;
        w.role.verdict = false;
        w.role.harness = h("claude");
        w.task = TaskFacts::default();
        w.style = Style::Balanced;
        w.asked.prior_pool = prior.map(p);
        let mut c = pool("claude:own", claude_pct);
        c.windows[0] = window("session", 80, Freshness::Fresh);
        c.windows[1].resets_at = Some(NOW + 48 * 3600);
        let mut x = pool("codex:own", codex_pct);
        x.windows[0] = window("session", 80, Freshness::Fresh);
        x.windows[1].resets_at = Some(NOW + 48 * 3600);
        w.pools = vec![c, x];
        w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
        assert!(w.pace[0].1.expiring_push && w.pace[1].1.expiring_push);
        w
    };

    // 1pt gap (< 15pt): Balanced stays on primary.
    assert_eq!(
        make(60, 61, None).choose().unwrap().stamp.pool.as_str(),
        "claude:own",
        "1pt gap between two expiring_push pools must stay on primary"
    );
    // 16pt gap (>= 15pt): Balanced shifts to alternative.
    assert_eq!(
        make(60, 76, None).choose().unwrap().stamp.pool.as_str(),
        "codex:own",
        "16pt gap between two expiring_push pools must shift to alternative"
    );
    // Already shifted, 10pt gap (> 7pt): Balanced stays shifted on alternative.
    assert_eq!(
        make(60, 70, Some("codex:own"))
            .choose()
            .unwrap()
            .stamp
            .pool
            .as_str(),
        "codex:own",
        "10pt gap (> 7pt) must stay shifted on alternative"
    );
    // Already shifted, 6pt gap (<= 7pt): Balanced returns to primary.
    assert_eq!(
        make(60, 66, Some("codex:own"))
            .choose()
            .unwrap()
            .stamp
            .pool
            .as_str(),
        "claude:own",
        "6pt gap (<= 7pt) must return to primary"
    );
}

#[path = "boost_tests.rs"]
mod boost_tests;
#[path = "table_tests.rs"]
mod table_tests;
