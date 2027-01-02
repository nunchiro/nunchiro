//! The one router: which harness, model, pool, machine and hat a role's seat runs on. Pure: no I/O and no clock
//! (`Ask.now_ms` is the caller's), and the same facts in another order give the same answer.
//!
//! Four steps. Every candidate is listed; each hard rule that fails is recorded by its closed code and removes the
//! candidate; the rest are ranked by 11 keys, smaller first; the best one is the decision, and no survivor is a
//! refusal that says why.
use super::facts::{Ask, BotFacts, Facts, HarnessFacts, ModelFacts, Pin, PoolFacts, Style};
use super::makers::{binds, level_by_effort, level_of, maker_of, reserve_pct};
use super::pace::PaceForecast;
use super::rows;
use crate::accounts::SignedIn;
use crate::machines::place::{Candidate, MachineRef};
use crate::team::Level;
use crate::usage::pools::{WindowFacts, headroom};
use nunchiro_safety::authority::{self, Authority};
use nunchiro_vocab::{Billing, Freshness, Harness, Maker, PoolId, RouteLine, RouteStamp};

/// Under this many points left, a pool goes after every plan with more room, whatever the style and however fresh
/// its numbers are (`low_headroom`).
pub const LOW_HEADROOM: u8 = 10;
/// A pool whose quota was never seen takes at most this many running seats until an observation arrives.
pub const UNKNOWN_SEATS: u32 = 1;
const LOCAL: &str = "local";
/// The codes that mean "out of room for now": only these have a moment the candidate comes back.
const QUOTA: [&str; 3] = ["exhausted", "cooldown", "unknown_busy"];

/// One candidate, and the stable order of step 1.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CandKey {
    pub pool: PoolId,
    pub harness: Harness,
    pub model: Option<String>,
    /// `local` or the machine's alias.
    pub machine: String,
    pub bot: Option<String>,
}

/// A candidate that passed every hard rule, with what ranked it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cand {
    pub key: CandKey,
    pub effort: Option<String>,
    pub maker: Maker,
    pub billing: Billing,
    pub level: Option<Level>,
    pub freshness: Freshness,
    /// Points left on the window that binds it, after the seats already running on its subscription.
    pub headroom_pct: u8,
    /// What lowered it without removing it: `provider_unverified`, `low_headroom`.
    pub demoted_by: Vec<&'static str>,
    /// Rank keys 1 to 10, smaller first. Key 11 is `key`.
    pub rank: [u32; 10],
}

/// A candidate a hard rule removed, with every code that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub effort: Option<String>,
    pub cand: CandKey,
    pub codes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecision {
    pub stamp: RouteStamp,
    /// The authority the seat starts with: the meet of role, place, starter, hat and the seat it follows.
    pub authority: Authority,
    /// Every candidate that passed, best first.
    pub ranked: Vec<Cand>,
    pub rejected: Vec<Rejected>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRefusal {
    /// A closed refusal code for quota, paid capacity, provider or authority.
    pub code: &'static str,
    pub message: String,
    /// When a plan's window resets or a cooldown ends, where one is known.
    pub retry_at_ms: Option<u64>,
    pub rejected: Vec<Rejected>,
}

struct Ctx<'a> {
    ask: &'a Ask<'a>,
    facts: &'a Facts<'a>,
    table: &'a Table<'a>,
    /// The harness to prefer: of the first model of the row that this Mac offers, else the role's own.
    first: &'a str,
    pin: Pin,
    owner_pin: bool,
    /// The level no seat that does not write opens below.
    floor: Option<Level>,
}

struct Row<'a> {
    hat: Option<&'a BotFacts>,
    harness: &'a HarnessFacts,
    model: ModelFacts,
    /// The place of the model in the row of the table.
    place: u32,
    pool: &'a PoolFacts,
    machine: &'a Candidate,
    machine_rank: usize,
}

/// One model to judge, with the code when the table already removes it.
struct Pick {
    model: ModelFacts,
    place: u32,
    code: Option<&'static str>,
}

/// What the machine a candidate runs on says about its harness.
struct Provider<'a> {
    billing: Billing,
    fingerprint: Option<&'a str>,
    unverified: bool,
    /// The pool's windows describe this machine's account too.
    shared: bool,
}

struct Room<'a> {
    left: u8,
    freshness: Freshness,
    in_flight: u32,
    retry_ms: Option<u64>,
    tight: Option<&'a WindowFacts>,
    /// The fullest use of the week that binds the model, when its numbers are fresh and its reset is still to come.
    week: Option<(&'a WindowFacts, i64)>,
}

/// One candidate after step 2: passed, or removed with the moment it may come back.
enum Judged {
    Pass(Box<Passed>),
    Out(Rejected, Option<u64>),
}

struct Passed {
    cand: Cand,
    authority: Authority,
    why: String,
    bot_rev: Option<String>,
    base: u32,
    low_5h: bool,
    in_flight: u32,
    /// When the week resets, in epoch seconds. Not known counts as the last one.
    resets: u32,
}

fn label(machine: &MachineRef) -> String {
    match machine {
        MachineRef::Local => LOCAL.to_string(),
        MachineRef::Alias { alias } => alias.clone(),
    }
}

/// The pin in force: what this start asked, then the place's pin, then a pinned role's own harness and model.
fn pin_of(ask: &Ask) -> Pin {
    let (asked, place) = (&ask.asked.pin, &ask.place.pin);
    let mut pin = Pin {
        harness: asked.harness.clone().or(place.harness.clone()),
        model: asked.model.clone().or(place.model.clone()),
        pool: asked.pool.clone().or(place.pool.clone()),
        bot: asked.bot.clone().or(place.bot.clone()),
        machine: asked.machine.clone().or(place.machine.clone()),
    };
    if ask.role.pinned {
        pin.harness = pin.harness.or(Some(ask.role.harness.clone()));
        pin.model = pin.model.or(ask.role.model.clone());
    }
    pin
}

