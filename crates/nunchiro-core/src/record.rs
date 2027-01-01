//! A record of delivery and core restarts for `nunchiro serve status`: per local day, prompts delivered, prompts the
//! core sent again by itself after a dropped Enter, and prompts that needed a person; per core start that found
//! running sessions, how many ran before and how many came back. Per day also the time from queued to delivered (in
//! buckets) and the drops by reason, and the newest sends' ends by send id and agent process. Counts and ids only,
//! never message text. A missing file reads
//! as empty; an unreadable one is moved aside (its history kept) and a new one started; a write that fails is logged:
//! the record never stops a delivery or a start.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "record.json";
/// Days kept, and shown.
pub const DAYS: u64 = 30;
const DAY_MS: u64 = 86_400_000;
/// Restart rows, and lost agents remembered, kept at most, whatever their age.
const RESTARTS: usize = 200;
/// Unreadable records kept aside at most; past it the record is left as it is and nothing more is counted.
const ASIDE: usize = 5;
const BROKEN: &str = "record.broken-";
/// Sends' ends kept, newest last.
const RECENT: usize = 100;
/// Upper edges (ms) of the latency buckets, queued to delivered; one more bucket holds anything longer. SETTLE (3 s) and
/// TYPING_QUIET (5 s) are edges, so a change to either shows as a move between buckets.
const EDGES: [u64; 12] = [
    250, 500, 1_000, 2_000, 3_000, 5_000, 10_000, 30_000, 60_000, 300_000, 1_800_000, 3_600_000,
];
const BUCKETS: usize = EDGES.len() + 1;
/// Drop reasons besides the saved settle marks (`delivery::SETTLE_MARKS`); any other is not counted or kept.
const OTHER_REASONS: [&str; 7] = [
    "enter_dropped_behind",
    "gave_up",
    "failed",
    "canceled",
    "uncertain_crash",
    "uncertain_timeout",
    "uncertain_incarnation",
];
/// Fixed lists of delivery safety contract states and uncertain reasons kept on `Sent`.
const STATES: [&str; 3] = ["retry", "submitted", "uncertain"];
const REASONS: [&str; 3] = ["crash", "timeout", "incarnation"];
const UNCERTAIN_DROPS: [&str; 3] = [
    "uncertain_crash",
    "uncertain_timeout",
    "uncertain_incarnation",
];
/// Longest id a kept send may carry; a longer one is a damaged file, not a send.
const ID_MAX: usize = 128;
static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub delivered: u64,
    pub resent: u64,
    pub person: u64,
}

/// A day's delivery detail: delivered prompts per latency bucket (`EDGES`), and drops by reason.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Detail {
    pub latency: Vec<u64>,
    pub drops: BTreeMap<String, u64>,
}

/// How one send ended (`delivered`) or why its Enter was dropped. Ids only, never its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    pub send_id: String,
    pub session: String,
    /// The agent process it went to, `pid:start` as `lost` names it: a new one after each restart of the agent. None
    /// for a session without a terminal (ACP).
    pub incarnation: Option<String>,
    pub at_ms: u64,
    pub outcome: String,
    /// Queued to delivered; a delivery only.
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `serve status --json`'s `delivery`: per day the delivered prompts' latency (`p50_ms`, `p95_ms`: the upper edge of
/// the bucket that holds it; the last bucket reads as its lower edge, 1 h) and the drops; then the newest sends.
#[derive(Debug, Serialize)]
pub struct Delivery {
    pub days: BTreeMap<String, DaySummary>,
    pub recent: Vec<Sent>,
}

#[derive(Debug, Serialize)]
pub struct DaySummary {
    pub count: u64,
    pub p50_ms: Option<u64>,
    pub p95_ms: Option<u64>,
    pub drops: BTreeMap<String, u64>,
    pub uncertain: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restart {
    pub at_ms: u64,
    pub before: usize,
    pub after: usize,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Local `YYYY-MM-DD` to that day's counts.
    pub days: BTreeMap<String, Day>,
    pub restarts: Vec<Restart>,
    /// Agents (`pid:start`) a restart counted lost. A core killed before its next save leaves them named running in
    /// sessions.json; the next start does not count them again.
    pub lost: Vec<String>,
    /// Local `YYYY-MM-DD` to that day's delivery detail. Absent when empty, so a record without it writes as before.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub detail: BTreeMap<String, Detail>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<Sent>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) faults: crate::digest::faults::Counts,
}

/// The record as `serve status --json` showed it before the delivery detail: days, restarts and lost agents only.
#[derive(Debug, Serialize)]
pub struct Legacy<'a> {
    pub days: &'a BTreeMap<String, Day>,
    pub restarts: &'a Vec<Restart>,
    pub lost: &'a Vec<String>,
}

/// A drop reason the record counts and keeps.
pub fn known(reason: &str) -> bool {
    crate::delivery::SETTLE_MARKS.contains(&reason) || OTHER_REASONS.contains(&reason)
}

impl Record {
    /// The `record` value of `serve status --json`, as it was before `delivery` (which alone shows the new detail).
    pub fn legacy(&self) -> Legacy<'_> {
        Legacy {
            days: &self.days,
            restarts: &self.restarts,
            lost: &self.lost,
        }
    }
    /// The delivery summary `serve status --json` shows. A count past the largest number reads as it.
    pub fn delivery(&self) -> Delivery {
        let days = self.detail.iter().map(|(day, d)| {
            let count = d.latency.iter().fold(0u64, |a, n| a.saturating_add(*n));
            let uncertain = UNCERTAIN_DROPS.iter().fold(0u64, |a, k| {
                a.saturating_add(d.drops.get(*k).copied().unwrap_or(0))
            });
            let summary = DaySummary {
                count,
                p50_ms: rank(&d.latency, count, 50),
                p95_ms: rank(&d.latency, count, 95),
                drops: d.drops.clone(),
                uncertain,
            };
            (day.clone(), summary)
        });
        Delivery {
            days: days.collect(),
            recent: self.sends.clone(),
        }
    }
}

