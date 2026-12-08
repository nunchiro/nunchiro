//! ORCH-2 §4: profiles and policies, the owner's data that makes the core act for weak models and overnight runs.
//!
//! The kernel is the same under every profile. A profile is a named, compiled bundle of rows `trigger → action`
//! (`bundle`); `[[policy]]` rows in `.nunchiro/playbook.toml` replace the bundle when present, and like every rule of
//! that file they take effect only after the owner's yes on a Decisions card (`playbook.rs`). The rows in force live
//! on the place in the ledger (`Place.policy`), which only the owner writes (K2).
//!
//! The vocabulary is frozen (owner decision 6, `decisions.toml`): 6 triggers and 6 actions, no conditions, no stages,
//! no user-defined actions. A trigger is a fact the core derives itself (U1), never syntax a model writes.
//!
//! Each action runs through the same request path as a lead's CLI call, as the identity `policy:<place>`, with the
//! place coordinator's authority and no more (`run.rs`). A row with `max` stops at that count and the item reads
//! `needs_you` with the reason (`plan`).
use crate::ledger::Place;
use serde::{Deserialize, Serialize};
use std::path::Path;

mod act; // the six actions, as `policy:<place>`
#[cfg(test)]
pub(crate) use act::{SeatNow, closable};
pub mod fence; // U7: outside text enters a prompt fenced, as information
pub mod gate; // U2 settle gate, U3 tool-permission deny
pub mod run; // the core's pass over the places a policy drives

/// The six triggers (owner decision 6). Each is derived from facts the core observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// U1: the writer's turn ended, no tracked file changed, `HEAD` moved since the seat started, no verdict at `HEAD`.
    TurnEndClean,
    /// The work has an outcome: a settle signal, or a pass, at the current revision.
    Settled,
    /// A verdict `changes` at the current revision.
    VerdictChanges,
    /// A verdict `pass` at the current revision.
    VerdictPass,
    /// The writer is quiet past the stall time, or marked working with no activity (liveness not proven).
    Stalled,
    /// The writer's agent reached its usage limit.
    Quota,
}

/// The six actions (owner decision 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// U5: `task review` (pre-flighted kind, same-family fallback, level floor).
    Review,
    /// The verdict's note goes to the writer.
    Forward,
    /// The settled item's resting seats close (never a working one, never `--keep-open`, never a dirty tree).
    CloseSeat,
    /// U6: `agent stop`; only a proved `Destroyed` starts a new seat with `--follows`.
    Replace,
    /// Another account or model for the same conversation.
    Failover,
    /// `task prove`: the place judge in the sandbox, a core receipt.
    Judge,
}

impl Trigger {
    pub const ALL: [Trigger; 6] = [
        Trigger::TurnEndClean,
        Trigger::Settled,
        Trigger::VerdictChanges,
        Trigger::VerdictPass,
        Trigger::Stalled,
        Trigger::Quota,
    ];
    pub fn word(self) -> &'static str {
        match self {
            Trigger::TurnEndClean => "turn_end_clean",
            Trigger::Settled => "settled",
            Trigger::VerdictChanges => "verdict_changes",
            Trigger::VerdictPass => "verdict_pass",
            Trigger::Stalled => "stalled",
            Trigger::Quota => "quota",
        }
    }
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::Review,
        Action::Forward,
        Action::CloseSeat,
        Action::Replace,
        Action::Failover,
        Action::Judge,
    ];
    pub fn word(self) -> &'static str {
        match self {
            Action::Review => "review",
            Action::Forward => "forward",
            Action::CloseSeat => "close_seat",
            Action::Replace => "replace",
            Action::Failover => "failover",
            Action::Judge => "judge",
        }
    }
}

/// One row: when `on` fires, do `act`, at most `max` times on one item (none: no count, once per episode).
/// `deny_unknown_fields`: a row with a condition, a stage or anything else does not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub on: Trigger,
    pub act: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u8>,
}