/// The asked level, before the floor raises it.
fn wanted(ask: &Ask) -> Level {
    ask.asked
        .level
        .or(ask.role.level)
        .unwrap_or(Level::Standard)
}

/// A hat's pinned model, an owner's pinned model and the role's own model keep their name; their level comes from
/// the closed table, so the floor can judge them.
fn named_model(ctx: &Ctx, hat: Option<&BotFacts>, harness: &HarnessFacts) -> Option<ModelFacts> {
    let (ask, name) = (ctx.ask, &harness.harness);
    // In a row the level is the size of the work, not the model family, so a seat that goes on keeps its level.
    let in_row = |model: &str| (ctx.table.row).is_some_and(|row| row.has(name.as_str(), model));
    let named = |model: &str, effort: Option<String>| ModelFacts {
        level: if in_row(model) {
            Some(size(ctx))
        } else {
            level_of(name, Some(model), effort.as_deref())
        },
        model: Some(model.to_string()),
        effort,
    };
    let effort = || ask.asked.effort.clone().or(ask.role.effort.clone());
    if let Some((model, effort)) = hat.and_then(|bot| bot.pinned.as_ref()) {
        return Some(named(model, effort.clone()));
    }
    // A pinned model belongs to the pinned harness: on another harness it names nothing.
    let pinned_here = ctx.pin.harness.as_ref().is_none_or(|pinned| pinned == name);
    let own = ask.role.model.as_ref();
    (ctx.pin.model.as_ref().filter(|_| pinned_here))
        .or(own.filter(|_| *name == ask.role.harness))
        .map(|model| named(model, effort()))
}

/// The models one hat on one harness could run: a named one, the models of the row for this agent, or the level cell.
fn picks(ctx: &Ctx, hat: Option<&BotFacts>, harness: &HarnessFacts, pool: &PoolFacts) -> Vec<Pick> {
    let one = |model, code| {
        vec![Pick {
            model,
            place: 0,
            code,
        }]
    };
    let agent = harness.harness.as_str();
    if let Some(model) = named_model(ctx, hat, harness) {
        let bot = hat.filter(|bot| bot.pinned.is_some());
        let (Some(row), Some(bot)) = (ctx.table.row, bot) else {
            return one(model, None);
        };
        let inside = row.place(agent, model.model.as_deref().unwrap_or_default());
        let wanted = tags_match(bot, ctx) || ctx.pin.bot.as_ref() == Some(&bot.id);
        // Behind every other row stands a fallback, or the work waits. Both come before a bot that nobody asked for.
        if inside.is_none() && row.id != "other" && !wanted {
            return vec![];
        }
        let place = inside.unwrap_or(row.models.len()) as u32;
        let code = None;
        return vec![Pick { model, place, code }];
    }
    let cell = level_model(ctx, harness, pool);
    if ctx.facts.overflow.is_some_and(|o| o.pool == pool.id) {
        return one(cell, None);
    }
    let avoid =
        |model: Option<&str>| rows::avoids(ctx.table.avoid, agent, model).then_some("avoid");
    let Some(row) = ctx.table.row else {
        let code = avoid(cell.model.as_deref());
        return one(cell, code);
    };
    let picks: Vec<_> = (row.models.iter().zip(0..))
        .filter(|(model, _)| model.agent == agent)
        .map(|(model, place)| {
            let known = offered(ctx.table, model);
            let level = size(ctx);
            let asked = ctx.ask.asked.effort.as_deref();
            Pick {
                code: match &known {
                    None => Some("not_listed"),
                    Some(name) => avoid(Some(name)),
                },
                model: ModelFacts {
                    effort: row.thinking(&model.model, level, asked),
                    level: Some(level),
                    model: known.or_else(|| Some(model.model.clone())),
                },
                place,
            }
        })
        .collect();
    // A project names only the agent. When the row has no model of that agent, its level cell counts, but work that
    // waits for its own models does not go to a small one.
    if picks.is_empty() && ctx.pin.harness.as_ref() == Some(&harness.harness) {
        let model = cell.model.as_deref();
        let weak = row.waits() && !rows::strong(agent, model);
        let code = weak.then_some("not_strong").or(avoid(model));
        return one(cell, code);
    }
    picks
}

/// The model name to start. None: the agent does not list the model, or no list of it is known.
fn offered(table: &Table, model: &rows::Model) -> Option<String> {
    let listed = match model.agent.as_str() {
        "codex" => table.codex,
        rows::ANTIGRAVITY => table.antigravity,
        _ => return Some(model.model.clone()),
    };
    rows::resolve(&model.model, listed)
}

/// The size of the work: the asked level, raised to the floor.
fn size(ctx: &Ctx) -> Level {
    let want = wanted(ctx.ask);
    ctx.floor.map_or(want, |floor| floor.max(want))
}

/// The level cell of the size, or the owner's paid model.
fn level_model(ctx: &Ctx, harness: &HarnessFacts, pool: &PoolFacts) -> ModelFacts {
    let (ask, name) = (ctx.ask, &harness.harness);
    let level = size(ctx);
    if let Some(config) = ctx
        .facts
        .overflow
        .filter(|o| o.pool == pool.id)
        .and_then(|o| o.config.as_ref())
    {
        return ModelFacts {
            model: Some(config.model(level).into()),
            level: Some(level),
            effort: ask.asked.effort.clone(),
        };
    }
    let cell = harness
        .models
        .iter()
        .filter(|m| m.level == Some(level))
        .min_by(|a, b| (&a.model, &a.effort).cmp(&(&b.model, &b.effort)));
    let model = cell.and_then(|c| c.model.clone());
    // Where the effort is the level, an asked effort names the level the seat would run at: the floor judges that
    // one, never the cell the floor raised.
    let level = match ask.asked.effort.as_deref() {
        Some(effort) if level_by_effort(name) => level_of(name, model.as_deref(), Some(effort)),
        _ => Some(level),
    };
    ModelFacts {
        model,
        effort: ask
            .asked
            .effort
            .clone()
            .or(cell.and_then(|c| c.effort.clone())),
        level,
    }
}

