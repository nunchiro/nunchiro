use crate::{
    accounts::Agent,
    usage::{Budget, DAY, Detail, Filter, detail},
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

// 2026-10-28 12:00:00 UTC; the tests' zone is UTC+9 (no DST), so the last local day of a range is October 28 and the
// first one of 90 days is July 31.
const NOW: i64 = 1_793_188_800;
const ZONE: i64 = 9 * 3600;
/// The first local day after each of the 13 weeks, counted from the first day of the range: 6 days, then 7 each.
const ENDS: [i64; 13] = [6, 13, 20, 27, 34, 41, 48, 55, 62, 69, 76, 83, 90];

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ns-usage-detail-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("usage")).unwrap();
    fs::canonicalize(dir).unwrap()
}
fn first_day() -> i64 {
    (NOW + ZONE).div_euclid(DAY) - 89
}
/// Antigravity turns of (epoch second, tokens).
fn turns(home: &Path, rows: &[(i64, u64)]) {
    let text: String = rows
        .iter()
        .map(|(ts, n)| {
            json!({"ts": ts, "provider": "antigravity", "model": "gemini-2.5-pro", "project": "/p", "session": "a1",
                "input": n, "output": 0, "cache_read": 0, "cache_write": 0, "thinking": 0})
            .to_string()
                + "\n"
        })
        .collect();
    fs::write(home.join("usage/acp.jsonl"), text).unwrap();
}
/// One Claude message of 10 tokens at each time.
fn claude(dir: &Path, times: &[&str]) {
    fs::create_dir_all(dir.join("projects/p")).unwrap();
    let text: String = times
        .iter()
        .map(|at| {
            json!({"type": "assistant", "timestamp": at, "cwd": "/p", "sessionId": "c1", "message": {"id": at,
                "model": "claude-opus-5-5", "usage": {"input_tokens": 10, "output_tokens": 0}}})
            .to_string()
                + "\n"
        })
        .collect();
    fs::write(dir.join("projects/p/a.jsonl"), text).unwrap();
}
/// One Codex turn of 10 tokens at each time.
fn codex(dir: &Path, times: &[&str]) {
    fs::create_dir_all(dir.join("sessions/2026")).unwrap();
    let mut text =
        json!({"timestamp": times[0], "type": "session_meta", "payload": {"id": "x1", "cwd": "/p"}})
            .to_string() + "\n";
    for (i, at) in times.iter().enumerate() {
        text += &json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": {
            "total_token_usage": {"total_tokens": (i + 1) * 10},
            "last_token_usage": {"input_tokens": 10, "output_tokens": 0}}}})
        .to_string();
        text.push('\n');
    }
    fs::write(dir.join("sessions/2026/r.jsonl"), text).unwrap();
}
fn read(home: &Path, days: u32, account: Option<&str>) -> Detail {
    let own = |a: Agent| {
        Some(home.join(if a == Agent::Claude {
            "claude"
        } else {
            "codex"
        }))
    };
    let filter = Filter::new(account.map(String::from), None);
    detail(
        home,
        &own,
        NOW,
        &|_| ZONE,
        days,
        &filter,
        &mut Budget::request(),
    )
    .unwrap()
}
/// The active days of each provider as a window gets them.
fn by_provider(d: &Detail) -> serde_json::Value {
    serde_json::to_value(d).unwrap()["active_days_by_provider"].clone()
}

#[test]
fn ninety_days_are_a_week_of_6_days_and_12_of_7_that_end_today() {
    let h = home("weeks");
    let d = read(&h, 90, None);
    let spans: Vec<i64> = d.series.iter().map(|b| i64::from(b.span_days)).collect();
    assert_eq!(spans, [6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7]);
    let mut day = first_day();
    for b in &d.series {
        assert_eq!(b.day, day, "each week starts where the one before ends");
        assert_eq!(b.start, day * DAY - ZONE);
        assert_eq!(b.span_secs, u64::from(b.span_days) * DAY as u64);
        day += i64::from(b.span_days);
    }
    assert_eq!(
        day - 1,
        (NOW + ZONE).div_euclid(DAY),
        "the last week ends today"
    );
    fs::remove_dir_all(&h).unwrap();
}

#[test]
fn a_record_at_the_edge_of_a_week_counts_in_that_week() {
    let h = home("edges");
    // The first and the last second of each week, each with its own number of tokens; the last week is read at NOW.
    let at = |day: i64| (first_day() + day) * DAY - ZONE;
    let mut rows = vec![(at(0) - 1, 1_000_000)];
    let mut want = Vec::new();
    let mut from = 0;
    for (w, end) in ENDS.into_iter().enumerate() {
        let (first, last) = (100 + w as u64, 1000 * (1 + w as u64));
        rows.push((at(from), first));
        rows.push(((at(end) - 1).min(NOW), last));
        want.push(first + last);
        from = end;
    }
    turns(&h, &rows);
    let d = read(&h, 90, None);
    let got: Vec<u64> = d.series.iter().map(|b| b.antigravity.tokens).collect();
    assert_eq!(got, want);
    assert_eq!(d.total.tokens, want.iter().sum::<u64>());
    fs::remove_dir_all(&h).unwrap();
}

#[test]
fn each_provider_has_its_own_active_days() {
    let h = home("providers");
    // Local days: Claude August 5 and October 28 (twice), Codex October 28, Antigravity October 26 to 28.
    claude(
        &h.join("claude"),
        &[
            "2026-07-30T14:59:59Z", // July 30 there, the day before the range
            "2026-08-05T03:00:00Z",
            "2026-10-27T15:00:00Z",
            "2026-10-28T11:00:00Z",
        ],
    );
    codex(&h.join("codex"), &["2026-10-28T10:00:00Z"]);
    turns(&h, &[(NOW - 2 * DAY, 10), (NOW - DAY, 10), (NOW - 600, 10)]);
    let d = read(&h, 90, None);
    assert_eq!(d.active_days, 4, "a day of two providers counts once");
    assert_eq!(
        by_provider(&d),
        json!({"claude": 2, "codex": 1, "antigravity": 3})
    );
    let d = read(&h, 7, None);
    assert_eq!(
        by_provider(&d),
        json!({"claude": 1, "codex": 1, "antigravity": 3}),
        "only the days of the range"
    );
    fs::remove_dir_all(&h).unwrap();
}

#[test]
fn active_days_of_a_provider_follow_the_account_filter() {
    let h = home("filter");
    fs::write(
        h.join("accounts.toml"),
        "version = 1\n[[accounts]]\nagent = \"claude\"\nid = \"abcd1234\"\nlabel = \"Work\"\n",
    )
    .unwrap();
    claude(&h.join("claude"), &["2026-10-27T03:00:00Z"]);
    claude(
        &h.join("accounts/claude/abcd1234"),
        &["2026-10-24T03:00:00Z", "2026-10-25T03:00:00Z"],
    );
    codex(&h.join("codex"), &["2026-10-28T10:00:00Z"]);
    for (account, claude, codex) in [
        (None, 3, 1),
        (Some("claude:own"), 1, 0),
        (Some("claude:abcd1234"), 2, 0),
        (Some("codex:own"), 0, 1),
    ] {
        let d = read(&h, 90, account);
        assert_eq!(d.active_days, claude + codex, "{account:?}");
        assert_eq!(
            by_provider(&d),
            json!({"claude": claude, "codex": codex, "antigravity": 0}),
            "{account:?}"
        );
    }
    fs::remove_dir_all(&h).unwrap();
}