impl Rule {
    const fn new(on: Trigger, act: Action, max: Option<u8>) -> Rule {
        Rule { on, act, max }
    }
    /// The tally key of the row.
    pub fn key(&self) -> String {
        format!("{}>{}", self.on.word(), self.act.word())
    }
    /// `turn_end_clean → review (max 3)`.
    pub fn line(&self) -> String {
        let max = self.max.map(|m| format!(" (max {m})")).unwrap_or_default();
        format!("{} → {}{max}", self.on.word(), self.act.word())
    }
}

/// The largest `max` a row may set, and the most rows a place may hold.
pub const MAX_LIMIT: u8 = 10;
pub const ROWS_MAX: usize = 12;
/// U3: a tool permission prompt in an unattended place waits this long before the core denies it.
pub const DENY_AFTER_MIN: u64 = 10;

/// The profile the owner selected for a place (`task profile`). Absent: `interactive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Interactive,
    Classic,
    Unattended,
}

impl Profile {
    pub fn parse(word: &str) -> Result<Profile, String> {
        match word.trim() {
            "interactive" => Ok(Profile::Interactive),
            "classic" => Ok(Profile::Classic),
            "unattended" => Ok(Profile::Unattended),
            _ => Err("profile must be interactive, unattended, or classic".into()),
        }
    }
    /// A place's profile. A stored word this build does not know reads as `interactive`: no policy runs (fail closed).
    pub fn of(place: &Place) -> Profile {
        place
            .profile
            .as_deref()
            .and_then(|w| Profile::parse(w).ok())
            .unwrap_or(Profile::Interactive)
    }
    pub fn word(self) -> &'static str {
        match self {
            Profile::Interactive => "interactive",
            Profile::Classic => "classic",
            Profile::Unattended => "unattended",
        }
    }
    /// What `Place.profile` stores: nothing for `interactive`.
    pub fn stored(self) -> Option<String> {
        (self != Profile::Interactive).then(|| self.word().to_string())
    }
}

/// The compiled bundle of a profile (§4.1 to §4.3).
pub fn bundle(profile: Profile) -> Vec<Rule> {
    use Action::*;
    use Trigger::*;
    match profile {
        Profile::Interactive => vec![],
        Profile::Classic => vec![
            Rule::new(TurnEndClean, Review, Some(3)),
            Rule::new(Settled, Review, Some(3)),
            Rule::new(VerdictChanges, Forward, Some(3)),
            Rule::new(Settled, CloseSeat, None),
        ],
        Profile::Unattended => vec![
            Rule::new(TurnEndClean, Review, Some(3)),
            Rule::new(VerdictChanges, Forward, Some(3)),
            Rule::new(Settled, CloseSeat, None),
            Rule::new(Stalled, Replace, Some(1)),
            Rule::new(Quota, Failover, Some(2)),
        ],
    }
}

/// The rows in force at a place: none while its auto-advance is off (§5.3: `auto = false` is no policy); else the
/// owner's `[[policy]]` rows when there are any, else the profile's bundle.
pub fn rules(place: &Place) -> Vec<Rule> {
    if !place.auto {
        return vec![];
    }
    if !place.policy.is_empty() {
        return place.policy.clone();
    }
    bundle(Profile::of(place))
}

/// Phase 2 (O2-10) live policy rows: preserves pre-O2-11 `classic` behavior for fresh places
/// (`profile: None`, `auto: true`, `way` in `team`/`strict` or `review_paths` set) while Phase 3 (O2-11)
/// flips new places to `interactive` by default.
pub fn live_rules(place: &Place) -> Vec<Rule> {
    if !place.auto {
        return vec![];
    }
    if !place.policy.is_empty() {
        return place.policy.clone();
    }
    match place.profile.as_deref() {
        Some(_) => bundle(Profile::of(place)),
        None if matches!(place.way.as_str(), "team" | "strict")
            || !place.review_paths.is_empty() =>
        {
            bundle(Profile::Classic)
        }
        None => vec![],
    }
}

/// Whether the policy pass (`run.rs`) acts at this place in live mode (O2-10 switch): every place with active rules,
/// including `classic` (which replaces `advance.rs` Part B), `unattended`, and explicit `[[policy]]` rows.
pub fn drives(place: &Place) -> bool {
    !rules(place).is_empty()
}