impl Row<'_> {
    fn key(&self) -> CandKey {
        CandKey {
            pool: self.pool.id.clone(),
            harness: self.harness.harness.clone(),
            model: self.model.model.clone(),
            machine: label(&self.machine.machine),
            bot: self.hat.map(|bot| bot.id.clone()),
        }
    }

    fn local(&self) -> bool {
        self.machine.machine.is_local()
    }
}

fn pin_codes(ctx: &Ctx, key: &CandKey, codes: &mut Vec<String>) {
    let pin = &ctx.pin;
    let other = pin.harness.as_ref().is_some_and(|h| *h != key.harness)
        || pin
            .model
            .as_ref()
            .is_some_and(|m| Some(m) != key.model.as_ref())
        || pin.pool.as_ref().is_some_and(|p| *p != key.pool)
        || pin
            .bot
            .as_ref()
            .is_some_and(|b| Some(b) != key.bot.as_ref())
        || pin.machine.as_ref().is_some_and(|m| *m != key.machine);
    if other {
        codes.push("pinned_elsewhere".into());
    }
}

/// Installed and signed in, on the machine the seat would run on. This Mac is judged by the pool's own facts.
/// Another Mac is judged by what its own core sent. A core that sent nothing verified nothing: its sign-in and
/// billing are unknown, this pool's windows say nothing about it, and unknown billing counts as paid.
fn provider<'a>(ctx: &Ctx<'a>, row: &Row<'a>, codes: &mut Vec<String>) -> Provider<'a> {
    let pool = row.pool;
    let mut out = Provider {
        billing: pool.billing,
        fingerprint: pool.fingerprint.as_deref(),
        unverified: false,
        shared: true,
    };
    let mut signed_in = pool.signed_in;
    if !row.local() {
        let ads = ctx
            .facts
            .ads
            .iter()
            .find(|(machine, ads)| *machine == row.machine.machine && !ads.is_empty());
        match ads.map(|(_, ads)| {
            ads.iter()
                .find(|ad| ad.harness == row.harness.harness.as_str())
        }) {
            None => {
                out.unverified = true;
                out.billing = match pool.billing {
                    Billing::Metered => Billing::Metered,
                    _ => Billing::Unknown,
                };
                signed_in = SignedIn::Unknown;
                out.fingerprint = None;
                out.shared = false;
            }
            Some(None) => codes.push("no_provider".into()),
            Some(Some(ad)) => {
                signed_in = ad.signed_in;
                // Plan only when this Mac and the other one both found a plan: either doubt makes it paid.
                out.billing = match (pool.billing, ad.billing) {
                    (Billing::Plan, Billing::Plan) => Billing::Plan,
                    (Billing::Metered, _) | (_, Billing::Metered) => Billing::Metered,
                    _ => Billing::Unknown,
                };
                out.fingerprint = ad.fingerprint.as_deref();
                // Two known fingerprints that differ are two subscriptions: this pool's windows say nothing here.
                out.shared = match (pool.fingerprint.as_deref(), out.fingerprint) {
                    (Some(here), Some(there)) => here == there,
                    _ => true,
                };
            }
        }
    }
    if signed_in == SignedIn::No {
        codes.push("signed_out".into());
    }
    if row.local() && (!row.harness.folder_trusted || !pool.folder_trusted) {
        codes.push("folder_untrusted".into());
    }
    if !pool.auto && ctx.pin.pool.as_ref() != Some(&pool.id) {
        codes.push("not_auto".into());
    }
    out
}

/// Unknown billing counts as paid. Paid capacity requires a local owner-directed move
/// or the preselected local overflow account with room in its cap.
fn money_codes(ctx: &Ctx, row: &Row, billing: Billing, codes: &mut Vec<String>) {
    // A named local adapter uses no managed account. Never infer this from Auto membership.
    let h = &row.harness.harness;
    if billing == Billing::Unknown
        && row.local()
        && h.as_str().starts_with("acp:")
        && row.pool.id.as_str() == h.as_str()
        && ctx.ask.asked.pin.harness.as_ref() == Some(h)
        && ctx.ask.asked.pin.pool.as_ref() == Some(&row.pool.id)
    {
        return;
    }
    if row.pool.id.as_str().starts_with("openrouter:") {
        let code = if !row.local() {
            Some("metered_local_only")
        } else {
            ctx.facts
                .overflow
                .map_or(Some("overflow_off"), |o| o.refusal(row.pool))
        };
        codes.extend(code.map(String::from));
        return;
    }
    if ctx.ask.asked.owner_move
        && row.local()
        && ctx.ask.asked.pin.pool.as_ref() == Some(&row.pool.id)
        && ctx.ask.asked.pin.harness.as_ref() == Some(h)
    {
        return;
    }
    if billing == Billing::Plan {
        return;
    }
    if !row.local() {
        codes.push("metered_local_only".into());
    }
    let code = match ctx.facts.overflow {
        None => Some("overflow_off"),
        Some(o) if o.per_run_micro_usd == 0 && o.per_day_micro_usd == 0 => Some("overflow_off"),
        Some(o) if o.pool != row.pool.id || o.harness != row.harness.harness => Some("metered"),
        Some(o)
            if o.per_day_micro_usd > 0
                && o.spent_micro_usd.saturating_add(o.reserved_micro_usd)
                    >= o.per_day_micro_usd =>
        {
            Some("overflow_spent")
        }
        Some(_) => None,
    };
    codes.extend(code.map(String::from));
}

