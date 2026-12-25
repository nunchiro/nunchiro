//! What `choose` reads: the role, the task, the place, the pools, the harnesses, the bots and the machines, as plain
//! values. Also the two settings that steer it (`team.style`, `team.overflow`) with their save checks, and the
//! adapters from the core's own capability types to the pure authority lattice.
use crate::accounts::{
    SignedIn,
    billing::{self, Overage},
};
use crate::machines::{
    health::PoolAd,
    place::{Candidate, MachineRef},
};
use crate::team::Level;
use crate::usage::pools::WindowFacts;
use nunchiro_safety::authority::{self, Allow, Authority, Need};
use nunchiro_vocab::{Billing, Harness, Maker, NativeMcp, PermissionChoice, PoolId, RouteRule};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// `settings.json` `features`: how `Auto` spreads work over the owner's plans. Absent: `balanced`.
pub const STYLE_KEY: &str = "team.style";
/// `settings.json` `features`: adaptive usage-pattern pace learning. Absent: `true`.
pub const PACE_LEARN_KEY: &str = "team.pace_learn";
/// `settings.json` `features`: the paid capacity the owner allowed ahead of time. Absent, or either cap 0: off.
pub const OVERFLOW_KEY: &str = "team.overflow";

pub use nunchiro_wire::staffing::Style;

/// Both limits and explicit consent are required. No account or key belongs here.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Overflow {
    pub enabled: bool,
    pub mode: Option<String>,
    pub per_run_micro_usd: u64,
    pub per_day_micro_usd: u64,
    pub harness: Option<String>,
    pub light: Option<String>,
    pub standard: Option<String>,
    pub deep: Option<String>,
}

impl Overflow {
    pub(crate) fn harness(&self) -> Harness {
        Harness(
            match self.harness.as_deref() {
                Some("hermes") => "acp:hermes",
                Some("codex") => "codex",
                _ => "claude",
            }
            .into(),
        )
    }

    pub(crate) fn model(&self, level: Level) -> &str {
        match level {
            Level::Light => &self.light,
            Level::Standard => &self.standard,
            Level::Deep => &self.deep,
        }
        .as_deref()
        .unwrap_or(crate::providers::openrouter::DEFAULT_SMALL_FAST_MODEL)
    }

    fn valid(&self) -> bool {
        matches!(
            self.mode.as_deref(),
            None | Some("off" | "per_run" | "per_day")
        ) && matches!(
            self.harness.as_deref(),
            None | Some("claude" | "codex" | "hermes")
        ) && [Level::Light, Level::Standard, Level::Deep]
            .into_iter()
            .all(|level| crate::providers::openrouter::valid_seat_model(self.model(level)))
    }
}

/// Settings save check for the routing keys: `team.style`, `team.pace_learn`, `team.overflow`, `accounts.auto` and
/// `accounts.metered`. Null clears a key. Refused before anything is written.
pub(crate) fn check_feature(key: &str, value: &Value) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    match key {
        STYLE_KEY if Style::deserialize(value).is_err() => Err(format!(
            "{STYLE_KEY}: expected \"balanced\", \"save\", \"one-plan\", \"all-plans\" or \"quality-boost\""
        )),
        PACE_LEARN_KEY if !value.is_boolean() => {
            Err(format!("{PACE_LEARN_KEY}: expected true or false"))
        }
        // Serde would also read a plain list, which the rules that look for `enabled` by its name do not see.
        OVERFLOW_KEY
            if !value.is_object() || !Overflow::deserialize(value).is_ok_and(|o| o.valid()) =>
        {
            Err("invalid team.overflow settings".into())
        }
        billing::AUTO_KEY | billing::METERED_KEY => billing::check_pools(key, value),
        _ => super::rows::check(key, value),
    }
}

/// The stored style; anything else reads as the default.
pub fn style(features: &BTreeMap<String, Value>) -> Style {
    features
        .get(STYLE_KEY)
        .and_then(|v| Style::deserialize(v).ok())
        .unwrap_or_default()
}

