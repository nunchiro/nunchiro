//! A goal run's budget and a place's daily budget (mockup docs/design/lead-structure-m5/index.html, F4): a share of each
//! account's week, read from the weekly records Nunchiro already keeps (`usage::Limit`: Claude's status line, Codex's
//! rollouts). The user sets both shares (`run-budget`, `day-budget`); an agent never does. At 80% of either the user gets
//! one card (per run, per place and day); at 100% the goal run stops cleanly. An account with no weekly record counts
//! as unknown: it is said, and it never stops anything.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The choices of `Place.run_budget` and `Place.day_budget` (percent of the week; 0: none).
pub const RUN_BUDGETS: [u8; 4] = [10, 25, 50, 0];
pub const DAY_BUDGETS: [u8; 3] = [20, 40, 0];
const RUN_BUDGET: u8 = 25;
const DAY_BUDGET: u8 = 40;
/// The card comes at this share of a budget.
pub const NEAR: u8 = 80;
/// What the card's yes adds, in points of the week, for this run or this day.
pub const EXTRA: u8 = 10;
/// A reset time that moves by less than this is the same week.
const WEEK_JITTER: i64 = 3_600;

pub(super) fn run_default() -> u8 {
    RUN_BUDGET
}
pub(super) fn is_run_default(b: &u8) -> bool {
    *b == RUN_BUDGET
}
pub(super) fn day_default() -> u8 {
    DAY_BUDGET
}
pub(super) fn is_day_default(b: &u8) -> bool {
    *b == DAY_BUDGET
}

/// One account's use since a tally began, in points of its week.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Spent {
    /// Week used (percent) when the tally began, or when its week reset since.
    pub start: u8,
    /// The week's reset (Unix seconds) the record had then.
    pub window: i64,
    /// Week used at the last record.
    pub last: u8,
    /// Points used in weeks that reset since the tally began.
    #[serde(default)]
    pub carried: u8,
}
impl Spent {
    pub fn used(&self) -> u8 {
        self.last
            .saturating_sub(self.start)
            .saturating_add(self.carried)
    }
    /// How `used` was made: the reading the count starts from, the last one, and what was counted before a fall.
    fn how(&self) -> String {
        let mut how = format!("{}% → {}%", self.start, self.last);
        if self.carried > 0 {
            how += &format!(
                ", plus {} before the reading fell or the week reset",
                self.carried
            );
        }
        how
    }
}

/// What one budget has used so far, by account (`<agent>:<account id>`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Tally {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, Spent>,
    /// Accounts in use with no weekly record: said on the card, never counted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    /// The 80% card was raised (once).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carded: bool,
    /// Points the user's yes on the card added.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub extra: u8,
    /// It is at 100% of the share in force (`settle`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out: bool,
    /// The user said Stop at the limit on its card: no card again for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub declined: bool,
    /// A run's tally: the run is stopped by a budget (its own, or the day's), until a budget is raised.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub halted: bool,
}
fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// A place's tally for one local day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Day {
    /// Days since 1970-01-01, local.
    pub date: i64,
    #[serde(flatten)]
    pub tally: Tally,
}

/// One account's weekly record now: percent of the week used, and when the week resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Week {
    pub used: u8,
    pub resets_at: i64,
}

/// What a step found.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Quiet,
    /// 80% reached for the first time: raise the card.
    Near,
    /// 100% reached: stop the run.
    Out,
}

impl Tally {
    /// The most any known account used, in points of its week.
    pub fn used(&self) -> u8 {
        self.accounts.values().map(Spent::used).max().unwrap_or(0)
    }