/// What is left on the windows that bind this model, after the seats already running on the same subscription.
/// An exhausted window removes the candidate whatever the account's own overage setting says.
fn room<'a>(ctx: &Ctx<'a>, row: &Row<'a>, seat: &Provider, codes: &mut Vec<String>) -> Room<'a> {
    let model = row.model.model.as_deref();
    let bound: Vec<&WindowFacts> = row
        .pool
        .windows
        .iter()
        .filter(|w| seat.shared && (binds(&w.key, model) || fable_window(ctx, &w.key, model)))
        .collect();
    let seen = headroom(bound.iter().copied());
    let in_flight = ctx.facts.in_flight.count(&row.pool.id, seat.fingerprint);
    let held = u32::from(reserve_pct(row.model.level.unwrap_or(Level::Standard))) * in_flight;
    let left = u32::from(seen.usable_pct()).saturating_sub(held);
    let mut retry_ms = None;
    if seen.freshness == Freshness::Exhausted {
        codes.push("exhausted".into());
        retry_ms = seen
            .retry_at
            .and_then(|at| u64::try_from(at).ok())
            .map(|at| at.saturating_mul(1000));
    }
    if matches!(seen.freshness, Freshness::Fresh | Freshness::Stale) && left == 0 && held > 0 {
        codes.push("unknown_busy".into());
    }
    if seen.freshness == Freshness::Unknown
        && in_flight >= UNKNOWN_SEATS
        && !row.pool.id.as_str().starts_with("openrouter:")
    {
        codes.push("unknown_busy".into());
    }
    let cooling = ctx
        .facts
        .cooldowns
        .iter()
        .filter(|c| c.pool == row.pool.id && c.until_ms > ctx.ask.now_ms)
        .filter(|c| match (&c.family, model) {
            (Some(family), Some(model)) => model.contains(family.as_str()),
            _ => true,
        })
        .map(|c| c.until_ms)
        .max();
    if let Some(until) = cooling {
        codes.push("cooldown".into());
        retry_ms = retry_ms.max(Some(until));
    }
    let now = i64::try_from(ctx.ask.now_ms / 1000).unwrap_or(i64::MAX);
    let week = (bound.iter().copied())
        .filter(|w| !short_window(&w.key))
        .min_by_key(|w| (w.left_pct, std::cmp::Reverse(w.resets_at)))
        .filter(|w| w.freshness == Freshness::Fresh)
        .and_then(|w| Some((w, w.resets_at.filter(|at| *at > now)?)));
    Room {
        week,
        left: u8::try_from(left).unwrap_or(u8::MAX),
        freshness: seen.freshness,
        in_flight,
        retry_ms,
        tight: bound
            .into_iter()
            .filter(|w| w.left_pct.is_some())
            .min_by(|a, b| (a.left_pct, &a.key).cmp(&(b.left_pct, &b.key))),
    }
}

/// A window of hours. Only what is left of a week is lost at its reset.
fn short_window(key: &str) -> bool {
    key == "session" || key.ends_with("-5h")
}

/// `binds` does not know this family, and its answer must stay for a choice without a row.
fn fable_window(ctx: &Ctx, key: &str, model: Option<&str>) -> bool {
    ctx.table.row.is_some() && key.contains("fable") && model.is_some_and(|m| m.contains("fable"))
}

/// The rules a role's attributes set: the review floor, and a verdict seat that is neither a writer's bot nor a
/// continuation of a writing session.
fn role_codes(ctx: &Ctx, row: &Row, codes: &mut Vec<String>) {
    let (role, task) = (ctx.ask.role, ctx.ask.task);
    // A level that is not known counts as the lowest: a pinned model never passes the floor by being unnamed.
    if ctx
        .floor
        .is_some_and(|floor| row.model.level.unwrap_or(Level::Light) < floor)
    {
        codes.push("below_floor".into());
    }
    if !role.verdict {
        return;
    }
    if ctx.ask.place.different_maker {
        let maker = maker_of(
            &row.harness.harness,
            row.model.model.as_deref(),
            &row.pool.id,
            row.harness.declared_maker.as_deref(),
        );
        if ctx
            .ask
            .task
            .writers
            .iter()
            .any(|w| !maker.differs_from(&w.maker))
        {
            codes.push("same_maker".into());
        }
    }
    if row.hat.is_some_and(|bot| {
        task.writers
            .iter()
            .any(|w| w.bot.as_deref() == Some(bot.id.as_str()))
    }) {
        codes.push("same_bot".into());
    }
    if ctx
        .ask
        .asked
        .follows
        .iter()
        .any(|session| task.writers.iter().any(|w| w.session == *session))
    {
        codes.push("own_lineage".into());
    }
}

/// The hat rules, then the authority the seat would start with. A bot is a ceiling only.
fn hat_codes(ctx: &Ctx, row: &Row, codes: &mut Vec<String>) -> Option<Authority> {
    let (ask, role) = (ctx.ask, ctx.ask.role);
    if let Some(bot) = row.hat {
        let grant = &bot.delegation;
        let listed = grant.roles.contains(&role.name) || tags_match(bot, ctx);
        let rules = [
            (bot.home, "home_bot"),
            (bot.private, "private_bot"),
            (bot.lead, "lead_bot"),
            (!grant.enabled || !listed, "not_delegated"),
            (grant.enabled && !grant.soul_ok, "soul_changed"),
            (
                bot.needs_mcp
                    && row.harness.harness.as_str().starts_with("acp:")
                    && !row.harness.isolation_proved,
                "mcp_not_isolated",
            ),
        ];
        codes.extend(
            rules
                .iter()
                .filter(|(hit, _)| *hit)
                .map(|(_, code)| code.to_string()),
        );
        let mut refusals = bot.refusals.clone();
        refusals.sort();
        refusals.dedup();
        codes.extend(refusals.iter().map(|r| r.code().to_string()));
    }
    let met = authority::meet(
        ask.slot,
        ask.place_authority,
        ask.parent,
        row.hat.map(|bot| &bot.authority),
        ask.prior,
        row.hat.map_or(&[][..], |bot| &bot.skill_ceilings),
        ask.need,
    );
    if met.is_err() {
        codes.push("authority_short".into());
    }
    met.ok()
}

fn tags_match(bot: &BotFacts, ctx: &Ctx) -> bool {
    bot.delegation
        .tags
        .iter()
        .any(|tag| ctx.ask.role.tags.contains(tag))
}

