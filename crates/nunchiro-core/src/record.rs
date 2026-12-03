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
}

impl Record {
    /// The delivery summary `serve status --json` shows.
    pub fn delivery(&self) -> Delivery {
        let days = self.detail.iter().map(|(day, d)| {
            let count = d.latency.iter().sum();
            let summary = DaySummary {
                count,
                p50_ms: rank(&d.latency, count, 50),
                p95_ms: rank(&d.latency, count, 95),
                drops: d.drops.clone(),
            };
            (day.clone(), summary)
        });
        Delivery {
            days: days.collect(),
            recent: self.sends.clone(),
        }
    }
}

/// The upper edge of the bucket holding the `pct` percentile of `count` samples (nearest rank).
fn rank(buckets: &[u64], count: u64, pct: u64) -> Option<u64> {
    let want = (count * pct).div_ceil(100).max(1);
    let mut seen = 0;
    let at = buckets.iter().position(|n| {
        seen += n;
        seen >= want
    })?;
    Some(EDGES[at.min(EDGES.len() - 1)])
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
    record.detail.retain(|day, _| *day >= first);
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
            eprintln!(
                "delivery record not kept: {} is not a plain file",
                path.display()
            );
            return None;
        }
        Err(e) => {
            eprintln!("delivery record not kept: {e}");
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
        eprintln!(
            "delivery record not kept: {} is unreadable and {kept} are set aside already",
            path.display()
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
            eprintln!("delivery record not kept: unreadable and not moved aside: {e}");
            None
        }
    }
}

fn change(home: &Path, f: impl FnOnce(&mut Record)) {
    let _one = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut record) = load(home) else {
        return;
    };
    trim(&mut record, crate::queue::now_ms());
    f(&mut record);
    let written = serde_json::to_vec(&record)
        .map_err(|e| e.to_string())
        .and_then(|bytes| crate::store::atomic_write(&home.join(FILE), &bytes));
    if let Err(e) = written {
        eprintln!("delivery record not kept: {e}");
    }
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
        let day = r.days.entry(today.clone()).or_default();
        day.delivered = day.delivered.saturating_add(u64::from(delivered));
        day.resent = day.resent.saturating_add(u64::from(resent));
        day.person = day.person.saturating_add(u64::from(person));
        let detail = r.detail.entry(today).or_default();
        if let Some(ms) = sent.latency_ms.filter(|_| delivered) {
            detail.latency.resize(EDGES.len() + 1, 0);
            let at = EDGES
                .iter()
                .position(|edge| ms <= *edge)
                .unwrap_or(EDGES.len());
            detail.latency[at] = detail.latency[at].saturating_add(1);
        }
        for reason in reasons {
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

/// Removes the record's temporary files a killed core left (`store::atomic_write` names them `record.<id>.tmp`).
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
}