/// The upper edge of the bucket holding the `pct` percentile of `count` samples (nearest rank); none without samples.
/// In u128, so no count a file holds can overflow it.
fn rank(buckets: &[u64], count: u64, pct: u64) -> Option<u64> {
    if count == 0 {
        return None;
    }
    let want = (u128::from(count) * u128::from(pct)).div_ceil(100).max(1);
    let mut seen = 0u128;
    let at = buckets.iter().position(|n| {
        seen += u128::from(*n);
        seen >= want
    })?;
    Some(EDGES[at.min(EDGES.len() - 1)])
}

/// `YYYY-MM-DD`, as `loops::today` writes it.
fn is_day(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// The record of the last `DAYS` days in `home`; empty when the file is missing or unreadable.
pub fn read(home: &Path) -> Record {
    let mut record: Record = std::fs::read(home.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    trim(&mut record, crate::queue::now_ms());
    record
}

fn trim(record: &mut Record, now: u64) {
    let since = now.saturating_sub((DAYS - 1) * DAY_MS);
    let first = crate::loops::today(since);
    record.days.retain(|day, _| *day >= first);
    // A day ahead of tomorrow is a clock that jumped or a damaged file; so is a key that is no date.
    let last = crate::loops::today(now.saturating_add(DAY_MS));
    record
        .detail
        .retain(|day, _| is_day(day) && *day >= first && *day <= last);
    for d in record.detail.values_mut() {
        if d.latency.len() != BUCKETS {
            d.latency.clear(); // another bucket list is no histogram of these edges
        }
        d.drops.retain(|reason, _| known(reason));
    }
    record.sends.retain(|s| {
        s.at_ms >= since
            && s.at_ms <= now.saturating_add(DAY_MS)
            && (s.outcome == "delivered" || known(&s.outcome))
            && [&s.send_id, &s.session].iter().all(|id| id.len() <= ID_MAX)
            && s.incarnation.as_ref().is_none_or(|i| i.len() <= ID_MAX)
    });
    for s in &mut record.sends {
        if !s.state.as_deref().is_some_and(|v| STATES.contains(&v)) {
            s.state = None;
        }
        if !s.reason.as_deref().is_some_and(|v| REASONS.contains(&v)) {
            s.reason = None;
        }
    }
    let over = record.sends.len().saturating_sub(RECENT);
    record.sends.drain(..over);
    record.restarts.retain(|r| r.at_ms >= since);
    let over = record.restarts.len().saturating_sub(RESTARTS);
    record.restarts.drain(..over);
    let over = record.lost.len().saturating_sub(RESTARTS);
    record.lost.drain(..over);
}

/// The record to change: `None` when it must be left as it is (not a plain file, or unreadable and not moved aside).
fn load(home: &Path) -> Option<Record> {
    let path = home.join(FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Record::default()),
        Ok(m) if m.is_file() => {}
        Ok(_) => {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Receipts,
                format_args!(
                    "delivery record not kept: {} is not a plain file",
                    path.display()
                ),
            );
            return None;
        }
        Err(e) => {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Receipts,
                format_args!("delivery record not kept: {e}"),
            );
            return None;
        }
    }
    if let Some(record) = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        return Some(record);
    }
    let kept = std::fs::read_dir(home).map_or(ASIDE, |d| {
        d.filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(BROKEN))
            .count()
    });
    if kept >= ASIDE {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Receipts,
            format_args!(
                "delivery record not kept: {} is unreadable and {kept} are set aside already",
                path.display()
            ),
        );
        return None;
    }
    let aside = home.join(format!("{BROKEN}{}.json", crate::queue::now_ms()));
    match std::fs::rename(&path, &aside) {
        Ok(()) => {
            eprintln!(
                "delivery record unreadable: moved to {}; a new one starts",
                aside.display()
            );
            Some(Record::default())
        }
        Err(e) => {
            crate::digest::faults::record(
                home,
                crate::digest::faults::Place::Receipts,
                format_args!("delivery record not kept: unreadable and not moved aside: {e}"),
            );
            None
        }
    }
}