/// Rank key 2. A verdict seat prefers another known maker than the latest writer's; an unknown maker is neither
/// the same nor another, so it ranks last.
fn maker_key(ctx: &Ctx, maker: &Maker) -> u32 {
    let ask = ctx.ask;
    match ask.task.latest_maker() {
        Some(writer) if ask.role.verdict && ask.place.cross_maker => {
            if maker.differs_from(writer) {
                0
            } else if maker.matches(writer) {
                1
            } else {
                2
            }
        }
        _ => 0,
    }
}

fn pace_of<'a>(ctx: &'a Ctx<'a>, pool: &PoolId, billing: Billing) -> Option<&'a PaceForecast> {
    if billing != Billing::Plan {
        return None;
    }
    ctx.facts
        .pace
        .iter()
        .find(|(id, f)| id == pool && f.verified_plan)
        .map(|(_, f)| f)
}

/// Monotonic penalty in `0..=2000` (higher surplus -> smaller rank key, 0.1-pt resolution).
fn surplus_penalty(surplus: f64) -> u32 {
    let clamped = surplus.clamp(-100.0, 100.0);
    ((100.0 - clamped) * 10.0).round() as u32
}

fn session_low_5h(ctx: &Ctx, row: &Row, seat: &Provider, pace: Option<&PaceForecast>) -> bool {
    // A choice without a row stays as it is: it reads no other window of hours.
    let short = |key: &str| key == "session" || (ctx.table.row.is_some() && short_window(key));
    pace.is_some_and(|p| p.low_5h)
        || (seat.shared
            && row.pool.windows.iter().any(|w| {
                short(&w.key)
                    && binds(&w.key, row.model.model.as_deref())
                    && matches!(w.freshness, Freshness::Fresh | Freshness::Stale)
                    && w.left_pct
                        .is_some_and(|pct| f64::from(pct) < super::pace::MIN_REM_5H)
            }))
}

struct BalancedAnchor<'a> {
    primary: Option<&'a PaceForecast>,
    kept_shifted: Option<PoolId>,
    shift_triggered: bool,
}

fn balanced_anchor<'a>(ctx: &'a Ctx<'a>, passed: &[Passed]) -> BalancedAnchor<'a> {
    let better = |a: &PaceForecast, b: &PaceForecast| {
        (a.expiring_push && !b.expiring_push)
            || (a.expiring_push == b.expiring_push && a.surplus > b.surplus)
    };
    let mut best_healthy: Option<&PaceForecast> = None;
    let mut primary: Option<&PaceForecast> = None;
    let mut prior_shifted: Option<(&PoolId, &PaceForecast)> = None;
    for item in passed {
        if item.cand.billing != Billing::Plan || item.low_5h || item.cand.rank[3] != 0 {
            continue;
        }
        let Some(p) = pace_of(ctx, &item.cand.key.pool, item.cand.billing) else {
            continue;
        };
        if p.reserve_only {
            continue;
        }
        if best_healthy.is_none_or(|b| better(p, b)) {
            best_healthy = Some(p);
        }
        if item.base == 0 && primary.is_none_or(|b| better(p, b)) {
            primary = Some(p);
        }
        if item.base == 1
            && ctx.ask.asked.prior_pool.as_ref() == Some(&item.cand.key.pool)
            && prior_shifted.is_none_or(|(_, b)| better(p, b))
        {
            prior_shifted = Some((&item.cand.key.pool, p));
        }
    }
    let kept_shifted = prior_shifted.and_then(|(pool_id, cur)| {
        let returned = primary.is_some_and(|prim| {
            super::pace::should_return_to_primary(prim, cur, prim.return_threshold)
        });
        let better_shift = best_healthy
            .is_some_and(|best| super::pace::should_shift_pool(cur, best, cur.spread_threshold));
        (!returned && !better_shift).then(|| pool_id.clone())
    });
    let shift_triggered = match (primary, best_healthy) {
        (Some(prim), Some(best)) => {
            super::pace::should_shift_pool(prim, best, prim.spread_threshold)
        }
        _ => false,
    };
    BalancedAnchor {
        primary,
        kept_shifted,
        shift_triggered,
    }
}

fn balanced_band(
    keep_band: u32,
    shift_band: u32,
    item: &Passed,
    p: &PaceForecast,
    anchor: &BalancedAnchor,
) -> u32 {
    if anchor.kept_shifted.as_ref() == Some(&item.cand.key.pool) {
        keep_band
    } else if anchor.kept_shifted.is_some() || anchor.shift_triggered || anchor.primary.is_none() {
        shift_band + surplus_penalty(p.surplus) * 2 + item.base
    } else if item.base == 0 {
        keep_band + surplus_penalty(p.surplus)
    } else {
        shift_band + surplus_penalty(p.surplus)
    }
}

/// Strictly non-overlapping style rank bands (smaller wins):
/// - `0..=9_001`: `expiring_push` healthy known Plan (hysteresis-banded when primary is also `expiring_push`)
/// - `10_000..=12_000`: preferred (or hysteresis-kept) healthy known Plan within spread
/// - `20_000..=24_001`: non-preferred or shifted healthy known Plan (and Save healthy known Plan)
/// - `30_000..=30_001`: unknown-forecast Plan pool (preserves role-harness preference via `+ base`)
/// - `40_000..=44_001`: `low_5h` (`rem_5h < 20%`, non-reserve-only)
/// - `50_000..=54_001`: `reserve_only` (strictly last among Plan pools)
fn style_rank_for(ctx: &Ctx, item: &Passed, anchor: &BalancedAnchor) -> u32 {
    let ask = ctx.ask;
    let p = pace_of(ctx, &item.cand.key.pool, item.cand.billing);
    match ask.style {
        Style::Balanced | Style::QualityBoost => match p {
            Some(p) if p.reserve_only => 50_000 + surplus_penalty(p.surplus) * 2 + item.base,
            Some(p) if item.low_5h => 40_000 + surplus_penalty(p.surplus) * 2 + item.base,
            Some(p) if p.expiring_push => {
                if anchor.primary.is_some_and(|prim| prim.expiring_push) {
                    balanced_band(0, 5_000, item, p, anchor)
                } else {
                    surplus_penalty(p.surplus) * 2 + item.base
                }
            }
            Some(p) => balanced_band(10_000, 20_000, item, p, anchor),
            None if item.low_5h => 40_000 + item.base,
            None if item.cand.freshness == Freshness::Unknown => 30_000 + item.base,
            None => 10_000 + item.base,
        },
        Style::Save => match p {
            Some(p) if p.reserve_only => 50_000 + surplus_penalty(p.surplus) * 2 + item.base,
            Some(p) if item.low_5h => 40_000 + surplus_penalty(p.surplus) * 2 + item.base,
            Some(p) if p.expiring_push => surplus_penalty(p.surplus) * 2 + item.base,
            Some(p) => 20_000 + surplus_penalty(p.surplus) * 2 + item.base,
            None if item.low_5h => {
                40_000
                    + u32::from(100u8.saturating_sub(item.cand.headroom_pct.min(100))) * 2
                    + item.base
            }
            None if item.cand.freshness == Freshness::Unknown => 30_000 + item.base,
            None => {
                20_000
                    + u32::from(100u8.saturating_sub(item.cand.headroom_pct.min(100))) * 20
                    + item.base
            }
        },
        Style::OnePlan => u32::from(ask.place.lead_pool.as_ref() != Some(&item.cand.key.pool)),
        Style::AllPlans => item.in_flight,
    }
}

