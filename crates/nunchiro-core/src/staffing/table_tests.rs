//! The choice with a row of the model table.
use super::*;
use crate::staffing::choose::{Table, choose_from};
use crate::staffing::rows::{self, Row};
use serde_json::Value;
use std::collections::BTreeMap;

fn row(id: &str) -> Row {
    rows::row(&BTreeMap::new(), id).unwrap()
}

fn changed(id: &str, value: Value) -> Row {
    rows::row(&[(format!("team.work.{id}"), value)].into(), id).unwrap()
}

fn model(agent: &str, model: &str) -> Value {
    json!({"agent": agent, "model": model})
}

fn listed() -> Vec<String> {
    ["gpt-5.6-sol", "gpt-6-astra", "gpt-6.1-sol"]
        .map(String::from)
        .into()
}

/// A builder at the light size, no writer before it.
fn builder() -> World {
    let mut w = World::new();
    w.role = RoleFacts {
        name: "Builder".into(),
        writes: true,
        verdict: false,
        ..reviewer()
    };
    w.task = TaskFacts::default();
    w.asked.level = Some(Level::Light);
    w
}

/// A reviewer of a change that a model of `maker` built, where another maker must review.
fn reviewing(maker: &str) -> World {
    let mut w = World::new();
    w.place.different_maker = true;
    w.task.writers[0].maker = Maker(maker.into());
    w
}

impl World {
    /// As `choose`, with a table. The old tests keep the function that a start calls while the table is off.
    fn choose_from(&self, table: &Table) -> Result<RouteDecision, RouteRefusal> {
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
        choose_from(&ask, &facts, table)
    }

    fn by(&self, row: &Row) -> Result<RouteDecision, RouteRefusal> {
        self.choose_from(&Table {
            row: Some(row),
            avoid: &row.avoid,
            codex: &listed(),
            antigravity: &["gemini-4-neon".into(), "gemini-3-neon".into()],
            plan_only: true,
        })
    }

    fn model(&self, row: &Row) -> String {
        self.by(row).unwrap().stamp.model.unwrap()
    }
}

