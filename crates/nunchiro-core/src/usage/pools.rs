//! Per-pool quota facts for the staffing router: where a staffed Codex seat writes its limits, and how fresh each
//! quota window of a pool is. A staffed Codex seat runs in its own home (`<home>/codex-seats/<key>`), so its
//! rollouts never reach the account folder the usage scan reads: the more work goes to Codex seats, the older the
//! newest scanned record gets. `seat_limits` reads the newest rollout of each seat home, limits only.
//!
//! A seat writes its own home. So a seat home is read as untrusted input: never through a link, under small caps,
//! and a record stamped in the future is not believed.
use super::{AgyLimits, Budget, DAY, Limit, MAX_LINE, Row};
use crate::accounts::{
    Agent, OWN,
    billing::{Overage, codex_overage},
};
use crate::api::{AgentKind, Session};
use nunchiro_vocab::Freshness;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

/// A window seen at most this long ago is fresh.
pub const FRESH_SECS: i64 = 10 * 60;
/// A window seen at most this long ago is still fresh when no seat of its pool started since.
pub const FRESH_IDLE_SECS: i64 = 60 * 60;
/// How far ahead of the core's clock a record's own time may be. Further ahead, it is not believed.
const CLOCK_SKEW: i64 = 120;
/// What one seat home's read may spend: (entries, files, bytes).
const SEAT_CAP: (usize, usize, u64) = (20_000, 2_000, 64 << 20);
/// The most seat homes one read opens.
const SEATS_MAX: usize = 256;

/// The key a live Codex row's seat home is named by, and the account folder it runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatRow<'a> {
    pub key: &'a str,
    /// None: "Your own".
    pub config_dir: Option<&'a Path>,
}

impl<'a> SeatRow<'a> {
    /// A Codex session row's seat: its artifacts key, else its id (`sandbox::daily::seat_codex_home`).
    pub fn of(row: &'a Session) -> Option<Self> {
        (row.kind == AgentKind::Codex).then(|| Self {
            key: row.artifacts.as_deref().unwrap_or(&row.id),
            config_dir: row.config_dir.as_deref(),
        })
    }
}

/// One seat home's rollout folder and the pool it spends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatFolder {
    pub folder: PathBuf,
    pub agent: Agent,
    /// The account id (`accounts::OWN` for "Your own").
    pub account: String,
}

/// The rollout folder of each live Codex seat that has its own home, with the account it runs on. A seat home or a
/// `sessions` folder that is a link is left out.
pub fn seat_folders(home: &Path, live: &[SeatRow<'_>]) -> Vec<SeatFolder> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for row in live {
        if out.len() >= SEATS_MAX || !seen.insert(row.key) {
            continue;
        }
        let Some(seat) = crate::sandbox::daily::seat_codex_home(home, row.key) else {
            continue;
        };
        let folder = seat.join(super::subfolder(Agent::Codex));
        let real = seat.parent().is_some_and(super::real_dir)
            && super::real_dir(&seat)
            && super::real_dir(&folder);
        if !real {
            continue;
        }
        // An account folder is `<home>/accounts/<agent>/<id>`, as `observe_limit` reads it.
        let account = match row.config_dir {
            None => OWN.to_string(),
            Some(dir) => match dir.file_name().and_then(|n| n.to_str()) {
                Some(id) => id.to_string(),
                None => continue,
            },
        };
        out.push(SeatFolder {
            folder,
            agent: Agent::Codex,
            account,
        });
    }
    out
}

/// What the seats of one account last wrote about its limits: each window from the newest record that has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatLimits {
    /// The time of the newest record.
    pub at: i64,
    pub session: Option<Limit>,
    pub weekly: Option<Limit>,
    /// When each window was seen. A record may carry one window and not the other, so the two times differ.
    pub session_at: Option<i64>,
    pub weekly_at: Option<i64>,
    pub overage: Overage,
}

impl SeatLimits {
    /// Takes from `other` each window it saw later, and its overage when its newest record is the later one.
    fn merge(&mut self, other: SeatLimits) {
        if other.session_at > self.session_at {
            (self.session, self.session_at) = (other.session, other.session_at);
        }
        if other.weekly_at > self.weekly_at {
            (self.weekly, self.weekly_at) = (other.weekly, other.weekly_at);
        }
        if other.at > self.at {
            (self.at, self.overage) = (other.at, other.overage);
        }
    }
}

