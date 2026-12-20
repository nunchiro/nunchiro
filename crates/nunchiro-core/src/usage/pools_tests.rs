use super::*;
use crate::usage::{ExtraLimit, Window, agy_limits};
use std::fs;

// 2026-10-28 12:00:00 UTC.
const NOW: i64 = 1_793_188_800;

fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "ns-pools-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

fn row(agent: Agent, id: &str) -> Row {
    Row {
        agent,
        id: id.into(),
        today: 0,
        week: 0,
        partial: false,
        limit_resets: None,
        last_24h: Window::default(),
        last_7d: Window::default(),
        session: None,
        weekly: None,
        extra_limits: vec![],
        limits_at: None,
        session_at: None,
        weekly_at: None,
        link: None,
        unpriced_models: vec![],
        account_fingerprint: None,
    }
}

fn limit(left_pct: u8, resets_at: i64) -> Option<Limit> {
    Some(Limit {
        left_pct,
        resets_at,
    })
}

/// One Codex `token_count` line: the session window used `used5h` percent, the week `used7d`.
fn rollout_line(timestamp: &str, used5h: u32, used7d: u32) -> String {
    serde_json::json!({
        "timestamp": timestamp,
        "type": "event_msg",
        "payload": {
            "type": "token_count",
            "rate_limits": {
                "primary": {"used_percent": used5h, "window_minutes": 300, "resets_at": NOW + 3600},
                "secondary": {"used_percent": used7d, "window_minutes": 10080, "resets_at": NOW + 5 * DAY},
                "credits": {"has_credits": false, "unlimited": false},
                "plan_type": "prolite"
            }
        }
    })
    .to_string()
}

fn write_rollout(home: &Path, key: &str, name: &str, lines: &[String]) -> PathBuf {
    let dir = home.join(format!("codex-seats/{key}/sessions/2026/10/28"));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    fs::write(&file, lines.join("\n") + "\n").unwrap();
    file
}

const SEEN: Seen = Seen {
    now: NOW,
    last_start: None,
};