fn change(home: &Path, f: impl FnOnce(&mut Record)) {
    change_if(home, |r| {
        f(r);
        true
    });
}

/// Reuse an existing delivery record, never create one just for a warning.
pub(crate) fn checkpoint_faults(home: &Path) {
    let faults = crate::digest::faults::snapshot(home);
    if !faults.is_empty()
        && home
            .join(FILE)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
    {
        change_if(home, |r| r.faults != faults);
    }
}

fn change_if(home: &Path, f: impl FnOnce(&mut Record) -> bool) {
    let _one = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut record) = load(home) else {
        return;
    };
    trim(&mut record, crate::queue::now_ms());
    if !f(&mut record) {
        return;
    }
    let faults = crate::digest::faults::snapshot(home);
    if !faults.is_empty() {
        record.faults = faults;
    }
    let written = serde_json::to_vec(&record)
        .map_err(|e| e.to_string())
        .and_then(|bytes| crate::store::atomic_write(&home.join(FILE), &bytes));
    if let Err(e) = written {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Receipts,
            format_args!("delivery record not kept: {e}"),
        );
    }
}

/// Flips the newest row for `(send_id, incarnation)` from `retry` to `submitted` or `uncertain` (with `reason`),
/// adding one to today's `drops["uncertain_<reason>"]` when `uncertain`. Any other row is left alone (idempotent).
pub(crate) fn resolve(
    home: &Path,
    send_id: &str,
    incarnation: Option<&str>,
    state: &str,
    reason: Option<&str>,
) {
    let ok = match state {
        "submitted" => true,
        "uncertain" => reason.is_some_and(|r| REASONS.contains(&r)),
        _ => false,
    };
    if !ok {
        return;
    }
    change_if(home, |r| {
        let Some(row) = r
            .sends
            .iter_mut()
            .rev()
            .find(|s| s.send_id == send_id && s.incarnation.as_deref() == incarnation)
        else {
            return false;
        };
        if row.state.as_deref() != Some("retry") {
            return false;
        }
        row.state = Some(state.into());
        row.reason = (state == "uncertain").then(|| reason.unwrap().into());
        if state == "uncertain"
            && let Some(why) = reason
        {
            let key = format!("uncertain_{why}");
            if known(&key) {
                let today = crate::loops::today(crate::queue::now_ms());
                let detail = r.detail.entry(today).or_default();
                let n = detail.drops.entry(key).or_default();
                *n = n.saturating_add(1);
            }
        }
        true
    });
}

/// Today's counts go up: a prompt delivered (`resent` when the core sent it again after a dropped Enter), or one that
/// needed a person.
pub(crate) fn count(home: &Path, delivered: bool, resent: bool, person: bool) {
    change(home, |r| {
        let day = r
            .days
            .entry(crate::loops::today(crate::queue::now_ms()))
            .or_default();
        day.delivered = day.delivered.saturating_add(u64::from(delivered));
        day.resent = day.resent.saturating_add(u64::from(resent));
        day.person = day.person.saturating_add(u64::from(person));
    });
}