/// The newest limits record in `file`, by the record's own time.
fn newest_in(file: &Path, now: i64) -> Option<SeatLimits> {
    let (handle, meta) = super::open_regular(file)?;
    if meta.len() > SEAT_CAP.2 {
        return None;
    }
    let mut reader = BufReader::with_capacity(64 << 10, handle.take(meta.len()));
    let mut buf = Vec::with_capacity(MAX_LINE + 1);
    let (mut session, mut weekly) = (None, None);
    let mut overage = (i64::MIN, Overage::Unknown);
    while let Ok(true) = super::next_line(&mut reader, &mut buf) {
        let Ok(line) = std::str::from_utf8(&buf) else {
            continue;
        };
        let Some((at, s, w)) = super::codex_limits(line, now) else {
            continue;
        };
        // A seat writes this file: a record from the future would stay the newest one for good.
        if at > now + CLOCK_SKEW {
            continue;
        }
        super::keep_newest(&mut session, at, s);
        super::keep_newest(&mut weekly, at, w);
        if at >= overage.0
            && let Ok(v) = serde_json::from_str::<Value>(line)
        {
            overage = (at, codex_overage(&v["payload"]["rate_limits"]));
        }
    }
    let at = [session.map(|s| s.0), weekly.map(|w| w.0)]
        .into_iter()
        .flatten()
        .max()?;
    Some(SeatLimits {
        at,
        session: session.map(|s| s.1),
        weekly: weekly.map(|w| w.1),
        session_at: session.map(|s| s.0),
        weekly_at: weekly.map(|w| w.0),
        overage: overage.1,
    })
}

/// The newest limits record of each account's seat homes, by account id: the newest rollout file of each folder is
/// read, nothing else.
pub fn seat_limits(folders: &[SeatFolder], now: i64) -> BTreeMap<String, SeatLimits> {
    let mut out: BTreeMap<String, SeatLimits> = BTreeMap::new();
    for seat in folders {
        let mut budget = Budget::new(SEAT_CAP.0, SEAT_CAP.1, SEAT_CAP.2);
        let mut files = vec![];
        super::walk_candidates(&seat.folder, 0, now - 8 * DAY, &mut files, &mut budget);
        let Some((_, newest)) = files.into_iter().max() else {
            continue;
        };
        let Some(found) = newest_in(&newest, now) else {
            continue;
        };
        match out.get_mut(&seat.account) {
            Some(kept) => kept.merge(found),
            None => {
                out.insert(seat.account.clone(), found);
            }
        }
    }
    out
}

/// Puts each window an account's seats saw later into its Codex row, so the row shows what its staffed seats last
/// saw. Each window keeps its own time: a seat record with one window never makes the other one look newer.
pub fn with_seat_limits(rows: &mut [Row], seats: &BTreeMap<String, SeatLimits>) {
    fn later(limit: &mut Option<Limit>, at: &mut Option<i64>, seat: (Option<Limit>, Option<i64>)) {
        if seat.0.is_some() && seat.1 >= *at {
            (*limit, *at) = seat;
        }
    }
    for row in rows.iter_mut().filter(|r| r.agent == Agent::Codex) {
        let Some(seat) = seats.get(&row.id) else {
            continue;
        };
        later(
            &mut row.session,
            &mut row.session_at,
            (seat.session, seat.session_at),
        );
        later(
            &mut row.weekly,
            &mut row.weekly_at,
            (seat.weekly, seat.weekly_at),
        );
        row.limits_at = row.limits_at.max(Some(seat.at));
    }
}

/// One quota window of a pool, as last seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowFacts {
    /// `session`, `weekly`, an extra window's own key (`seven_day_opus`) or an Antigravity bucket id (`gemini-5h`).
    pub key: String,
    /// None: never seen.
    pub left_pct: Option<u8>,
    pub resets_at: Option<i64>,
    pub seen_at: Option<i64>,
    pub freshness: Freshness,
}

/// When a window is judged: now, and the last start of a seat on its pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub now: i64,
    pub last_start: Option<i64>,
}

/// How far a window's numbers can be trusted. Never seen, or a window that has reset since, is `Unknown`: unknown
/// is never read as unlimited.
pub fn freshness(
    left_pct: Option<u8>,
    resets_at: Option<i64>,
    seen_at: Option<i64>,
    seen: Seen,
) -> Freshness {
    let (Some(left), Some(at)) = (left_pct, seen_at) else {
        return Freshness::Unknown;
    };
    if resets_at.is_some_and(|r| r <= seen.now) {
        return Freshness::Unknown;
    }
    if left == 0 {
        return Freshness::Exhausted;
    }
    let age = seen.now - at;
    if age < -CLOCK_SKEW {
        return Freshness::Unknown;
    }
    let idle = seen.last_start.is_none_or(|start| start <= at);
    if age <= FRESH_SECS || (age <= FRESH_IDLE_SECS && idle) {
        Freshness::Fresh
    } else {
        Freshness::Stale
    }
}