/// Whether the policy pass acts at this place under `orch.kernel = "shadow"` rollback (leaving `classic` with its
/// bundle to `advance.rs`), and whether U2's dirty-tree settle gate applies (not legacy `REPORT.md` `classic` places).
pub fn drives_in_shadow(place: &Place) -> bool {
    !rules(place).is_empty()
        && (Profile::of(place) == Profile::Unattended || !place.policy.is_empty())
}

/// An agent's close needs the core's receipt: the owner's `proof = core`, or the unattended profile's default.
pub fn core_proof(place: &Place) -> bool {
    place.proof == "core" || Profile::of(place) == Profile::Unattended
}

/// U3: how long a tool permission prompt waits before the core denies it; `None`: never (every other profile).
pub fn deny_after_ms(place: &Place) -> Option<u64> {
    (place.auto && Profile::of(place) == Profile::Unattended).then(|| {
        let mins = place
            .deny_after_min
            .map(u64::from)
            .filter(|&m| m > 0)
            .unwrap_or(DENY_AFTER_MIN);
        mins.saturating_mul(60_000)
    })
}

/// The identity a policy action runs as.
pub fn identity(place: &Path) -> String {
    format!("policy:{}", place.display())
}

/// Checks the owner's rows as Settings and the playbook card check them: at most `ROWS_MAX`, `max` in
/// `1..=MAX_LIMIT`, and no row twice.
pub fn check(rows: &[Rule]) -> Result<(), String> {
    if rows.len() > ROWS_MAX {
        return Err(format!("at most {ROWS_MAX} [[policy]] rows"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for r in rows {
        if r.max.is_some_and(|m| m == 0 || m > MAX_LIMIT) {
            return Err(format!("a [[policy]] max is 1 to {MAX_LIMIT}"));
        }
        if !seen.insert((r.on, r.act)) {
            return Err(format!("[[policy]] {} is there twice", r.line()));
        }
    }
    Ok(())
}

/// U1: what the core saw of the writer's last turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WriterFacts {
    pub turn_ended: bool,
    /// A tracked file has changes (untracked files do not count).
    pub dirty: bool,
    /// `HEAD` moved since the seat started.
    pub moved: bool,
    /// A verdict exists at `HEAD`.
    pub verdict_at_head: bool,
}

/// U1: derived completion. The model writes nothing; `task settle` is optional.
pub fn turn_end_clean(f: &WriterFacts) -> bool {
    f.turn_ended && !f.dirty && f.moved && !f.verdict_at_head
}

/// The facts of one open item the triggers are read from. Each `Some` names the episode the trigger belongs to: the
/// same episode never acts twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemFacts {
    /// `(writer seat, its HEAD)` when `turn_end_clean` holds.
    pub turn_end_clean: Option<String>,
    /// The revision at which the item settled (signal or pass).
    pub settled: Option<String>,
    /// The verdict at the current revision: its time and whether it passed.
    pub verdict: Option<(u64, bool)>,
    /// The stalled writer seat and since when.
    pub stalled: Option<String>,
    /// The writer seat at its usage limit, and until when.
    pub quota: Option<String>,
}

/// The triggers that fire on `f`, each with its episode.
pub fn fired(f: &ItemFacts) -> Vec<(Trigger, String)> {
    let verdict = f.verdict.map(|(at, pass)| {
        let t = if pass {
            Trigger::VerdictPass
        } else {
            Trigger::VerdictChanges
        };
        (t, at.to_string())
    });
    [
        (Trigger::TurnEndClean, f.turn_end_clean.clone()),
        (Trigger::Settled, f.settled.clone()),
    ]
    .into_iter()
    .filter_map(|(t, e)| Some((t, e?)))
    .chain(verdict)
    .chain(
        [
            (Trigger::Stalled, f.stalled.clone()),
            (Trigger::Quota, f.quota.clone()),
        ]
        .into_iter()
        .filter_map(|(t, e)| Some((t, e?))),
    )
    .collect()
}

/// What the policy did with one row on one item: how many times it acted, the last episode it saw, and whether its
/// limit was reported (once). Stored on the item (`Task.policy`), so a restart keeps the count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Tally {
    pub rule: String,
    #[serde(default)]
    pub count: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub episode: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// Failed tries in a row: a failure does not spend its episode until `ERR_TRIES`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub errors: u8,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// A row's action that fails is tried again on the next passes, at most this many times in a row; then the row stops
/// and the item reads `needs_you` (MF-6: never a silent dead end, never a loop).
pub const ERR_TRIES: u8 = 3;

/// What one step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// The action ran: the row's count moves.
    Acted,
    /// Its precondition did not hold (or it reported the limit): the episode is spent, the count is not.
    Skipped,
    /// It failed: tried again until `ERR_TRIES` (a judge's failure at once: its receipt is the owner's to read).
    Failed,
}