/// Whether adaptive pace learning is enabled (default `true`).
pub fn pace_learn(features: &BTreeMap<String, Value>) -> bool {
    features
        .get(PACE_LEARN_KEY)
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// The stored overflow cap, when it is on: a value this build cannot read, or either cap 0, is off. So is paid use
/// while the owner's list of accounts (`accounts.auto`) cannot be read: the choice, the reservation and the last check
/// all ask here.
pub fn overflow(features: &BTreeMap<String, Value>) -> Option<Overflow> {
    overflow_limits(features)
        .filter(|o| o.enabled && billing::auto_list(features) != billing::AutoList::Unreadable)
}

/// A list that cannot be read keeps paid use off. The save that repairs it turns that off for good, unless it has the
/// owner's own choice of it. `file` and `held` (the running core's) differ after an edit by hand.
pub(crate) fn keep_paid_off(
    file: &serde_json::Map<String, Value>,
    held: &BTreeMap<String, Value>,
    patch: &mut BTreeMap<String, Value>,
) {
    let now = |key: &str| [file.get(key), held.get(key)].into_iter();
    if patch.contains_key(billing::AUTO_KEY)
        && !patch.contains_key(OVERFLOW_KEY)
        && now(billing::AUTO_KEY).any(billing::unreadable)
        && let Some(paid) = now(OVERFLOW_KEY).flatten().find(|v| v.is_object())
    {
        let mut paid = paid.clone();
        paid["enabled"] = false.into();
        patch.insert(OVERFLOW_KEY.into(), paid);
    }
}

/// The stored caps, both set, whether paid use is on or off.
pub(crate) fn overflow_limits(features: &BTreeMap<String, Value>) -> Option<Overflow> {
    let value = features.get(OVERFLOW_KEY)?;
    check_feature(OVERFLOW_KEY, value).ok()?;
    Overflow::deserialize(value)
        .ok()
        .filter(|o| o.per_run_micro_usd > 0 && o.per_day_micro_usd > 0)
}

/// The attributes of the role a seat is for. Rules key on these, never on the role's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleFacts {
    pub name: String,
    pub writes: bool,
    pub verdict: bool,
    /// Coordinates a place (supervisor/lead seat: 3% weekly reserve floor instead of 10%).
    pub coordinates: bool,
    /// `route: pinned`: the router never leaves the role's harness and model.
    pub pinned: bool,
    /// The role's own harness: `claude`, `codex` or `acp:<name>`.
    pub harness: Harness,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub level: Option<Level>,
    pub tags: Vec<String>,
}

impl RoleFacts {
    pub fn of(role: &crate::roles::Role) -> Self {
        Self {
            name: role.name.clone(),
            writes: role.writes,
            verdict: role.verdict,
            coordinates: role.coordinates,
            pinned: role.route == RouteRule::Pinned,
            harness: Harness(crate::team::agent_key(role.kind, role.agent.as_deref())),
            model: role.model.clone(),
            effort: role.effort.clone(),
            level: role.level,
            tags: role.tags.clone(),
        }
    }

    pub fn is_supervisor(&self) -> bool {
        self.coordinates
    }
}

/// One seat that wrote on the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Writer {
    pub session: String,
    pub bot: Option<String>,
    pub maker: Maker,
    pub level: Option<Level>,
}

/// The task's writing seats, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskFacts {
    pub writers: Vec<Writer>,
}

impl TaskFacts {
    /// The highest level a writing seat opened at: no seat that does not write opens below it.
    pub fn floor(&self) -> Option<Level> {
        self.writers.iter().filter_map(|w| w.level).max()
    }

    pub fn latest_maker(&self) -> Option<&Maker> {
        self.writers.last().map(|w| &w.maker)
    }
}

/// What an owner pin fixes. A field left out is free.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pin {
    pub harness: Option<Harness>,
    pub model: Option<String>,
    pub pool: Option<PoolId>,
    pub bot: Option<String>,
    /// `local` or a machine alias.
    pub machine: Option<String>,
}

impl Pin {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceFacts {
    /// A verdict seat prefers another maker than the latest writer's. Off: every maker ranks the same.
    pub cross_maker: bool,
    pub different_maker: bool,
    /// The owner's pin for this role in this place.
    pub pin: Pin,
    /// The pool the place's Lead runs on (`one-plan` puts it first).
    pub lead_pool: Option<PoolId>,
}

/// What this one start asks for, beside the role.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asked {
    /// Only for a failover whose target the owner explicitly named.
    pub owner_move: bool,
    pub level: Option<Level>,
    pub effort: Option<String>,
    pub pin: Pin,
    /// The sessions the new seat continues (its hand-off chain), newest first.
    pub follows: Vec<String>,
    /// Pool of the prior/active seat for this role/task (used for Balanced shift/return hysteresis).
    pub prior_pool: Option<PoolId>,
}