    /// Takes the weekly records of the accounts in use (`in_use`, keys `<agent>:<id>`; `week` has the ones with a
    /// record) and says whether the card or the stop is due for a budget of `share` percent (0: none). An account in
    /// use with no record is unknown and counts nothing.
    pub fn step(&mut self, in_use: &[String], week: &BTreeMap<String, Week>, share: u8) -> Step {
        for key in in_use {
            match week.get(key) {
                Some(w) => {
                    self.unknown.retain(|k| k != key);
                    let s = self.accounts.entry(key.clone()).or_insert(Spent {
                        start: w.used,
                        window: w.resets_at,
                        last: w.used,
                        carried: 0,
                    });
                    // A new week began when its reset moved on by more than an hour; a reset that moves by seconds is
                    // the records disagreeing. What was used up to then is kept, and the new week counts from 0. A
                    // share that drops in the same week (the owner reset the account's meter, or a record was behind)
                    // is a new baseline: use since the fall counts, the fall itself is not use (a bot trial read "43
                    // of 40" for a project that used a few points).
                    let new_week = w.resets_at > s.window.saturating_add(WEEK_JITTER);
                    if new_week || w.used < s.last {
                        s.carried = s.carried.saturating_add(s.last.saturating_sub(s.start));
                        s.start = if new_week { 0 } else { w.used };
                    }
                    s.window = w.resets_at;
                    s.last = w.used;
                }
                None if !self.accounts.contains_key(key) && !self.unknown.contains(key) => {
                    self.unknown.push(key.clone());
                }
                None => {}
            }
        }
        self.settle(share)
    }

    /// The card or the stop from what is used against `share` (0: none) and the points the user added. Out follows
    /// the share in force: a budget raised or turned off, or the card's points, lift it; `Out` is said once each time.
    pub fn settle(&mut self, share: u8) -> Step {
        let limit = u16::from(share) + u16::from(self.extra);
        let used = u16::from(self.used());
        if share == 0 || used < limit {
            self.out = false;
        } else if !self.out {
            self.out = true;
            return Step::Out;
        } else {
            return Step::Quiet;
        }
        if share != 0 && !self.carded && used * 100 >= limit * u16::from(NEAR) {
            self.carded = true;
            return Step::Near;
        }
        Step::Quiet
    }

    /// The card's lines: each account's use against the limit, and each unknown one.
    pub fn lines(&self, share: u8, name: &dyn Fn(&str) -> String) -> Vec<String> {
        let limit = u16::from(share) + u16::from(self.extra);
        self.accounts
            .iter()
            .map(|(k, s)| format!("{}: {} of {limit}% of its week", name(k), s.used()))
            .chain(
                self.unknown
                    .iter()
                    .map(|k| format!("{}: usage unknown, not counted", name(k))),
            )
            .collect()
    }