/// U6: a writer `replace` stopped, waiting for its exit proof before its replacement starts. Stored on the item
/// (`Task.replacing`), so a core restart still completes or escalates it (K8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PendingReplace {
    /// The stopped seat's session.
    pub old: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::api::AgentKind>,
    /// Its agent's identity at the stop, the key of the Destroyed proof.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc_id: Option<crate::proc_id::ProcId>,
    /// When it was stopped (ms).
    pub at: u64,
}

/// One planned step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Do the row's action for this episode.
    Act { rule: Rule, episode: String },
    /// The row reached its `max`: the item reads `needs_you` with `reason`.
    Limit {
        rule: Rule,
        episode: String,
        reason: String,
    },
}

/// The steps the rows in force take on the fired triggers, given what they already did (`tally`). An episode a row
/// already saw does nothing; a row at its `max` reports its limit once and then stays quiet.
pub fn plan(rules: &[Rule], fired: &[(Trigger, String)], tally: &[Tally]) -> Vec<Step> {
    let mut out = vec![];
    for rule in rules {
        let Some((_, episode)) = fired.iter().find(|(t, _)| *t == rule.on) else {
            continue;
        };
        let key = rule.key();
        let had = tally.iter().find(|t| t.rule == key);
        if had.is_some_and(|t| t.episode == *episode || t.stopped) {
            continue;
        }
        let count = had.map_or(0, |t| t.count);
        match rule.max {
            Some(max) if count >= max => out.push(Step::Limit {
                rule: *rule,
                episode: episode.clone(),
                reason: format!(
                    "policy {} reached its limit of {max}; the owner decides what happens next",
                    rule.line()
                ),
            }),
            _ => out.push(Step::Act {
                rule: *rule,
                episode: episode.clone(),
            }),
        }
    }
    out
}

/// `tally` after `step` did `done`. True when this failure used the row's last try: the row stops (as at its limit)
/// and the item reads `needs_you`. A failure before that leaves the episode unseen, so the next pass tries again.
pub fn record(tally: &mut Vec<Tally>, step: &Step, done: Done) -> bool {
    let (rule, episode, limit) = match step {
        Step::Act { rule, episode } => (rule, episode, false),
        Step::Limit { rule, episode, .. } => (rule, episode, true),
    };
    let key = rule.key();
    let at = match tally.iter().position(|t| t.rule == key) {
        Some(at) => at,
        None => {
            tally.push(Tally {
                rule: key,
                ..Tally::default()
            });
            tally.len() - 1
        }
    };
    let t = &mut tally[at];
    if done == Done::Failed && !limit {
        t.errors = t.errors.saturating_add(1);
        if t.errors < ERR_TRIES && rule.act != Action::Judge {
            return false;
        }
        t.stopped = true;
    }
    t.episode = episode.clone();
    t.stopped |= limit;
    if done == Done::Acted && !limit {
        t.count = t.count.saturating_add(1);
    }
    if done != Done::Failed {
        t.errors = 0;
    }
    done == Done::Failed && !limit
}

/// U6: what `replace` does after its `agent stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterStop {
    /// Exit is proved: a new seat starts with `--follows` the stopped one.
    StartFollows,
    /// Exit is not proved (K8): no new seat; the coordinator and the owner hear it.
    Escalate,
}

/// U6, K8: only a proved `Destroyed` lets a replacement start.
pub fn after_stop(fate: crate::proc_id::Fate) -> AfterStop {
    match fate {
        crate::proc_id::Fate::Destroyed => AfterStop::StartFollows,
        crate::proc_id::Fate::Unknown => AfterStop::Escalate,
    }
}

#[cfg(test)]
mod tests;