/// One model a harness can start: a level cell, or a named model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFacts {
    /// None: the agent's own choice.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// None: no level is known for it. The review floor reads that as the lowest level.
    pub level: Option<Level>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessFacts {
    pub harness: Harness,
    /// The level cells of `team.levels` for this harness. A level with no cell opens on the agent's own choice.
    pub models: Vec<ModelFacts>,
    /// The harness's own config already trusts the seat's folder, on this Mac.
    pub folder_trusted: bool,
    /// Native MCP isolation is proved for this runtime.
    pub isolation_proved: bool,
    /// The maker word the owner typed for an ACP agent.
    pub declared_maker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolFacts {
    pub folder_trusted: bool,
    pub id: PoolId,
    /// The harnesses this pool serves.
    pub harnesses: Vec<Harness>,
    pub billing: Billing,
    pub signed_in: SignedIn,
    pub windows: Vec<WindowFacts>,
    pub fingerprint: Option<String>,
    /// `Auto` may use it (`billing::auto_pools`).
    pub auto: bool,
    /// Shown, never used to continue: an exhausted pool is blocked whatever the account allows.
    pub overage: Overage,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delegation {
    pub enabled: bool,
    pub roles: Vec<String>,
    pub tags: Vec<String>,
    /// The bot's own description is the one the owner saw when delegation was turned on.
    pub soul_ok: bool,
}

/// What a hat's skill plan refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HatRefusal {
    SkillChanged,
    SkillNeedsApproval,
    ReservedName,
}

impl HatRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::SkillChanged => "skill_changed",
            Self::SkillNeedsApproval => "skill_needs_approval",
            Self::ReservedName => "reserved_name",
        }
    }
}

/// A bot that may be worn as a hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotFacts {
    pub id: String,
    /// The revision of the bot the hat was read at.
    pub rev: Option<String>,
    /// Not a bot of this place: a Home bot, or another project's.
    pub home: bool,
    /// Private reach, a Mac-apps grant, or a named browser profile.
    pub private: bool,
    /// The Chief, or this place's Lead.
    pub lead: bool,
    pub harness: Harness,
    /// The bot's pinned model and thinking level, when its rule pins one.
    pub pinned: Option<(String, Option<String>)>,
    pub delegation: Delegation,
    /// The bot's own grants, as a ceiling only.
    pub authority: Authority,
    pub skill_ceilings: Vec<Authority>,
    pub needs_mcp: bool,
    pub refusals: Vec<HatRefusal>,
}

/// A pool (and maybe one model family of it) that hit its limit mid-run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cooldown {
    pub pool: PoolId,
    pub family: Option<String>,
    pub until_ms: u64,
}

/// The overflow cap with what today already used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverflowFacts {
    pub config: Option<Overflow>,
    pub available_micro_usd: Option<u64>,
    pub pool: PoolId,
    pub harness: Harness,
    pub per_run_micro_usd: u64,
    pub per_day_micro_usd: u64,
    pub spent_micro_usd: u64,
    pub reserved_micro_usd: u64,
}

impl OverflowFacts {
    pub(crate) fn refusal(&self, pool: &PoolFacts) -> Option<&'static str> {
        if self.per_run_micro_usd == 0 || self.per_day_micro_usd == 0 {
            return Some("overflow_off");
        }
        if self.pool != pool.id
            || !pool.auto
            || pool.billing != Billing::Metered
            || !pool.harnesses.contains(&self.harness)
        {
            return Some("metered");
        }
        let Some(left) = self.left().filter(|_| pool.signed_in == SignedIn::Yes) else {
            return Some("provider_unverified");
        };
        (left == 0).then_some("overflow_spent")
    }

    /// What can still be reserved today: 0 when it is not enough for one run. None: the credits are not known.
    pub(crate) fn left(&self) -> Option<u64> {
        let left = self
            .per_day_micro_usd
            .saturating_sub(self.spent_micro_usd)
            .min(self.available_micro_usd?)
            .saturating_sub(self.reserved_micro_usd);
        Some(left * u64::from(left >= self.per_run_micro_usd))
    }
}

/// Running seats and unexpired leases per subscription. One subscription signed in on two Macs is one pool: seats
/// are summed by the account fingerprint. Pools of one harness with no fingerprint are taken as the same
/// subscription, so its room is never counted twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InFlight(BTreeMap<String, u32>);

impl InFlight {
    /// The key one subscription is counted under.
    pub fn key(pool: &PoolId, fingerprint: Option<&str>) -> String {
        match fingerprint.filter(|f| !f.is_empty()) {
            Some(fp) => format!("fp:{fp}"),
            None => {
                let id = pool.as_str();
                match id.split_once(':') {
                    Some((agent @ ("claude" | "codex"), _)) => agent.to_string(),
                    _ => id.to_string(),
                }
            }
        }
    }