    /// Each known account's readings behind the figure, for the room line (`Spent::how`).
    pub fn how(&self, name: &dyn Fn(&str) -> String) -> String {
        self.accounts
            .iter()
            .map(|(k, s)| format!("{} {}", name(k), s.how()))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Which budget a step is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Run,
    Day,
}

/// A step that wants something done: the card (`Step::Near`) or the stop (`Step::Out`).
#[derive(Debug)]
pub struct Found {
    pub scope: Scope,
    pub step: Step,
    /// The budget with what the user added, percent of the week.
    pub limit: u8,
    pub used: u8,
    /// The card's lines (`Tally::lines`).
    pub lines: Vec<String>,
    /// The readings behind `used` (`Tally::how`).
    pub how: String,
    /// The run's draft (`Direction.at`) or the day (days since 1970, local): a card answers only this one.
    pub key: i64,
    /// The user said Stop at the limit on its card: the stop raises no card again.
    pub declined: bool,
}

/// Today, in days since 1970 local, at `now_ms`.
pub fn today_of(now_ms: u64) -> i64 {
    let secs = (now_ms / 1000) as i64;
    (secs + crate::usage::local_offset(secs)).div_euclid(86_400)
}

/// The place's day reached its budget today (`now_ms`): an agent starts no new seat here (`agent_gate`).
pub fn day_out(p: &super::Place, now_ms: u64) -> bool {
    p.day
        .as_ref()
        .is_some_and(|d| d.date == today_of(now_ms) && d.tally.out)
}

/// The refusal of a new seat an agent starts in a place: what the goal run's gate refuses (`goal::seat_gate`), and
/// any new seat on a day that used its budget. The user's own starts are not gated by the day.
pub fn agent_gate(p: &super::Place, now_ms: u64) -> Result<(), String> {
    super::goal::seat_gate(p, now_ms)?;
    if day_out(p, now_ms) {
        return Err(DAY_OUT.into());
    }
    Ok(())
}
pub const DAY_OUT_START: &str = "this project used its daily budget today: answer its card (add 10% for today) or raise the daily budget, then Start";
pub const DAY_OUT: &str = "this project used its daily budget: no new seat an agent starts here today; the user can add 10% on its card or raise the daily budget";

/// Out and the run's stop from the shares in force (after new records, a yes on a card, or a rule the user changed):
/// a run is halted while its own budget or the day's is out, and starts again when neither is (unless its stop time
/// came). Returns the run's step when it was just halted.
fn settle_place(p: &mut super::Place, today: i64, now_ms: u64) -> Option<Step> {
    let day_out = match p.day.as_mut().filter(|d| d.date == today) {
        Some(day) => {
            day.tally.settle(p.day_budget);
            day.tally.out
        }
        None => false,
    };
    let run_share = p.run_budget;
    let d = p.direction.as_mut().filter(|d| d.runs())?;
    let t = d.budget.get_or_insert_with(Tally::default);
    t.settle(run_share);
    let over = t.out || day_out;
    if over && !t.halted {
        t.halted = true;
        d.stopped.get_or_insert(now_ms);
        return Some(Step::Out);
    }
    if !over && t.halted {
        t.halted = false;
        if !d.past_stop(now_ms) {
            d.stopped = None;
        }
    }
    None
}

impl super::Ledger {
    /// Takes the weekly records for the accounts `place`'s seats use (`in_use`), against today's tally and the goal
    /// run's, under the ledger's lock. A run is stopped here while its budget or the day's is out (`settle_place`).
    // shortcut: a run's tally begins at its first record after the Start, not at the Start itself; read the records at
    // the Start when a run's first minutes matter.
    pub fn budget_step(
        &self,
        place: &std::path::Path,
        in_use: &[String],
        week: &BTreeMap<String, Week>,
        today: i64,
        now_ms: u64,
        name: &dyn Fn(&str) -> String,
    ) -> Result<Vec<Found>, String> {
        self.change(|s| {
            let Some(p) = s.places.get_mut(place) else {
                return Ok((vec![], false));
            };
            let before = p.clone();
            let mut found = vec![];
            if p.day.as_ref().is_none_or(|d| d.date != today) {
                p.day = Some(Day {
                    date: today,
                    tally: Tally::default(),
                });
            }
            let (day_share, run_share) = (p.day_budget, p.run_budget);
            if let Some(day) = p.day.as_mut() {
                let step = day.tally.step(in_use, week, day_share);
                if step != Step::Quiet {
                    found.push(Found {
                        scope: Scope::Day,
                        limit: day_share.saturating_add(day.tally.extra),
                        used: day.tally.used(),
                        lines: day.tally.lines(day_share, name),
                        how: day.tally.how(name),
                        key: today,
                        declined: day.tally.declined,
                        step,
                    });
                }
            }
            if let Some(d) = p.direction.as_mut().filter(|d| d.runs()) {
                let t = d.budget.get_or_insert_with(Tally::default);
                if t.step(in_use, week, run_share) == Step::Near {
                    found.push(Found {
                        scope: Scope::Run,
                        limit: run_share.saturating_add(t.extra),
                        used: t.used(),
                        lines: t.lines(run_share, name),
                        how: t.how(name),
                        key: d.at as i64,
                        declined: t.declined,
                        step: Step::Near,
                    });
                }
            }
            if settle_place(p, today, now_ms).is_some()
                && let Some(d) = p.direction.as_ref()
                && let Some(t) = d.budget.as_ref()
            {
                found.push(Found {
                    scope: Scope::Run,
                    limit: run_share.saturating_add(t.extra),
                    used: t.used(),
                    lines: t.lines(run_share, name),
                    how: t.how(name),
                    key: d.at as i64,
                    declined: t.declined,
                    step: Step::Out,
                });
            }
            let changed = *p != before;
            Ok((found, changed))
        })
    }