fn apply_style_ranks(ctx: &Ctx, passed: &mut [Passed]) {
    let anchor = balanced_anchor(ctx, passed);
    for item in passed.iter_mut() {
        item.cand.rank[4] = style_rank_for(ctx, item, &anchor);
    }
    if ctx.table.row.is_some() {
        first_reset(ctx, passed);
    }
}

/// With a row, the week that resets first comes before the place in the row. One plan and All plans are the user's own
/// limits and stay in front of it. The other styles rank by the forecast, whose gates stay: what is nearly empty goes last.
fn first_reset(ctx: &Ctx, passed: &mut [Passed]) {
    let limits = matches!(ctx.ask.style, Style::OnePlan | Style::AllPlans);
    for item in passed.iter_mut().filter(|_| !limits) {
        let rank = &mut item.cand.rank;
        (rank[3], rank[4]) = (rank[3].max(u32::from(item.low_5h)), 0);
    }
    let order: std::collections::BTreeSet<_> =
        (passed.iter().map(|item| (item.resets, item.cand.rank[5]))).collect();
    for item in passed.iter_mut() {
        let before = order.range(..(item.resets, item.cand.rank[5])).count();
        item.cand.rank[5] = before as u32;
    }
}

fn rank(
    ctx: &Ctx,
    row: &Row,
    seat: &Provider,
    room: &Room,
    maker: &Maker,
    reserve_only: bool,
) -> [u32; 10] {
    let freshness = match room.freshness {
        Freshness::Fresh => 0,
        Freshness::Stale => 1,
        Freshness::Unknown | Freshness::Exhausted => 2,
    };
    let machines = u32::try_from(ctx.facts.machines.len()).unwrap_or(u32::MAX);
    let machine = u32::try_from(row.machine_rank).unwrap_or(u32::MAX);
    let hat = match row.hat {
        Some(bot) if tags_match(bot, ctx) => 0,
        None => 1,
        Some(_) => 2,
    };
    let headroom_tier = if reserve_only {
        2
    } else if low_headroom(room) {
        1
    } else {
        0
    };
    // Before every other key: no room and no plan lifts a model over the models of the row.
    let outside = (ctx.table.row).is_some_and(|r| row.place as usize >= r.models.len());
    [
        u32::from(!ctx.owner_pin) + 2 * u32::from(outside),
        maker_key(ctx, maker),
        u32::from(seat.billing != Billing::Plan),
        headroom_tier,
        0,
        row.place,
        freshness,
        10 - u32::from(room.left.min(100)) / 10,
        // A machine whose core sent no facts goes after every machine that did.
        machine.saturating_add(if seat.unverified { machines } else { 0 }),
        hat,
    ]
}

/// A pool whose numbers were seen and that is nearly empty. A pool never seen is not low: it is unknown.
fn low_headroom(room: &Room) -> bool {
    matches!(room.freshness, Freshness::Fresh | Freshness::Stale) && room.left < LOW_HEADROOM
}

/// The one line that says why this candidate, from the keys that ranked it.
fn why(ctx: &Ctx, row: &Row, room: &Room, cand: &Cand) -> String {
    let ask = ctx.ask;
    let mut parts: Vec<String> = Vec::new();
    if ctx.owner_pin {
        parts.push("Pinned".into());
    }
    if let Some(writer) = ask
        .task
        .latest_maker()
        .filter(|_| ask.role.verdict && ask.place.cross_maker)
    {
        parts.push(match cand.rank[1] {
            0 => format!(
                "Other maker than the builder ({} → {})",
                writer.as_str(),
                cand.maker.as_str()
            ),
            1 => format!(
                "Same maker as the builder ({}), fresh session",
                cand.maker.as_str()
            ),
            _ => "Maker not known".into(),
        });
    }
    match (cand.level, ctx.floor) {
        (Some(level), Some(floor)) => {
            parts.push(format!("{} ≥ builder's {}", level.word(), floor.word()))
        }
        (Some(level), None) => parts.push(level.word().into()),
        (None, _) => {}
    }
    match room.tight.filter(|_| cand.freshness != Freshness::Unknown) {
        Some(w) => {
            let now = i64::try_from(ask.now_ms / 1000).unwrap_or(i64::MAX);
            let age = w.seen_at.map(|at| (now - at).max(0) / 60);
            let seen = age.map_or(String::new(), |min| format!(", seen {min} min ago"));
            parts.push(format!("{}% {} left{seen}", cand.headroom_pct, w.key));
        }
        None => parts.push("quota not seen yet".into()),
    }
    if let Some((week, at)) = room.week.filter(|_| ctx.table.row.is_some()) {
        let min = (at - i64::try_from(ask.now_ms / 1000).unwrap_or(at)) / 60;
        let when = match min {
            0..60 => format!("{min} min"),
            60..2_880 => format!("{} h {} min", min / 60, min % 60),
            _ => format!("{} days", min / 1_440),
        };
        parts.push(format!("{} resets in {when}", week.key));
    }
    if ctx.ask.asked.owner_move {
        parts.push("owner-selected account".into());
    } else if cand.billing != Billing::Plan {
        parts.push("paid capacity within your cap".into());
    }
    parts.push(if row.local() {
        "This Mac".into()
    } else {
        cand.key.machine.clone()
    });
    if let Some(bot) = &cand.key.bot {
        parts.push(format!("as {bot}"));
    }
    RouteLine::new(parts.join(" · ")).0
}