#[test]
fn a_staffed_codex_seats_limits_are_seen() {
    let h = home("seat-limits");
    // The account folder's own newest record is two hours old: 90% of the session window left.
    let mut rows = vec![row(Agent::Claude, "own"), row(Agent::Codex, "own")];
    rows[1].session = limit(90, NOW + 3600);
    rows[1].weekly = limit(80, NOW + 5 * DAY);
    rows[1].limits_at = Some(NOW - 7200);
    (rows[1].session_at, rows[1].weekly_at) = (Some(NOW - 7200), Some(NOW - 7200));
    // A staffed seat wrote a newer one in its own home, a minute ago.
    write_rollout(
        &h,
        "seat-1",
        "rollout-a.jsonl",
        &[
            rollout_line("2026-10-28T11:30:00Z", 20, 60),
            rollout_line("2026-10-28T11:59:00Z", 40, 75),
        ],
    );
    let live = [SeatRow {
        key: "seat-1",
        config_dir: None,
    }];
    let folders = seat_folders(&h, &live);
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].account, "own");
    assert_eq!(folders[0].agent, Agent::Codex);
    assert_eq!(folders[0].folder, h.join("codex-seats/seat-1/sessions"));
    let seats = seat_limits(&folders, NOW);
    assert_eq!(seats["own"].overage, Overage::Off);
    with_seat_limits(&mut rows, &seats);
    assert_eq!(rows[1].session, limit(60, NOW + 3600));
    assert_eq!(rows[1].weekly, limit(25, NOW + 5 * DAY));
    assert_eq!(rows[1].limits_at, Some(NOW - 60));
    // The Claude row of the same id is another pool: untouched.
    assert_eq!(rows[0].session, None);

    // A seat on an added account spends that account's pool, not "Your own".
    write_rollout(
        &h,
        "seat-2",
        "rollout-b.jsonl",
        &[rollout_line("2026-10-28T11:58:00Z", 99, 10)],
    );
    let work = h.join("accounts/codex/work");
    let live = [
        SeatRow {
            key: "seat-1",
            config_dir: None,
        },
        SeatRow {
            key: "seat-2",
            config_dir: Some(&work),
        },
    ];
    let seats = seat_limits(&seat_folders(&h, &live), NOW);
    assert_eq!(seats["own"].session, limit(60, NOW + 3600));
    assert_eq!(seats["work"].session, limit(1, NOW + 3600));
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn a_seat_home_is_read_as_untrusted_input() {
    use std::os::unix::fs::symlink;
    let h = home("seat-untrusted");
    // A record from the future would stay the newest for good: it is not believed.
    write_rollout(
        &h,
        "seat-1",
        "rollout-a.jsonl",
        &[
            rollout_line("2026-10-28T11:59:00Z", 40, 75),
            rollout_line("2031-01-01T00:00:00Z", 0, 0),
        ],
    );
    let live = [SeatRow {
        key: "seat-1",
        config_dir: None,
    }];
    let seats = seat_limits(&seat_folders(&h, &live), NOW);
    assert_eq!(seats["own"].at, NOW - 60);
    assert_eq!(seats["own"].session, limit(60, NOW + 3600));

    // A `sessions` folder that is a link is never walked, and a key that is no id names no folder.
    let outside = h.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(h.join("codex-seats/seat-3")).unwrap();
    symlink(&outside, h.join("codex-seats/seat-3/sessions")).unwrap();
    let live = [
        SeatRow {
            key: "seat-3",
            config_dir: None,
        },
        SeatRow {
            key: "../accounts",
            config_dir: None,
        },
        SeatRow {
            key: "gone",
            config_dir: None,
        },
    ];
    assert_eq!(seat_folders(&h, &live), vec![]);
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn unknown_is_never_unlimited_and_disabled_agy_bucket_is_unavailable() {
    // No window at all, and a row that never saw a limit: unknown, and nothing to count on.
    let none = headroom(&[]);
    assert_eq!(none.freshness, Freshness::Unknown);
    assert_eq!(none.usable_pct(), 0);
    let unseen = row_windows(&row(Agent::Claude, "own"), SEEN);
    assert_eq!(unseen.len(), 2);
    assert!(unseen.iter().all(|w| w.freshness == Freshness::Unknown));
    assert_eq!(headroom(&unseen).usable_pct(), 0);

    // One window seen and the other never: still unknown, never the seen window's 80.
    let mut half = row(Agent::Claude, "own");
    half.session = limit(80, NOW + 3600);
    half.limits_at = Some(NOW - 60);
    half.session_at = Some(NOW - 60);
    let h = headroom(&row_windows(&half, SEEN));
    assert_eq!(h.freshness, Freshness::Unknown);
    assert_eq!(h.left_pct, Some(80));
    assert_eq!(h.usable_pct(), 0);

    // Fresh for 10 minutes; for an hour while no seat of the pool started since.
    let at = |age: i64, last_start: Option<i64>| {
        freshness(
            Some(50),
            Some(NOW + 3600),
            Some(NOW - age),
            Seen {
                now: NOW,
                last_start,
            },
        )
    };
    assert_eq!(at(600, Some(NOW - 1)), Freshness::Fresh);
    assert_eq!(at(601, None), Freshness::Fresh);
    assert_eq!(at(601, Some(NOW - 700)), Freshness::Fresh);
    assert_eq!(at(601, Some(NOW - 30)), Freshness::Stale);
    assert_eq!(at(3601, None), Freshness::Stale);
    // Nothing left with the reset ahead is exhausted; a window that has reset since is unknown again.
    let seen_at = Some(NOW - 60);
    assert_eq!(
        freshness(Some(0), Some(NOW + 60), seen_at, SEEN),
        Freshness::Exhausted
    );
    assert_eq!(
        freshness(Some(0), Some(NOW - 1), seen_at, SEEN),
        Freshness::Unknown
    );
    assert_eq!(freshness(None, None, None, SEEN), Freshness::Unknown);

    // A model's own window counts when it is among the windows that bind: 5% of Opus is 5%.
    let mut full = half.clone();
    full.weekly = limit(70, NOW + 5 * DAY);
    full.weekly_at = Some(NOW - 60);
    full.extra_limits = vec![ExtraLimit {
        key: "seven_day_opus".into(),
        limit: Limit {
            left_pct: 5,
            resets_at: NOW + 5 * DAY,
        },
        window_mins: Some(10_080),
    }];
    let windows = row_windows(&full, SEEN);
    assert_eq!(headroom(&windows).usable_pct(), 5);
    assert_eq!(headroom(&windows[..2]).usable_pct(), 70);
    // A limit mark ahead is exhausted, whatever the numbers say.
    full.limit_resets = Some("11pm".into());
    assert_eq!(
        headroom(&row_windows(&full, SEEN)).freshness,
        Freshness::Exhausted
    );

    // Antigravity's own answer: a bucket never used prints the epoch as its reset, and no account identity.
    let raw = br#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[
      {"name":"Gemini Models","buckets":[
        {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.9323316216468811,"reset_time":"2026-12-26T21:46:57Z"},
        {"id":"gemini-5h","window":"5h","remaining_fraction":0.9053794145584106,"reset_time":"2026-12-20T10:10:18Z"}]},
      {"name":"Claude and GPT models","buckets":[
        {"id":"3p-weekly","window":"weekly","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"},
        {"id":"3p-5h","window":"5h","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z","disabled":true}]}]}}}"#;
    let limits = agy_limits::parse_output(raw, NOW).unwrap();
    assert_eq!(limits.account_fingerprint, None);
    let (unused, disabled) = (&limits.groups[1].buckets[0], &limits.groups[1].buckets[1]);
    assert_eq!((unused.left_pct, unused.resets_at), (100, None));
    assert_eq!((disabled.left_pct, disabled.resets_at), (0, None));
    let windows = agy_windows(&limits, SEEN);
    let of = |key: &str| windows.iter().find(|w| w.key == key).unwrap();
    assert_eq!(of("gemini-5h").freshness, Freshness::Fresh);
    assert_eq!(of("3p-weekly").freshness, Freshness::Fresh);
    assert_eq!(of("3p-5h").freshness, Freshness::Exhausted);
    assert_eq!(of("3p-5h").left_pct, Some(0));
    assert_eq!(headroom([of("3p-weekly"), of("3p-5h")]).usable_pct(), 0);
}