#[test]
fn row_gives_the_model_and_the_thinking_level() {
    let stamp = builder().by(&row("code")).unwrap().stamp;
    assert_eq!(stamp.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(stamp.effort.as_deref(), Some("low"));
    assert_eq!(stamp.level.as_deref(), Some(Level::Light.word()));
    // The role is a Claude role; the first model of the row is the preferred one all the same.
    assert_eq!(stamp.harness, h("codex"));
}

#[test]
fn order_decides_on_one_plan() {
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    assert_eq!(w.model(&row("screens")), "opus");
    let models = json!([
        model("claude", "opus"),
        model("claude", "fable"),
        model("claude", "sonnet")
    ]);
    let fable = changed(
        "screens",
        json!({"models": models, "prefer": "claude/fable"}),
    );
    assert_eq!(w.model(&fable), "fable");
    let ranked = w.by(&fable).unwrap().ranked;
    let order: Vec<_> = ranked
        .iter()
        .filter_map(|c| c.key.model.as_deref())
        .collect();
    assert_eq!(order, ["fable", "opus", "sonnet"]);
}

#[test]
fn first_model_that_this_mac_offers_is_the_preferred_one() {
    // Antigravity is first in the row and not offered: Opus is next, not the plan with more room.
    let mut w = reviewing("google");
    w.pools = vec![pool("claude:own", 60), pool("codex:own", 65)];
    w.pace = pace::forecasts_for_pools(&Default::default(), &w.pools, NOW, 0, true, false);
    assert_eq!(w.model(&row("review")), "opus");
}

/// The week of a pool: when it resets, and how far its numbers can be trusted.
fn week(id: &str, left: u8, resets_at: Option<i64>, freshness: Freshness) -> PoolFacts {
    let mut pool = pool(id, left);
    pool.windows[1].resets_at = resets_at;
    pool.windows[1].freshness = freshness;
    pool
}

#[test]
fn quota_that_resets_first_comes_before_the_better_fit() {
    use Freshness::{Fresh, Stale};
    use Style::{AllPlans, Balanced, OnePlan, QualityBoost, Save};
    // `code` names Astra first, then Opus. Codex resets at 10:55, Claude at 10:05.
    let (early, late) = (Some(NOW + 300), Some(NOW + 3_300));
    let won = |claude: PoolFacts, codex: PoolFacts, style| {
        let mut w = builder();
        (w.pools, w.style) = (vec![claude, codex], style);
        w.place.lead_pool = Some(p("codex:own"));
        w.model(&row("code"))
    };
    let codex = || week("codex:own", 60, late, Fresh);
    let (opus, astra) = ("opus", "gpt-6-astra");
    for (style, wins) in [
        (Balanced, opus),
        (QualityBoost, opus),
        (Save, opus),
        (AllPlans, opus),
        // The user keeps the work on the plan of the Lead.
        (OnePlan, astra),
    ] {
        let claude = week("claude:own", 60, early, Fresh);
        assert_eq!(won(claude, codex(), style), wins, "{style:?}");
    }
    for (claude, why) in [
        (week("claude:own", 9, early, Fresh), "not enough left"),
        (week("claude:own", 60, None, Fresh), "no reset is known"),
        (week("claude:own", 60, early, Stale), "old numbers"),
        (week("claude:own", 60, Some(NOW - 1), Fresh), "in the past"),
        (week("claude:own", 60, late, Fresh), "the same moment"),
    ] {
        assert_eq!(won(claude, codex(), Balanced), astra, "{why}");
    }
    // The 5-hour window is a gate only: its own reset does not count, and nearly empty it lets the other plan go first.
    let mut short = week("claude:own", 60, Some(NOW + 9_000), Fresh);
    short.windows[0].resets_at = Some(NOW + 60);
    assert_eq!(won(short, codex(), Balanced), astra);
    let mut empty = week("claude:own", 60, early, Fresh);
    empty.windows[0].left_pct = Some(19);
    assert_eq!(won(empty, codex(), Balanced), astra);
}

#[test]
fn reset_decides_in_the_fallback_and_never_over_the_users_order_of_rules() {
    let mut w = builder();
    w.pools = vec![
        week("claude:own", 60, Some(NOW + 300), Freshness::Fresh),
        week("codex:own", 60, Some(NOW + 3_300), Freshness::Fresh),
    ];
    assert_eq!(w.model(&rows::order()), "opus");
    let why = w.by(&row("code")).unwrap().stamp.why;
    assert!(why.contains("weekly resets in 5 min"), "{why}");
    // A pin and the other maker come before the reset.
    w.asked.pin.harness = Some(h("codex"));
    assert_eq!(w.model(&row("code")), "gpt-6-astra");
    let mut review = reviewing("anthropic");
    review.pools = w.pools.clone();
    assert_eq!(review.model(&row("review")), "gpt-6-astra");
    // Without a row nothing changes.
    w.asked.pin.harness = None;
    let before = w.choose().unwrap().stamp;
    assert!(!before.why.contains("resets"), "{}", before.why);
}

/// Antigravity names its window of five hours `gemini-5h`. Only a row reads such a name: without one, the order is today's.
#[test]
fn named_window_of_hours_is_a_gate_only_with_a_row() {
    let mut w = builder();
    (w.style, w.asked.level) = (Style::Balanced, Some(Level::Deep));
    let (early, late) = (Some(NOW + 300), Some(NOW + 3_300));
    let mut claude = week("claude:own", 60, early, Freshness::Fresh);
    (claude.windows).push(window("opus-5h", 19, Freshness::Fresh));
    w.pools = vec![claude, week("codex:own", 60, late, Freshness::Fresh)];
    let today = w.choose().unwrap().stamp;
    assert_eq!(today.model.as_deref(), Some("opus"), "{}", today.why);
    assert_eq!(w.model(&row("code")), "gpt-6-astra");
}

#[test]
fn account_off_for_auto_leaves_the_other_models_of_the_row() {
    let mut w = builder();
    w.pools[1].auto = false;
    assert_eq!(w.model(&row("code")), "opus");
}

#[test]
fn codex_model_that_is_not_listed_is_no_candidate() {
    let w = builder();
    let code = row("code");
    let table = Table {
        row: Some(&code),
        ..Default::default()
    };
    let got = w.choose_from(&table).unwrap();
    assert_eq!(got.stamp.model.as_deref(), Some("opus"));
    assert!(got.rejected.iter().any(|r| r.codes == ["not_listed"]));
}

#[test]
fn review_row_skips_the_builders_maker() {
    assert_eq!(reviewing("anthropic").model(&row("review")), "gpt-6-astra");
    assert_eq!(reviewing("openai").model(&row("review")), "opus");
}

#[test]
fn security_review_waits_without_another_maker() {
    let mut w = reviewing("anthropic");
    w.pools = vec![pool("claude:own", 80)];
    let refused = w.by(&row("security_review")).unwrap_err();
    assert_eq!(refused.code, "same_maker");
    assert!(refused.message.contains("security_review"), "{refused:?}");
    // The switch does not count for this row, so the text must not offer it.
    assert!(!refused.message.contains("turn off"), "{refused:?}");
}

#[test]
fn reviewer_is_never_below_the_builder() {
    let mut w = reviewing("anthropic");
    w.asked.level = Some(Level::Light);
    let stamp = w.by(&row("review")).unwrap().stamp;
    assert_eq!(stamp.level.as_deref(), Some(Level::Deep.word()));
    assert_eq!(stamp.effort.as_deref(), Some("high"));
}

#[test]
fn asked_thinking_level_never_lowers_a_review_or_security() {
    let mut w = builder();
    for (asked, code, security) in [
        ("medium", "medium", "high"),
        ("xhigh", "xhigh", "xhigh"),
        ("a new word", "a new word", "high"),
    ] {
        w.asked.effort = Some(asked.into());
        let effort = |id| w.by(&row(id)).unwrap().stamp.effort.unwrap();
        assert_eq!(effort("code"), code);
        assert_eq!(effort("security"), security);
    }
}

#[test]
fn project_pin_wins_over_the_row() {
    let mut w = builder();
    w.asked.pin.harness = Some(h("codex"));
    assert_eq!(w.model(&row("screens")), "gpt-6-astra");
    // No Codex model in this row: the level cell of Codex, as without the table.
    let web = w.by(&row("web")).unwrap().stamp;
    assert_eq!((web.model, web.effort.as_deref()), (None, Some("low")));
}

#[test]
fn pinned_small_model_never_does_security() {
    let only = |id| changed(id, json!({"models": [model("codex", "astra")]}));
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    w.asked.pin.harness = Some(h("claude"));
    // Light is Haiku, Deep is Opus.
    let refused = w.by(&only("security")).unwrap_err();
    assert_eq!(refused.rejected[0].codes, ["not_strong"]);
    assert_eq!(w.model(&only("code")), "haiku");
    w.asked.level = Some(Level::Deep);
    assert_eq!(w.model(&only("security")), "opus");
    // The model that a user wrote into the role stays, whatever it is.
    w.role.model = Some("sonnet".into());
    assert_eq!(w.model(&only("security")), "sonnet");
}

#[test]
fn pinned_small_model_never_does_research() {
    let research = |agent, name| changed("research", json!({"models": [model(agent, name)]}));
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    w.asked.pin.harness = Some(h("claude"));
    let waits = research("codex", "astra");
    assert_eq!(w.by(&waits).unwrap_err().rejected[0].codes, ["not_strong"]);
    w.asked.level = Some(Level::Deep);
    assert_eq!(w.model(&waits), "opus");
    // A model that the user put into the row is the user's choice.
    w.asked.level = Some(Level::Light);
    assert_eq!(w.model(&research("claude", "haiku")), "haiku");
}

#[test]
fn used_up_fable_window_stops_fable_only() {
    let models = json!([model("claude", "fable"), model("claude", "opus")]);
    let screens = changed("screens", json!({ "models": models }));
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    assert_eq!(w.model(&screens), "fable");
    let used_up = window("weekly_fable", 0, Freshness::Exhausted);
    w.pools[0].windows.push(used_up);
    let got = w.by(&screens).unwrap();
    assert_eq!(got.stamp.model.as_deref(), Some("opus"));
    assert_eq!(got.rejected[0].codes, ["exhausted"]);
}

#[test]
fn old_levels_keep_todays_fable_result() {
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    let used_up = window("weekly_fable", 0, Freshness::Exhausted);
    w.pools[0].windows.push(used_up);
    w.role.model = Some("fable".into());
    let stamp = w.choose().unwrap().stamp;
    assert_eq!((stamp.model.as_deref(), stamp.level), (Some("fable"), None));
}

#[test]
fn seat_that_goes_on_with_fable_keeps_its_level() {
    let mut w = reviewing("openai");
    w.pools = vec![pool("claude:own", 80)];
    w.role.model = Some("fable".into());
    w.asked.level = Some(Level::Deep);
    let models = json!([model("claude", "fable")]);
    let review = changed("review", json!({ "models": models }));
    assert_eq!(w.model(&review), "fable");
    assert_eq!(w.choose().unwrap_err().rejected[0].codes, ["below_floor"]);
}

#[test]
fn avoid_holds_for_the_level_cells() {
    let mut w = builder();
    w.asked.level = Some(Level::Deep);
    let by = |w: &World, avoid: &str| {
        w.choose_from(&Table {
            avoid: &[avoid.to_string()],
            ..Default::default()
        })
        .unwrap()
        .stamp
        .harness
    };
    assert_eq!(by(&w, "claude/opus"), h("codex"));
    // Codex picks its own model here, so it could be the one to avoid.
    assert_eq!(by(&w, "codex/astra"), h("claude"));
    w.asked.level = Some(Level::Light);
    assert_eq!(by(&w, "claude/opus"), h("claude"));
}

#[test]
fn waiting_rows_never_use_openrouter() {
    let mut w = builder();
    let paid = PoolFacts {
        billing: Billing::Metered,
        ..pool("codex:api", 90)
    };
    w.pools = vec![paid];
    w.overflow = Some(OverflowFacts {
        config: None,
        available_micro_usd: None,
        pool: p("codex:api"),
        harness: h("codex"),
        per_run_micro_usd: 2_000_000,
        per_day_micro_usd: 10_000_000,
        spent_micro_usd: 0,
        reserved_micro_usd: 0,
    });
    assert!(w.choose().is_ok());
    let refused = w.by(&row("research")).unwrap_err();
    assert!(refused.rejected.is_empty());
    assert!(refused.message.contains("research"), "{refused:?}");
}

/// A bot with a model of its own that may do each role here. Without `tags` nothing says that it fits this one.
fn bot_with(id: &str, agent: &str, model: &str, tags: &[&str]) -> BotFacts {
    let mut bot = bot(id);
    bot.harness = h(agent);
    bot.pinned = Some((model.into(), None));
    bot.delegation.roles = vec!["Builder".into(), "Reviewer".into()];
    bot.delegation.tags = tags.iter().map(|tag| tag.to_string()).collect();
    bot
}

#[test]
fn bot_that_nobody_asked_for_does_no_waiting_work_with_another_model() {
    for id in ["review", "security", "security_review", "research"] {
        let mut w = builder();
        w.bots = vec![
            bot_with("sol", "codex", "gpt-6.1-sol", &[]),
            bot_with("haiku", "claude", "haiku", &[]),
        ];
        let got = w.by(&row(id)).unwrap();
        assert_eq!(got.stamp.bot, None, "{id}");
        assert!(got.ranked.iter().all(|c| c.key.bot.is_none()), "{id}");
        // No model of the row can work: the work waits, and the bot does not take it.
        w.pools = vec![pool("codex:own", 60)];
        let opus = changed(id, json!({"models": [model("claude", "opus")]}));
        assert!(w.by(&opus).is_err(), "{id}");
    }
}

#[test]
fn bot_that_the_user_tagged_or_named_comes_after_the_row() {
    let mut w = builder();
    w.bots = vec![bot_with("sol", "codex", "gpt-6.1-sol", &["review"])];
    let security = row("security");
    let got = w.by(&security).unwrap();
    assert_eq!(got.stamp.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(got.ranked.last().unwrap().key.bot.as_deref(), Some("sol"));
    // The user names this bot for the start, with or without a tag.
    w.bots[0].delegation.tags.clear();
    w.asked.pin.bot = Some("sol".into());
    assert_eq!(w.model(&security), "gpt-6.1-sol");
}

/// Work with a fallback goes to the fallback, not to a bot that nobody asked for.
#[test]
fn bot_that_nobody_asked_for_does_not_come_before_the_fallback() {
    for id in ["code", "small", "stuck"] {
        let mut w = builder();
        w.pools = vec![pool("claude:own", 90)];
        w.bots = vec![bot_with("haiku", "claude", "haiku", &[])];
        let astra = changed(id, json!({"models": [model("codex", "astra")]}));
        let got = w.by(&astra).map(|d| d.stamp.bot);
        assert!(got.is_err(), "{id}: {got:?}");
    }
}

/// More room, a better plan or another agent never lifts a model over the models of the row.
#[test]
fn bot_outside_the_row_ranks_after_the_row() {
    let mut w = builder();
    w.pools = vec![pool("claude:own", 90), pool("codex:own", 5)];
    w.bots = vec![bot_with("haiku", "claude", "haiku", &[])];
    // Nothing comes after this row, so the bot stays as the last one.
    let astra = changed("other", json!({"models": [model("codex", "astra")]}));
    let got = w.by(&astra).unwrap();
    assert_eq!(got.stamp.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(got.ranked[1].key.bot.as_deref(), Some("haiku"));
}

#[test]
fn bot_with_a_later_model_of_the_row_does_not_go_first() {
    let mut w = builder();
    w.pools = vec![pool("claude:own", 80)];
    w.bots = vec![bot_with("fable", "claude", "fable", &[])];
    let models = json!([
        model("codex", "astra"),
        model("claude", "opus"),
        model("claude", "fable")
    ]);
    let stamp = w.by(&changed("code", json!({ "models": models })));
    let stamp = stamp.unwrap().stamp;
    assert_eq!((stamp.model.as_deref(), stamp.bot), (Some("opus"), None));
}

/// The user named Opus for the Reviewer, and the row has Opus. Nobody asked for a level; the builder ran at Deep.
#[test]
fn rows_breaker_named_model_of_the_row_passes_the_review_floor() {
    let mut w = reviewing("openai");
    w.pools = vec![pool("claude:own", 80)];
    w.role.model = Some("opus".into());
    w.asked.level = Some(Level::Standard);
    let today = w.choose().unwrap().stamp;
    assert_eq!(today.model.as_deref(), Some("opus"));
    let got = w.by(&row("review"));
    assert!(got.is_ok(), "{:?}", got.unwrap_err().rejected);
}

/// An Antigravity reviewer: the first model of the row must count as a model of its real maker.
#[test]
fn rows_breaker_antigravity_model_of_the_row_can_review() {
    let agent = "acp:antigravity";
    let mut w = reviewing("anthropic");
    w.role.harness = h(agent);
    w.asked.pin.harness = Some(h(agent));
    w.harnesses = vec![harness(agent)];
    w.pools = vec![PoolFacts {
        harnesses: vec![h(agent)],
        ..pool(agent, 70)
    }];
    let got = w.by(&row("review"));
    assert!(got.is_ok(), "{:?}", got.unwrap_err().rejected);
    // The newest listed model of the family. Without a list nobody knows which model would run.
    assert_eq!(got.unwrap().stamp.model.as_deref(), Some("gemini-4-neon"));
    let review = row("review");
    let unknown = Table {
        row: Some(&review),
        ..Default::default()
    };
    let refused = w.choose_from(&unknown).unwrap_err();
    let codes: Vec<_> = refused.rejected.iter().map(|r| &r.codes).collect();
    let named = |codes: &&Vec<String>| codes.iter().any(|code| code == "not_listed");
    assert!(!codes.is_empty() && codes.iter().all(named), "{codes:?}");
}