/// Step 2 and the rank of step 3 for one candidate.
fn judge(ctx: &Ctx, row: &Row, code: Option<&str>) -> Judged {
    let key = row.key();
    let mut codes: Vec<String> = code.map(String::from).into_iter().collect();
    pin_codes(ctx, &key, &mut codes);
    let seat = provider(ctx, row, &mut codes);
    money_codes(ctx, row, seat.billing, &mut codes);
    if codes.is_empty()
        && row.pool.id.as_str().starts_with("openrouter:")
        && !row
            .model
            .model
            .as_deref()
            .is_some_and(crate::providers::openrouter::valid_seat_model)
    {
        codes.push("invalid OpenRouter model slug".into());
    }
    let room = room(ctx, row, &seat, &mut codes);
    role_codes(ctx, row, &mut codes);
    let met = hat_codes(ctx, row, &mut codes);
    if !row.machine.eligible {
        let blocked = &row.machine.blocked_by;
        if blocked.is_empty() {
            codes.push("machine:blocked".into());
        }
        codes.extend(blocked.iter().map(|code| format!("machine:{code}")));
    }
    let Some(authority) = met.filter(|_| codes.is_empty()) else {
        return Judged::Out(
            Rejected {
                cand: key,
                codes,
                effort: row.model.effort.clone(),
            },
            room.retry_ms,
        );
    };
    let maker = maker_of(
        &row.harness.harness,
        row.model.model.as_deref(),
        &row.pool.id,
        row.harness.declared_maker.as_deref(),
    );
    let demoted_by = [
        (seat.unverified, "provider_unverified"),
        (low_headroom(&room), "low_headroom"),
    ];
    let pace = pace_of(ctx, &row.pool.id, seat.billing);
    let cand = Cand {
        rank: rank(
            ctx,
            row,
            &seat,
            &room,
            &maker,
            pace.is_some_and(|p| p.reserve_only),
        ),
        key,
        effort: row.model.effort.clone(),
        maker,
        billing: seat.billing,
        level: row.model.level,
        freshness: room.freshness,
        headroom_pct: room.left,
        demoted_by: demoted_by
            .iter()
            .filter(|(hit, _)| *hit)
            .map(|(_, code)| *code)
            .collect(),
    };
    let low_5h = session_low_5h(ctx, row, &seat, pace);
    Judged::Pass(Box::new(Passed {
        why: why(ctx, row, &room, &cand),
        cand,
        authority,
        bot_rev: row.hat.and_then(|bot| bot.rev.clone()),
        base: u32::from(row.harness.harness.as_str() != ctx.first),
        low_5h,
        in_flight: room.in_flight,
        resets: (room.week).map_or(u32::MAX, |(_, at)| u32::try_from(at).unwrap_or(u32::MAX)),
    }))
}

/// Why nothing passed, from the candidates that came nearest: one that only its quota stopped, then one that only
/// money stopped, then authority, then the provider.
fn refuse(ctx: &Ctx, rejected: Vec<Rejected>, retry_at_ms: Option<u64>) -> RouteRefusal {
    let ask = ctx.ask;
    let row = ctx.table.row.filter(|row| row.waits());
    const MONEY: [&str; 5] = [
        "provider_unverified",
        "metered",
        "overflow_off",
        "overflow_spent",
        "metered_local_only",
    ];
    const PROVIDER: [&str; 2] = ["signed_out", "no_provider"];
    let only = |class: &[&str]| {
        rejected
            .iter()
            .any(|r| r.codes.iter().all(|code| class.contains(&code.as_str())))
    };
    let role = &ask.role.name;
    let (code, message) = if only(&QUOTA) {
        (
            "plans_exhausted",
            format!("Every account that can run {role} is out of room for now."),
        )
    } else if let Some(code) = [
        "provider_unverified",
        "overflow_spent",
        "metered_local_only",
    ]
    .into_iter()
    .find(|code| {
        rejected
            .iter()
            .any(|row| row.cand.pool.as_str().starts_with("openrouter:") && row.codes == [*code])
    }) {
        (code, code.to_string())
    } else if only(&[&QUOTA[..], &MONEY[..]].concat()) {
        (
            "overflow_off",
            format!("Only paid capacity can run {role} now, and it is off or spent."),
        )
    } else if only(&["authority_short"]) {
        (
            "authority_short",
            format!("{role} needs more access than this place and its starter allow."),
        )
    } else if row.is_some_and(|row| row.id == "security_review") && only(&["same_maker"]) {
        (
            "same_maker",
            "The builder's own company never reviews security work. Sign in to a second provider and trust this folder."
                .into(),
        )
    } else if ask.place.different_maker && only(&["same_maker"]) {
        ("same_maker","Sign in to a second provider and trust this folder, or turn off \"Reviewer from another maker\" in Settings > Projects > Lead and rules.".into())
    } else if only(&PROVIDER) {
        (
            "no_provider",
            format!("No signed-in agent that can run {role} is on a Mac that is ready."),
        )
    } else {
        ("no_candidate", format!("Nothing can run {role} here."))
    };
    RouteRefusal {
        code,
        message: match row {
            Some(row) => format!(
                "{message} Only the models for \"{}\" may do this work.",
                row.id
            ),
            None => message,
        },
        retry_at_ms: retry_at_ms.filter(|_| code == "plans_exhausted"),
        rejected,
    }
}