    /// The user's answer on a budget card for the run the card read (`key`, its draft) or the day: the yes adds
    /// `EXTRA` points (also once it is out: the run goes on), the no is kept (no card again for it).
    pub fn budget_answer(
        &self,
        place: &std::path::Path,
        scope: Scope,
        key: i64,
        yes: bool,
        now_ms: u64,
    ) -> Result<(), String> {
        self.change(|s| {
            let p = s.places.get_mut(place).ok_or("no such place")?;
            let t = match scope {
                Scope::Day => p
                    .day
                    .as_mut()
                    .filter(|d| d.date == key)
                    .map(|d| &mut d.tally)
                    .ok_or("this budget card is for a day that is over")?,
                Scope::Run => p
                    .direction
                    .as_mut()
                    .filter(|d| d.runs() && d.at as i64 == key)
                    .and_then(|d| d.budget.as_mut())
                    .ok_or("this budget card is for a run that is over")?,
            };
            if yes {
                t.extra = t.extra.saturating_add(EXTRA);
            } else {
                t.declined = true;
            }
            settle_place(p, today_of(now_ms), now_ms);
            Ok(((), true))
        })
    }
}

/// The user changed a budget rule: out and the run's stop follow the new share at once (`settle_place`).
pub(super) fn resettle(p: &mut super::Place, now_ms: u64) {
    settle_place(p, today_of(now_ms), now_ms);
}

/// Checks a budget choice the user sends (`run-budget` or `day-budget`): a listed share, or `none`.
pub fn choice(op: &str, text: &str) -> Result<u8, String> {
    let (all, what): (&[u8], &str) = if op == "run-budget" {
        (
            &RUN_BUDGETS,
            "the goal run budget is 10, 25 or 50 percent of the week, or none",
        )
    } else {
        (
            &DAY_BUDGETS,
            "the daily budget is 20 or 40 percent of the week, or none",
        )
    };
    let n = if text == "none" {
        0
    } else {
        text.trim_end_matches('%').parse().unwrap_or(1)
    };
    all.contains(&n)
        .then_some(n)
        .ok_or_else(|| what.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn week(pairs: &[(&str, u8, i64)]) -> BTreeMap<String, Week> {
        pairs
            .iter()
            .map(|(k, used, resets_at)| {
                (
                    k.to_string(),
                    Week {
                        used: *used,
                        resets_at: *resets_at,
                    },
                )
            })
            .collect()
    }

    /// One card at 80% of the budget, once; the stop at 100%; the card's yes adds 10 points.
    #[test]
    fn the_card_comes_once_at_80_and_the_stop_at_100() {
        let use_ = ["claude:own".to_string()];
        let mut t = Tally::default();
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 30, 9)]), 25),
            Step::Quiet
        );
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 49, 9)]), 25),
            Step::Quiet
        );
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 50, 9)]), 25),
            Step::Near
        );
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 52, 9)]), 25),
            Step::Quiet,
            "once"
        );
        t.extra = EXTRA;
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 55, 9)]), 25),
            Step::Quiet,
            "25 + 10"
        );
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 65, 9)]), 25),
            Step::Out
        );
        assert!(t.out);
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 99, 9)]), 25),
            Step::Quiet,
            "stopped once"
        );
    }

    /// An account with no weekly record is unknown: said, never counted, never a stop; none means no budget.
    #[test]
    fn unknown_usage_never_stops() {
        let use_ = ["codex:work".to_string()];
        let mut t = Tally::default();
        for _ in 0..3 {
            assert_eq!(t.step(&use_, &BTreeMap::new(), 10), Step::Quiet);
        }
        assert_eq!(t.unknown, ["codex:work"]);
        assert_eq!(
            t.lines(10, &|k| k.to_string()),
            ["codex:work: usage unknown, not counted"]
        );
        let mut none = Tally::default();
        let use_ = ["claude:own".to_string()];
        none.step(&use_, &week(&[("claude:own", 0, 9)]), 0);
        assert_eq!(
            none.step(&use_, &week(&[("claude:own", 100, 9)]), 0),
            Step::Quiet
        );
    }

    /// A week that resets keeps what the old one used; each account is its own share of its own week.
    #[test]
    fn a_new_week_carries_what_the_old_one_used() {
        let use_ = ["claude:own".to_string(), "claude:work".to_string()];
        let mut t = Tally::default();
        t.step(
            &use_,
            &week(&[("claude:own", 90, 1), ("claude:work", 5, 7)]),
            25,
        );
        t.step(
            &use_,
            &week(&[("claude:own", 98, 1), ("claude:work", 10, 7)]),
            25,
        );
        // own's week reset: 8 points carried, 4 more in the new week.
        assert_eq!(
            t.step(
                &use_,
                &week(&[("claude:own", 4, 1 + 7 * 86_400), ("claude:work", 12, 7)]),
                25
            ),
            Step::Quiet
        );
        assert_eq!(t.accounts["claude:own"].used(), 12);
        assert_eq!(t.used(), 12);
    }

    /// A reset time that moves by a second (the records disagree a little) is the same week; one an hour later is a new
    /// one (a share that drops in the same week: `a_fall_in_the_same_week_is_a_new_baseline`).
    #[test]
    fn a_jitter_of_the_reset_time_is_the_same_week() {
        let use_ = ["claude:own".to_string()];
        let mut t = Tally::default();
        t.step(&use_, &week(&[("claude:own", 10, 1_000)]), 25);
        t.step(&use_, &week(&[("claude:own", 15, 1_001)]), 25);
        assert_eq!(t.used(), 5, "same week");
        t.step(&use_, &week(&[("claude:own", 2, 1_002 + 7 * 86_400)]), 25);
        assert_eq!(t.used(), 7, "a new week: 5 carried and 2 more");
    }

    /// A reading that falls in the same week (the owner reset the account's meter, or a record was behind) starts a
    /// new baseline: use since the fall counts, the fall itself is not use, and what came before it is kept. A bot
    /// trial read "43 of 40" for a project that used a few points.
    #[test]
    fn a_fall_in_the_same_week_is_a_new_baseline() {
        let use_ = ["claude:own".to_string()];
        let mut t = Tally::default();
        for used in [57, 11, 20] {
            t.step(&use_, &week(&[("claude:own", used, 9)]), 40);
        }
        assert_eq!(t.used(), 9);
        assert!(!t.out);
        assert_eq!(t.how(&|k| k.to_string()), "claude:own 11% → 20%");
        let mut before = Tally::default();
        for used in [50, 57, 11, 20] {
            before.step(&use_, &week(&[("claude:own", used, 9)]), 40);
        }
        assert_eq!(before.used(), 16, "7 before the fall, 9 after");
        assert_eq!(
            before.how(&|k| k.to_string()),
            "claude:own 11% → 20%, plus 7 before the reading fell or the week reset"
        );
        // A real overspend after the fall still stops.
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 51, 9)]), 40),
            Step::Out
        );
        assert_eq!(t.used(), 40);
    }

    /// Out follows the share in force: a raised or removed budget, or the card's added points, lift it.
    #[test]
    fn out_follows_the_share_in_force() {
        let use_ = ["claude:own".to_string()];
        let mut t = Tally::default();
        t.step(&use_, &week(&[("claude:own", 0, 9)]), 25);
        t.step(&use_, &week(&[("claude:own", 20, 9)]), 25);
        assert_eq!(
            t.step(&use_, &week(&[("claude:own", 25, 9)]), 25),
            Step::Out
        );
        assert!(t.out);
        assert_eq!(t.settle(50), Step::Quiet);
        assert!(!t.out, "raised to 50");
        assert_eq!(t.settle(25), Step::Out, "back to 25: out again");
        t.settle(0);
        assert!(!t.out, "none");
        t.settle(25);
        t.extra = EXTRA;
        t.settle(25);
        assert!(!t.out, "the card's 10 points");
    }

    #[test]
    fn only_the_listed_choices() {
        assert_eq!(choice("run-budget", "25"), Ok(25));
        assert_eq!(choice("run-budget", "none"), Ok(0));
        assert!(choice("run-budget", "40").is_err());
        assert_eq!(choice("day-budget", "40%"), Ok(40));
        assert!(choice("day-budget", "100").is_err());
    }
}