/// A send ended or its Enter was dropped: `sent` joins the newest sends, a delivery's latency goes into today's
/// buckets, and each of `reasons` counts as a drop today. The day's counts go up as `count` does (`delivered` when
/// `sent.outcome` is `delivered`). One write for all of it.
pub(crate) fn sent(home: &Path, sent: Sent, reasons: &[&str], resent: bool, person: bool) {
    change(home, |r| {
        let today = crate::loops::today(crate::queue::now_ms());
        let delivered = sent.outcome == "delivered";
        // A drop alone makes no day: the day's counts read as before the detail.
        if delivered || resent || person {
            let day = r.days.entry(today.clone()).or_default();
            day.delivered = day.delivered.saturating_add(u64::from(delivered));
            day.resent = day.resent.saturating_add(u64::from(resent));
            day.person = day.person.saturating_add(u64::from(person));
        }
        let detail = r.detail.entry(today).or_default();
        if let Some(ms) = sent.latency_ms.filter(|_| delivered) {
            detail.latency.resize(BUCKETS, 0);
            let at = EDGES
                .iter()
                .position(|edge| ms <= *edge)
                .unwrap_or(EDGES.len());
            detail.latency[at] = detail.latency[at].saturating_add(1);
        }
        for reason in reasons.iter().filter(|r| known(r)) {
            let n = detail.drops.entry((*reason).into()).or_default();
            *n = n.saturating_add(1);
        }
        r.sends.push(sent);
        let over = r.sends.len().saturating_sub(RECENT);
        r.sends.drain(..over);
    });
}

/// A core start: each agent (`pid:start`) the last core ran, and whether it came back. One counted lost before is
/// left out; with none left no row is written.
pub(crate) fn restart(home: &Path, running: &[(String, bool)]) {
    if running.is_empty() {
        return;
    }
    change(home, |r| {
        let ran: Vec<_> = running
            .iter()
            .filter(|(a, _)| !r.lost.contains(a))
            .collect();
        if ran.is_empty() {
            return;
        }
        r.restarts.push(Restart {
            at_ms: crate::queue::now_ms(),
            before: ran.len(),
            after: ran.iter().filter(|(_, back)| *back).count(),
        });
        r.lost
            .extend(ran.iter().filter(|(_, back)| !back).map(|(a, _)| a.clone()));
    });
}