#[test]
fn a_session_only_record_leaves_an_old_weekly_window_stale() {
    let h = home("per-window");
    // Two hours ago the seat saw both windows; a minute ago it saw the session window only.
    let session_only = serde_json::json!({
        "timestamp": "2026-10-28T11:59:00Z",
        "type": "event_msg",
        "payload": {"type": "token_count", "rate_limits": {
            "primary": {"used_percent": 40, "window_minutes": 300, "resets_at": NOW + 3600}
        }}
    })
    .to_string();
    write_rollout(
        &h,
        "seat-1",
        "rollout-a.jsonl",
        &[rollout_line("2026-10-28T10:00:00Z", 20, 60), session_only],
    );
    let live = [SeatRow {
        key: "seat-1",
        config_dir: None,
    }];
    let mut rows = vec![row(Agent::Codex, "own")];
    with_seat_limits(&mut rows, &seat_limits(&seat_folders(&h, &live), NOW));
    assert_eq!(rows[0].session, limit(60, NOW + 3600));
    assert_eq!(rows[0].weekly, limit(40, NOW + 5 * DAY));
    let windows = row_windows(&rows[0], SEEN);
    assert_eq!(
        (windows[0].seen_at, windows[0].freshness),
        (Some(NOW - 60), Freshness::Fresh)
    );
    assert_eq!(
        (windows[1].seen_at, windows[1].freshness),
        (Some(NOW - 7200), Freshness::Stale),
        "a newer session record says nothing about the week"
    );
    assert_eq!(headroom(&windows).freshness, Freshness::Stale);
    let _ = fs::remove_dir_all(&h);
}