/// The rule code of the stamp, from what selected the winner.
fn rule(ctx: &Ctx, best: &Cand) -> &'static str {
    let ask = ctx.ask;
    let reviewed = ask.role.verdict && ask.place.cross_maker && ask.task.latest_maker().is_some();
    if ctx.owner_pin {
        "pin"
    } else if best.billing != Billing::Plan {
        "overflow"
    } else if reviewed && best.rank[1] == 0 {
        "cross_maker"
    } else if reviewed {
        "same_maker_fresh"
    } else {
        "follow"
    }
}

fn judge_all(ctx: &Ctx) -> (Vec<Passed>, Vec<Rejected>, Option<u64>) {
    let facts = ctx.facts;
    let (mut passed, mut rejected, mut retry) = (Vec::new(), Vec::new(), None::<u64>);
    for hat in std::iter::once(None).chain(facts.bots.iter().map(Some)) {
        // A bot runs on its own harness: on another one it is not a candidate at all.
        let harnesses = facts
            .harnesses
            .iter()
            .filter(|h| hat.is_none_or(|bot| bot.harness == h.harness));
        for harness in harnesses {
            let paid = facts.overflow.filter(|_| ctx.table.plan_only);
            let pools = facts.pools.iter().filter(|p| {
                p.harnesses.contains(&harness.harness) && paid.is_none_or(|o| o.pool != p.id)
            });
            for pool in pools {
                for (pick, (machine_rank, machine)) in picks(ctx, hat, harness, pool)
                    .iter()
                    .flat_map(|pick| facts.machines.iter().enumerate().map(move |m| (pick, m)))
                {
                    let row = Row {
                        hat,
                        harness,
                        model: pick.model.clone(),
                        place: pick.place,
                        pool,
                        machine,
                        machine_rank,
                    };
                    match judge(ctx, &row, pick.code) {
                        Judged::Pass(pass) => passed.push(*pass),
                        Judged::Out(reject, at) => {
                            // The soonest moment a candidate comes back. One that another rule also removed
                            // does not come back when its quota does.
                            let quota_only =
                                reject.codes.iter().all(|c| QUOTA.contains(&c.as_str()));
                            retry = [retry, at.filter(|_| quota_only)]
                                .into_iter()
                                .flatten()
                                .min();
                            rejected.push(reject);
                        }
                    }
                }
            }
        }
    }
    (passed, rejected, retry)
}

/// What the model table says for one start. The default says nothing: the level cells decide.
#[derive(Debug, Clone, Copy, Default)]
pub struct Table<'a> {
    pub row: Option<&'a super::rows::Row>,
    /// Models that the user does not want for this work, as `claude/opus`. They hold for the level cells too.
    pub avoid: &'a [String],
    /// The Codex models of this Mac, for the families that a row names.
    pub codex: &'a [String],
    /// The models that Antigravity reported last. It takes only an exact name, and runs on its own choice without one.
    pub antigravity: &'a [String],
    /// No paid use: the user chose its model for other work.
    pub plan_only: bool,
}

/// Route one start by the level cells alone.
pub fn choose(ask: &Ask, facts: &Facts) -> Result<RouteDecision, RouteRefusal> {
    choose_from(ask, facts, &Table::default())
}

/// Route one start. See the module text for the four steps.
pub fn choose_from(ask: &Ask, facts: &Facts, table: &Table) -> Result<RouteDecision, RouteRefusal> {
    let asked = !ask.asked.pin.is_empty() || !ask.place.pin.is_empty();
    let here = |m: &&rows::Model| {
        facts
            .harnesses
            .iter()
            .any(|h| h.harness.as_str() == m.agent)
            && offered(table, m).is_some()
    };
    let first = table.row.and_then(|row| row.models.iter().find(here));
    let ctx = Ctx {
        ask,
        facts,
        table,
        first: first.map_or(ask.role.harness.as_str(), |model| model.agent.as_str()),
        pin: pin_of(ask),
        owner_pin: asked || ask.role.pinned,
        floor: (!ask.role.writes).then(|| ask.task.floor()).flatten(),
    };
    let (mut passed, mut rejected, retry) = judge_all(&ctx);
    // Plan and paid capacity never mix: a paid candidate is ranked only when no plan candidate passed.
    if passed.iter().any(|p| p.cand.billing == Billing::Plan) {
        let (plan, paid): (Vec<_>, Vec<_>) = passed
            .into_iter()
            .partition(|p| p.cand.billing == Billing::Plan);
        rejected.extend(paid.into_iter().map(|p| Rejected {
            effort: p.cand.effort,
            cand: p.cand.key,
            codes: vec!["metered".into()],
        }));
        passed = plan;
    }
    apply_style_ranks(&ctx, &mut passed);
    passed.sort_by(|a, b| (a.cand.rank, &a.cand.key).cmp(&(b.cand.rank, &b.cand.key)));
    rejected.sort_by(|a, b| a.cand.cmp(&b.cand));
    let Some(best) = passed.first() else {
        return Err(refuse(&ctx, rejected, retry));
    };
    let (cand, key) = (&best.cand, &best.cand.key);
    let stamp = RouteStamp {
        harness: key.harness.clone(),
        maker: cand.maker.clone(),
        pool: key.pool.clone(),
        billing: cand.billing,
        model: key.model.clone(),
        effort: cand.effort.clone(),
        level: cand.level.map(|level| level.word().to_string()),
        machine: key.machine.clone(),
        bot: key.bot.clone(),
        bot_rev: best.bot_rev.clone(),
        rule: rule(&ctx, cand).to_string(),
        why: best.why.clone(),
        style: ask.style.word().to_string(),
        at_ms: ask.now_ms,
        work: None,
        row: None,
        protected: None,
        maker_seen: None,
    };
    Ok(RouteDecision {
        stamp,
        authority: best.authority.clone(),
        ranked: passed.into_iter().map(|p| p.cand).collect(),
        rejected,
    })
}