    /// Each running seat or lease as the pool it spends and the fingerprint its machine reports for it.
    pub fn from_seats<'a>(seats: impl IntoIterator<Item = (&'a PoolId, Option<&'a str>)>) -> Self {
        let mut out = Self::default();
        for (pool, fingerprint) in seats {
            *out.0.entry(Self::key(pool, fingerprint)).or_default() += 1;
        }
        out
    }

    pub(crate) fn include(&mut self, counts: BTreeMap<String, u32>) {
        for (key, n) in counts {
            *self.0.entry(key).or_default() += n;
        }
    }
    pub fn count(&self, pool: &PoolId, fingerprint: Option<&str>) -> u32 {
        self.0
            .get(&Self::key(pool, fingerprint))
            .copied()
            .unwrap_or(0)
    }
}

/// One start to route.
pub struct Ask<'a> {
    pub role: &'a RoleFacts,
    pub task: &'a TaskFacts,
    pub place: &'a PlaceFacts,
    pub asked: &'a Asked,
    pub style: Style,
    /// The role's own ceiling (`slot_authority`).
    pub slot: &'a Authority,
    pub place_authority: &'a Authority,
    /// The starter's authority.
    pub parent: &'a Authority,
    /// The seat this one follows (hand-off, failover).
    pub prior: Option<&'a Authority>,
    pub need: &'a Need,
    /// The caller's clock: `choose` reads none.
    pub now_ms: u64,
}

/// What the world looks like for one `choose`. The order of every list but `machines` means nothing.
pub struct Facts<'a> {
    pub pools: &'a [PoolFacts],
    pub harnesses: &'a [HarnessFacts],
    pub bots: &'a [BotFacts],
    /// As `machines::place::place` ordered them: the first is the best machine.
    pub machines: &'a [Candidate],
    /// What each machine's own core says its harnesses run on. No entry for a machine: its core sent none.
    pub ads: &'a [(MachineRef, Vec<PoolAd>)],
    pub in_flight: &'a InFlight,
    pub cooldowns: &'a [Cooldown],
    pub overflow: Option<&'a OverflowFacts>,
    pub pace: &'a [(PoolId, super::pace::PaceForecast)],
}

pub fn reach_of(reach: crate::caps::Reach) -> authority::Reach {
    authority::Reach {
        private: reach.private,
        web: match reach.web {
            crate::caps::WebReach::None => authority::Web::None,
            crate::caps::WebReach::Sealed => authority::Web::Sealed,
            crate::caps::WebReach::Named(key) => authority::Web::Named(key.0),
        },
        hands: reach.hands,
    }
}

pub fn machine_of(access: crate::machines::MachineAccess) -> authority::MachineAccess {
    use crate::machines::MachineAccess as Core;
    match access {
        Core::ApprovalRequired => authority::MachineAccess::ApprovalRequired,
        Core::AutoAcceptEdits => authority::MachineAccess::AutoAcceptEdits,
        Core::Auto => authority::MachineAccess::Auto,
        Core::FullAccess => authority::MachineAccess::FullAccess,
    }
}

/// The ceiling a role's attributes set. A role that does not write is read-only, asks before each step, and gets
/// only the MCP servers marked read-only.
pub fn slot_authority(
    role: &RoleFacts,
    read_only_mcp: impl IntoIterator<Item = String>,
) -> Authority {
    if role.writes {
        return Authority::top();
    }
    Authority {
        write: false,
        permission: PermissionChoice::Ask,
        mcp: Allow::only(read_only_mcp),
        native_mcp: NativeMcp::Off,
        ..Authority::top()
    }
}

/// A seat's recorded capabilities as an authority: the place's ceiling for a role's seats, or a parent's own.
pub fn authority_of(caps: &crate::caps::Caps) -> Authority {
    Authority {
        write: caps.write,
        permission: caps.permission,
        reach: reach_of(caps.reach),
        mcp: if caps.owner_mcp {
            Allow::Any
        } else {
            Allow::none()
        },
        ..Authority::top()
    }
}

/// Imported instructions cannot grant writes, browser access, private data, Hands or connectors.
pub(crate) fn vault_ceiling() -> Authority {
    Authority {
        write: false,
        permission: PermissionChoice::Ask,
        reach: Default::default(),
        mcp: Allow::none(),
        native_mcp: NativeMcp::Off,
        folders: Allow::none(),
        ..Authority::top()
    }
}