fn window(key: &str, limit: Option<Limit>, seen_at: Option<i64>, seen: Seen) -> WindowFacts {
    let (left_pct, resets_at) = (limit.map(|l| l.left_pct), limit.map(|l| l.resets_at));
    WindowFacts {
        key: key.to_string(),
        left_pct,
        resets_at,
        seen_at: limit.and(seen_at),
        freshness: freshness(left_pct, resets_at, limit.and(seen_at), seen),
    }
}

/// A usage row's windows: `session` and `weekly` (unknown when the row has none), then each extra window.
/// A row with a fresh week and no session number is a plan with only a weekly limit: no `session` is listed, as an
/// unknown one would close the whole account. The row cannot tell that plan from a session window that was malformed,
/// or that reset since the record: those count as "none" too while the week is fresh (at most `FRESH_IDLE_SECS`).
/// The worst result is one start on a used 5-hour limit, and the account change after a limit covers that.
/// `session` and `weekly` are judged by their own times; an extra window comes with the row's status record.
/// A limit mark ahead (the agent printed "limit reached" on a session's screen) makes every window exhausted.
pub fn row_windows(row: &Row, seen: Seen) -> Vec<WindowFacts> {
    let mut out = vec![
        window("session", row.session, row.session_at, seen),
        window("weekly", row.weekly, row.weekly_at, seen),
    ];
    if row.session.is_none() && out[1].freshness == Freshness::Fresh {
        out.remove(0);
    }
    out.extend(
        row.extra_limits
            .iter()
            .map(|e| window(&e.key, Some(e.limit), row.limits_at, seen)),
    );
    if row.limit_resets.is_some() {
        for w in &mut out {
            w.freshness = Freshness::Exhausted;
        }
    }
    out
}

/// Antigravity's buckets as windows, keyed by bucket id. A disabled bucket is unavailable: nothing left, no reset.
pub fn agy_windows(limits: &AgyLimits, seen: Seen) -> Vec<WindowFacts> {
    limits
        .groups
        .iter()
        .flat_map(|g| &g.buckets)
        .map(|b| {
            let left = if b.disabled { 0 } else { b.left_pct };
            let resets_at = b.resets_at.filter(|_| !b.disabled);
            WindowFacts {
                key: b.id.clone(),
                left_pct: Some(left),
                resets_at,
                seen_at: Some(limits.updated_at),
                freshness: if b.disabled {
                    Freshness::Exhausted
                } else {
                    freshness(Some(left), resets_at, Some(limits.updated_at), seen)
                },
            }
        })
        .collect()
}

/// What is left on the windows that bind one choice: the smallest share, and the worst freshness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Headroom {
    /// The smallest remaining share over the windows that were seen; none when none was.
    pub left_pct: Option<u8>,
    pub freshness: Freshness,
    /// When exhausted: the latest reset among the exhausted windows, where one is known.
    pub retry_at: Option<i64>,
}

impl Headroom {
    /// The share a router may count on: nothing when the windows are unknown or exhausted.
    pub fn usable_pct(&self) -> u8 {
        match self.freshness {
            Freshness::Fresh | Freshness::Stale => self.left_pct.unwrap_or(0),
            Freshness::Unknown | Freshness::Exhausted => 0,
        }
    }
}

/// The headroom over `windows`, the windows that bind one choice. No window at all is unknown.
pub fn headroom<'a>(windows: impl IntoIterator<Item = &'a WindowFacts>) -> Headroom {
    let mut out = Headroom {
        left_pct: None,
        freshness: Freshness::Fresh,
        retry_at: None,
    };
    let mut any = false;
    for w in windows {
        any = true;
        out.freshness = out.freshness.max(w.freshness);
        if let Some(left) = w.left_pct {
            out.left_pct = Some(out.left_pct.map_or(left, |kept| kept.min(left)));
        }
        if w.freshness == Freshness::Exhausted {
            out.retry_at = out.retry_at.max(w.resets_at);
        }
    }
    if !any {
        out.freshness = Freshness::Unknown;
    }
    out
}

#[cfg(test)]
#[path = "pools_tests.rs"]
mod tests;