/// Removes the record's temporary files a killed core left (`store::atomic_write` names them `record.<id>.tmp`),
/// and marks any leftover `retry` sends as `uncertain`/`crash`. Writes nothing when no `retry` row exists.
pub(crate) fn sweep(home: &Path) {
    let Ok(dir) = std::fs::read_dir(home) else {
        return;
    };
    for e in dir.filter_map(|e| e.ok()) {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("record.") && name.ends_with(".tmp") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    if !home.join(FILE).is_file() {
        return;
    }
    change_if(home, |r| {
        let mut crashed = 0u64;
        for s in &mut r.sends {
            if s.state.as_deref() == Some("retry") {
                s.state = Some("uncertain".into());
                s.reason = Some("crash".into());
                crashed = crashed.saturating_add(1);
            }
        }
        if crashed == 0 {
            return false;
        }
        let today = crate::loops::today(crate::queue::now_ms());
        let detail = r.detail.entry(today).or_default();
        let n = detail.drops.entry("uncertain_crash".into()).or_default();
        *n = n.saturating_add(crashed);
        true
    });
}

/// `YYYY-MM-DD HH:MM` local time, for the CLI.
pub fn when(at_ms: u64) -> String {
    let secs = (at_ms / 1000) as i64;
    let local = (secs + crate::usage::local_offset(secs)).rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}",
        crate::loops::today(at_ms),
        local / 3600,
        local % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> std::path::PathBuf {
        let home = std::env::temp_dir().join(format!("ns-record-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn a_broken_file_reads_empty_and_the_next_count_replaces_it() {
        let home = home("broken");
        std::fs::write(home.join(FILE), b"{\"days\": [not json").unwrap();
        assert_eq!(read(&home), Record::default());
        count(&home, true, false, false);
        let days = read(&home).days;
        assert_eq!(days.values().map(|d| d.delivered).sum::<u64>(), 1);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_count_into_a_missing_folder_is_only_logged() {
        let base = home("gone");
        let home = base.join("not-there");
        count(&home, true, true, false);
        restart(&home, &[("1:1".into(), true)]);
        assert_eq!(read(&home), Record::default());
        let _ = std::fs::remove_dir_all(base);
    }

    fn aside(home: &Path) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(home)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.to_string_lossy().contains("record.broken-"))
            .collect()
    }

    #[test]
    fn an_unreadable_record_is_moved_aside_not_overwritten() {
        use std::os::unix::fs::PermissionsExt;
        let home = home("aside");
        let mut old = Record::default();
        old.days.insert(
            crate::loops::today(crate::queue::now_ms()),
            Day {
                delivered: 7,
                ..Day::default()
            },
        );
        let bytes = serde_json::to_vec(&old).unwrap();
        std::fs::write(home.join(FILE), &bytes).unwrap();
        std::fs::set_permissions(home.join(FILE), std::fs::Permissions::from_mode(0o000)).unwrap();
        count(&home, true, false, false);
        let moved = aside(&home);
        assert_eq!(moved.len(), 1, "{moved:?}");
        std::fs::set_permissions(&moved[0], std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            std::fs::read(&moved[0]).unwrap(),
            bytes,
            "the history is kept"
        );
        assert_eq!(
            read(&home).days.values().map(|d| d.delivered).sum::<u64>(),
            1
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_folder_in_the_records_place_is_left_alone() {
        let home = home("folder");
        std::fs::create_dir(home.join(FILE)).unwrap();
        count(&home, true, false, false);
        assert!(home.join(FILE).is_dir());
        assert!(aside(&home).is_empty());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn counts_stop_at_the_largest_number() {
        let home = home("max");
        let mut full = Record::default();
        full.days.insert(
            crate::loops::today(crate::queue::now_ms()),
            Day {
                delivered: u64::MAX,
                resent: u64::MAX,
                person: u64::MAX,
            },
        );
        std::fs::write(home.join(FILE), serde_json::to_vec(&full).unwrap()).unwrap();
        count(&home, true, true, true);
        assert_eq!(read(&home), full);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_start_sweeps_temporary_files_a_killed_core_left() {
        let home = home("sweep");
        std::fs::write(home.join("record.abc123.tmp"), b"half").unwrap();
        std::fs::write(home.join("sessions.abc123.tmp"), b"not ours").unwrap();
        sweep(&home);
        assert!(!home.join("record.abc123.tmp").exists());
        assert!(home.join("sessions.abc123.tmp").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    fn one(send: &str, outcome: &str, latency_ms: Option<u64>) -> Sent {
        Sent {
            send_id: send.into(),
            session: "s1".into(),
            incarnation: Some("41:7".into()),
            at_ms: crate::queue::now_ms(),
            outcome: outcome.into(),
            latency_ms,
            state: None,
            reason: None,
        }
    }

    #[test]
    fn a_delivered_prompt_keeps_its_send_id_incarnation_and_latency() {
        let home = home("sent");
        let row = one("q1", "delivered", Some(1_200));
        sent(&home, row.clone(), &[], true, false);
        let record = read(&home);
        assert_eq!(record.sends, vec![row]);
        let day = &record.days[&crate::loops::today(crate::queue::now_ms())];
        assert_eq!((day.delivered, day.resent, day.person), (1, 1, 0));
        let summary = record.delivery();
        let today = &summary.days[&crate::loops::today(crate::queue::now_ms())];
        assert_eq!(
            (today.count, today.p50_ms, today.p95_ms),
            (1, Some(2_000), Some(2_000))
        );
        assert_eq!(summary.recent, record.sends);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn latency_percentiles_read_from_the_day_buckets() {
        let home = home("latency");
        for (n, ms) in [(10, 100), (9, 4_000), (1, 70_000)] {
            for _ in 0..n {
                sent(&home, one("q", "delivered", Some(ms)), &[], false, false);
            }
        }
        let summary = read(&home).delivery();
        let today = &summary.days[&crate::loops::today(crate::queue::now_ms())];
        assert_eq!(today.count, 20);
        assert_eq!(
            today.p50_ms,
            Some(250),
            "the 10th of 20 is in the bucket up to 250 ms"
        );
        assert_eq!(
            today.p95_ms,
            Some(5_000),
            "the 19th of 20 is in the bucket up to 5 s"
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn drops_count_per_reason_and_a_drop_is_no_delivery() {
        let home = home("drops");
        sent(
            &home,
            one("q1", "enter_dropped_blocked", None),
            &["enter_dropped_blocked"],
            false,
            false,
        );
        sent(
            &home,
            one("q1", "enter_dropped_blocked", None),
            &["enter_dropped_blocked"],
            false,
            false,
        );
        sent(&home, one("q2", "gave_up", None), &["gave_up"], false, true);
        sent(
            &home,
            one("q3", "delivered", Some(3_100)),
            &["settle_timeout"],
            false,
            false,
        );
        let record = read(&home);
        let today = crate::loops::today(crate::queue::now_ms());
        let day = &record.days[&today];
        assert_eq!((day.delivered, day.resent, day.person), (1, 0, 1));
        let summary = record.delivery();
        let drops = &summary.days[&today].drops;
        assert_eq!(drops["enter_dropped_blocked"], 2);
        assert_eq!(drops["gave_up"], 1);
        assert_eq!(drops["settle_timeout"], 1);
        assert_eq!(
            summary.days[&today].count, 1,
            "only a delivery has a latency"
        );
        assert_eq!(record.sends.len(), 4);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn only_the_newest_sends_are_kept_and_old_detail_goes() {
        let now = crate::queue::now_ms();
        let old = now - DAYS * DAY_MS;
        let mut record = Record::default();
        record
            .detail
            .insert(crate::loops::today(old), Detail::default());
        record
            .detail
            .insert(crate::loops::today(now), Detail::default());
        for i in 0..RECENT + 5 {
            record.sends.push(Sent {
                at_ms: if i == 0 { old } else { now },
                ..one(&format!("q{i}"), "delivered", Some(1))
            });
        }
        trim(&mut record, now);
        assert_eq!(record.detail.len(), 1);
        assert_eq!(record.sends.len(), RECENT);
        assert_eq!(
            record.sends.last().unwrap().send_id,
            format!("q{}", RECENT + 4)
        );
    }

    #[test]
    fn an_older_record_reads_and_an_empty_one_writes_no_new_keys() {
        let old = br#"{"days":{"2026-01-02":{"delivered":2,"resent":0,"person":0}},"restarts":[],"lost":[]}"#;
        let record: Record = serde_json::from_slice(old).unwrap();
        assert_eq!(record.days["2026-01-02"].delivered, 2);
        assert!(record.sends.is_empty() && record.detail.is_empty());
        let json = serde_json::to_value(Record::default()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"days": {}, "restarts": [], "lost": []})
        );
    }

    #[test]
    fn huge_bucket_counts_neither_panic_nor_wrap() {
        let today = crate::loops::today(crate::queue::now_ms());
        let mut record = Record::default();
        let mut put = |latency: Vec<u64>| {
            record.detail.insert(
                today.clone(),
                Detail {
                    latency,
                    ..Detail::default()
                },
            );
            let d = record.delivery();
            let d = &d.days[&today];
            (d.count, d.p50_ms, d.p95_ms)
        };
        let max = u64::MAX;
        assert_eq!(put(vec![max; 13]), (max, Some(250), Some(250)));
        let mut late = vec![0; 13];
        late[12] = max;
        late[0] = 1;
        assert_eq!(put(late), (max, Some(3_600_000), Some(3_600_000)));
        assert_eq!(
            put(vec![0; 13]),
            (0, None, None),
            "no samples: no percentile"
        );
        assert_eq!(put(vec![]), (0, None, None));
    }

    #[test]
    fn the_legacy_record_value_is_unchanged_and_a_drop_alone_makes_no_day() {
        let home = home("legacy");
        sent(
            &home,
            one("q1", "enter_dropped_blocked", None),
            &["enter_dropped_blocked"],
            false,
            false,
        );
        let record = read(&home);
        assert!(
            record.days.is_empty(),
            "a drop is no delivered, resent or person count"
        );
        let today = crate::loops::today(crate::queue::now_ms());
        assert_eq!(
            record.delivery().days[&today].drops["enter_dropped_blocked"],
            1
        );
        sent(&home, one("q2", "delivered", Some(10)), &[], false, false);
        let record = read(&home);
        let legacy = serde_json::to_value(record.legacy()).unwrap();
        assert_eq!(
            legacy,
            serde_json::json!({
                "days": {today: {"delivered": 1, "resent": 0, "person": 0}},
                "restarts": [],
                "lost": [],
            })
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn corrupted_detail_and_sends_are_bounded_on_load_and_rewrite() {
        let home = home("corrupt");
        let now = crate::queue::now_ms();
        let today = crate::loops::today(now);
        let tomorrow = crate::loops::today(now + DAY_MS);
        let far = crate::loops::today(now + 3 * DAY_MS);
        let mut sends: Vec<serde_json::Value> = (0..150)
            .map(|i| {
                serde_json::json!({"send_id": format!("q{i}"), "session": "s1", "incarnation": null,
                "at_ms": now, "outcome": "delivered", "latency_ms": 1})
            })
            .collect();
        sends[149]["at_ms"] = (now + 3 * DAY_MS).into();
        sends[148]["outcome"] = "x".repeat(1_000).into();
        sends[147]["send_id"] = "y".repeat(1_000).into();
        let raw = serde_json::json!({
            "days": {}, "restarts": [], "lost": [],
            "detail": {
                today.clone(): {"latency": vec![1; 20], "drops": {"gave_up": 2, "z".repeat(1_000): 5}},
                tomorrow.clone(): {"latency": [1, 2], "drops": {}},
                far: {"latency": [], "drops": {"gave_up": 1}},
                "not-a-day": {"latency": [], "drops": {"gave_up": 1}},
                "2026-12-04x": {"latency": [], "drops": {"gave_up": 1}},
            },
            "sends": sends,
        });
        std::fs::write(home.join(FILE), serde_json::to_vec(&raw).unwrap()).unwrap();
        let check = |record: &Record| {
            let days: Vec<_> = record.detail.keys().cloned().collect();
            assert!(
                days.iter().all(|d| *d == today || *d == tomorrow),
                "{days:?}"
            );
            assert!(
                record
                    .detail
                    .values()
                    .all(|d| d.latency.is_empty() || d.latency.len() == 13)
            );
            assert!(
                record
                    .detail
                    .values()
                    .all(|d| d.drops.keys().all(|k| known(k)))
            );
            assert!(record.sends.len() <= RECENT);
            assert!(record.sends.iter().all(|s| s.at_ms <= now + DAY_MS
                && s.send_id.len() <= 128
                && (s.outcome == "delivered" || known(&s.outcome))));
        };
        let record = read(&home);
        check(&record);
        assert_eq!(record.detail[&today].drops["gave_up"], 2);
        assert!(
            record.detail[&tomorrow].latency.is_empty(),
            "a bucket list of another length is no histogram"
        );
        sent(&home, one("q-new", "delivered", Some(1)), &[], false, false);
        let rewritten: Record =
            serde_json::from_slice(&std::fs::read(home.join(FILE)).unwrap()).unwrap();
        check(&rewritten);
        assert_eq!(rewritten.sends.last().unwrap().send_id, "q-new");
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn an_unknown_reason_is_not_counted() {
        let home = home("unknown");
        sent(
            &home,
            one("q1", "enter_dropped_blocked", None),
            &["no_such_reason"],
            false,
            false,
        );
        assert!(read(&home).detail.values().all(|d| d.drops.is_empty()));
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn days_and_restarts_older_than_thirty_days_go() {
        let now = crate::queue::now_ms();
        let old = now - DAYS * DAY_MS;
        let mut record = Record::default();
        record.days.insert(
            crate::loops::today(old),
            Day {
                delivered: 9,
                ..Day::default()
            },
        );
        record.days.insert(crate::loops::today(now), Day::default());
        record.restarts.push(Restart {
            at_ms: old,
            before: 3,
            after: 1,
        });
        for _ in 0..RESTARTS + 5 {
            record.restarts.push(Restart {
                at_ms: now,
                before: 1,
                after: 1,
            });
        }
        trim(&mut record, now);
        assert_eq!(record.days.len(), 1);
        assert!(!record.days.contains_key(&crate::loops::today(old)));
        assert_eq!(record.restarts.len(), RESTARTS);
        assert!(record.restarts.iter().all(|r| r.at_ms == now));
    }

    fn retry_row(send: &str, incarnation: &str) -> Sent {
        Sent {
            incarnation: Some(incarnation.into()),
            state: Some("retry".into()),
            ..one(send, "delivered", Some(500))
        }
    }

    #[test]
    fn a_retry_row_resolves_once_by_send_and_incarnation() {
        let home = home("resolve-once");
        sent(&home, retry_row("q1", "41:7"), &[], false, false);
        sent(&home, retry_row("q1", "42:8"), &[], false, false);
        // Only the matching (send_id, incarnation) row flips.
        resolve(&home, "q1", Some("41:7"), "submitted", None);
        let rec = read(&home);
        assert_eq!(rec.sends[0].state.as_deref(), Some("submitted"));
        assert_eq!(rec.sends[0].reason, None);
        assert_eq!(rec.sends[1].state.as_deref(), Some("retry"));
        // Calling resolve again on an already-resolved row is a no-op (idempotent).
        resolve(&home, "q1", Some("41:7"), "uncertain", Some("timeout"));
        let rec2 = read(&home);
        assert_eq!(rec2.sends[0].state.as_deref(), Some("submitted"));
        assert_eq!(rec2.sends[0].reason, None);
        assert!(
            rec2.detail
                .values()
                .all(|d| !d.drops.contains_key("uncertain_timeout"))
        );
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn an_uncertain_send_counts_by_reason_and_leaves_the_day_counts() {
        let home = home("uncertain-counts");
        sent(&home, retry_row("q1", "41:7"), &[], false, false);
        sent(&home, retry_row("q2", "41:7"), &[], false, false);
        sent(&home, retry_row("q3", "41:7"), &[], false, false);
        resolve(&home, "q1", Some("41:7"), "uncertain", Some("timeout"));
        resolve(&home, "q2", Some("41:7"), "uncertain", Some("incarnation"));
        resolve(&home, "q3", Some("41:7"), "uncertain", Some("crash"));
        let rec = read(&home);
        let today = crate::loops::today(crate::queue::now_ms());
        let day = &rec.days[&today];
        assert_eq!((day.delivered, day.resent, day.person), (3, 0, 0));
        let summary = rec.delivery();
        let d = &summary.days[&today];
        assert_eq!(d.drops["uncertain_timeout"], 1);
        assert_eq!(d.drops["uncertain_incarnation"], 1);
        assert_eq!(d.drops["uncertain_crash"], 1);
        assert_eq!(d.uncertain, 3);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_start_turns_left_retry_rows_uncertain_and_writes_nothing_without_one() {
        use std::os::unix::fs::MetadataExt;
        let home = home("sweep-retry");
        // Without a record file, sweep creates nothing.
        sweep(&home);
        assert!(!home.join(FILE).exists());
        // With only resolved/stateless rows, sweep writes nothing (inode unchanged).
        sent(&home, one("q0", "delivered", Some(100)), &[], false, false);
        let ino_before = std::fs::metadata(home.join(FILE)).unwrap().ino();
        sweep(&home);
        assert_eq!(
            std::fs::metadata(home.join(FILE)).unwrap().ino(),
            ino_before,
            "no retry row: sweep must not rewrite record.json"
        );
        // Leftover retry rows flip to uncertain/crash and count once each.
        sent(&home, retry_row("q1", "41:7"), &[], false, false);
        sent(&home, retry_row("q2", "41:7"), &[], false, false);
        sweep(&home);
        let rec = read(&home);
        assert_eq!(rec.sends[0].state, None);
        assert_eq!(rec.sends[1].state.as_deref(), Some("uncertain"));
        assert_eq!(rec.sends[1].reason.as_deref(), Some("crash"));
        assert_eq!(rec.sends[2].state.as_deref(), Some("uncertain"));
        assert_eq!(rec.sends[2].reason.as_deref(), Some("crash"));
        let today = crate::loops::today(crate::queue::now_ms());
        let d = &rec.delivery().days[&today];
        assert_eq!(d.drops["uncertain_crash"], 2);
        assert_eq!(d.uncertain, 2);
        // Second sweep writes nothing and does not double-count.
        let ino_after = std::fs::metadata(home.join(FILE)).unwrap().ino();
        sweep(&home);
        assert_eq!(std::fs::metadata(home.join(FILE)).unwrap().ino(), ino_after);
        assert_eq!(read(&home).delivery().days[&today].uncertain, 2);
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn rows_without_a_state_write_no_new_keys_and_a_damaged_state_is_cleared() {
        let row = one("q1", "delivered", Some(100));
        let json = serde_json::to_value(&row).unwrap();
        assert!(json.get("state").is_none());
        assert!(json.get("reason").is_none());
        let back: Sent = serde_json::from_value(json).unwrap();
        assert_eq!(back, row);
        let now = crate::queue::now_ms();
        let mut record = Record::default();
        record.sends.push(Sent {
            state: Some("bogus_state".into()),
            reason: Some("bogus_reason".into()),
            ..one("q2", "delivered", Some(100))
        });
        trim(&mut record, now);
        assert_eq!(record.sends.len(), 1, "damaged state keeps the row");
        assert_eq!(record.sends[0].state, None);
        assert_eq!(record.sends[0].reason, None);
    }
}
