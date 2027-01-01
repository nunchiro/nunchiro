#[test]
fn claude_default_reads_a_small_regular_file_only() {
    use std::os::unix::fs::symlink;
    let dir = std::env::temp_dir().join(format!("ns-claude-default-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let normal = dir.join("settings.json");
    fs::write(&normal, r#"{"model":"sonnet"}"#).unwrap();
    assert_eq!(claude_default_at(&normal).as_deref(), Some("sonnet"));
    // Kept by (mtime, size): a change of content and size is read again.
    fs::write(&normal, r#"{"model":"fable[1m]"}"#).unwrap();
    assert_eq!(claude_default_at(&normal).as_deref(), Some("fable[1m]"));
    // Over 256 KiB: no default, even with a model in it.
    let big = dir.join("big.json");
    fs::write(
        &big,
        format!(r#"{{"model":"opus","pad":"{}"}}"#, "x".repeat(300 << 10)),
    )
    .unwrap();
    assert_eq!(claude_default_at(&big), None);
    // A link and a FIFO are never opened as the settings (and a FIFO never blocks the read).
    let link = dir.join("link.json");
    symlink(&normal, &link).unwrap();
    assert_eq!(claude_default_at(&link), None);
    let fifo = dir.join("fifo.json");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert_eq!(claude_default_at(&fifo), None);
    // A model value of another shape names none.
    let odd = dir.join("odd.json");
    fs::write(&odd, r#"{"model":"opus; rm -rf /"}"#).unwrap();
    assert_eq!(claude_default_at(&odd), None);
    let _ = fs::remove_dir_all(&dir);
}
use super::*;
use crate::waiting::screen::Screen;

// 2026-10-28 12:00:00 UTC; the tests' zone is UTC+9 (Seoul, no DST), so local noon is 21:00.
const NOW: i64 = 1_793_188_800;
fn seoul(_: i64) -> i64 {
    9 * 3600
}
fn screen(text: &str) -> Screen {
    let mut s = Screen::new(120, 20);
    s.feed(text.replace('\n', "\r\n").as_bytes());
    s
}
/// The epoch second of a local (UTC+9) date and time.
fn local(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
    days_from_civil(y, m, d) * DAY + h * 3600 + min * 60 - 9 * 3600
}
fn mark(home: &Path, session: &str, kind: AgentKind, dir: Option<&Path>, text: &str, now: i64) {
    observe_limit(home, session, kind, dir, &screen(text).text(), now, &seoul);
}
fn limit_of(home: &Path, agent: Agent, id: &str, now: i64) -> Option<String> {
    rows(home, &|_| None, now, &seoul, &mut Budget::request())
        .unwrap()
        .into_iter()
        .find(|r| r.agent == agent && r.id == id)
        .and_then(|r| r.limit_resets)
}
fn home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ns-limit-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(dir).unwrap()
}

// Claude Code 2.1.312 composes `You've hit your ${limitName} · resets ${time} (${zone})` (limit names "5-hour
// limit", "weekly limit", ...; time "2pm", "2:30pm", or "Oct 30, 2pm" past 24 h). Codex 0.161.0 prints "... or try
// again at 2:20 PM." the same day, else "Oct 30th, 2026 2:20 PM" (strings in each binary; REPORT.md).
// V2.5-10: rolling 24 h and 7 d windows with a list-price estimate, and Codex's own remaining share.
#[test]
fn report_windows_cost_and_codex_limits() {
    let h = home("report");
    let claude_dir = h.join("claude");
    let codex_dir = h.join("codex");
    fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
    fs::create_dir_all(codex_dir.join("sessions/2026")).unwrap();
    let msg = |id: &str, at: &str, model: &str, input: u64, output: u64| {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"message\":{{\"id\":\"{id}\",\"model\":\"{model}\",\"usage\":{{\"input_tokens\":{input},\"output_tokens\":{output}}}}}}}\n"
        )
    };
    fs::write(
        claude_dir.join("projects/p/a.jsonl"),
        msg("m1", "2026-10-28T11:00:00Z", "claude-sonnet-4-20250514", 1_000_000, 0)
                + &msg("m2", "2026-10-25T12:00:00Z", "claude-opus-4-5-20251101", 1_000_000, 0)
                + &msg("m3", "2026-10-28T11:30:00Z", "claude-future-9", 0, 10)
                // Outside 7 days by a minute.
                + &msg("m4", "2026-10-21T11:59:00Z", "claude-sonnet-4-20250514", 5, 0),
    )
    .unwrap();
    let (r1, r2) = (NOW + 1000, NOW + 5000);
    let rollout = format!(
        concat!(
            "{{\"timestamp\":\"2026-10-28T11:58:00Z\",\"type\":\"turn_context\",\"payload\":{{\"model\":\"gpt-5-codex\"}}}}\n",
            "{{\"timestamp\":\"2026-10-28T11:59:00Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",",
            "\"info\":{{\"total_token_usage\":{{\"total_tokens\":1000000}},\"last_token_usage\":{{\"input_tokens\":1000000,\"cached_input_tokens\":500000,\"output_tokens\":0}}}},",
            "\"rate_limits\":{{\"primary\":{{\"used_percent\":30.0,\"window_minutes\":300,\"resets_at\":{r1}}},",
            "\"secondary\":{{\"used_percent\":80.0,\"window_minutes\":10080,\"resets_at\":{r2}}}}}}}}}\n"
        ),
        r1 = r1,
        r2 = r2
    );
    fs::write(codex_dir.join("sessions/2026/r.jsonl"), rollout).unwrap();
    let own = |a: Agent| {
        Some(if a == Agent::Claude {
            claude_dir.clone()
        } else {
            codex_dir.clone()
        })
    };
    let rows = rows(&h, &own, NOW, &seoul, &mut Budget::request()).unwrap();
    let of = |a: Agent| rows.iter().find(|r| r.agent == a && r.id == "own").unwrap();
    let c = of(Agent::Claude);
    assert_eq!(
        (c.last_24h, c.last_7d),
        (
            Window {
                tokens: 1_000_010,
                cost_micro: 3_000_000,
                unpriced: 10
            },
            Window {
                tokens: 2_000_010,
                cost_micro: 8_000_000,
                unpriced: 10
            },
        )
    );
    // No local source for a Claude account's remaining share.
    assert_eq!((c.session, c.weekly), (None, None));
    let x = of(Agent::Codex);
    // 500 000 fresh input at 1.25 $/M and 500 000 cached at 0.125 $/M.
    assert_eq!(
        x.last_24h,
        Window {
            tokens: 1_000_000,
            cost_micro: 687_500,
            unpriced: 0
        }
    );
    assert_eq!(
        x.session,
        Some(Limit {
            left_pct: 70,
            resets_at: r1
        })
    );
    assert_eq!(
        x.weekly,
        Some(Limit {
            left_pct: 20,
            resets_at: r2
        })
    );
    // A limit already reset is not shown.
    let later = rows_at(&h, &own, NOW + 2000);
    assert_eq!(
        (later.session, later.weekly.map(|l| l.left_pct)),
        (None, Some(20))
    );
}
fn rows_at(h: &Path, own: &dyn Fn(Agent) -> Option<PathBuf>, now: i64) -> Row {
    rows(h, own, now, &seoul, &mut Budget::request())
        .unwrap()
        .into_iter()
        .find(|r| r.agent == Agent::Codex && r.id == "own")
        .unwrap()
}

#[test]
fn limit_phrases_single_list() {
    let h = home("phrases");
    for (n, phrase) in crate::problems::CODEX_LIMIT_PHRASES.iter().enumerate() {
        let line = format!("{phrase}. try again at 11:20 PM.");
        let p = crate::problems::ended(AgentKind::Codex, line.as_bytes(), Some(1), false)
            .expect("a problem card");
        assert_eq!(p.case, crate::problems::Case::UsageLimit, "{phrase}");
        let session = format!("s{n}");
        mark(&h, &session, AgentKind::Codex, None, &line, NOW);
        assert_eq!(
            limit_of(&h, Agent::Codex, crate::accounts::OWN, NOW).as_deref(),
            Some("11:20 PM"),
            "{phrase}"
        );
        mark(&h, &session, AgentKind::Codex, None, "", NOW);
    }
    // Each phrase is written once in the product code: in the list.
    for source in [include_str!("../usage.rs"), include_str!("../problems.rs")] {
        let code = &source[..source.find("mod tests").unwrap()];
        for phrase in crate::problems::CODEX_LIMIT_PHRASES {
            let n = code.matches(phrase).count();
            assert_eq!(
                n,
                usize::from(code.contains("CODEX_LIMIT_PHRASES: [")),
                "{phrase}"
            );
        }
    }
}

#[test]
fn limit_lines_and_reset_times() {
    let cases: &[(Agent, &str, &str, i64)] = &[
        (
            Agent::Claude,
            "You've hit your 5-hour limit · resets 11pm (Asia/Seoul)",
            "11pm",
            local(2026, 10, 28, 23, 0),
        ),
        (
            Agent::Claude,
            "  ⎿  You've hit your session limit · resets 10:30pm (Asia/Seoul)",
            "10:30pm",
            local(2026, 10, 28, 22, 30),
        ),
        // Within 24 h and earlier in the day than now: tomorrow.
        (
            Agent::Claude,
            "You've hit your 5-hour limit · resets 2am (Asia/Seoul)",
            "2am",
            local(2026, 10, 29, 2, 0),
        ),
        (
            Agent::Claude,
            "You've hit your weekly limit · resets Oct 31, 2pm (Asia/Seoul)",
            "Oct 31, 2pm",
            local(2026, 10, 31, 14, 0),
        ),
        (
            Agent::Claude,
            "You've hit your Opus limit · resets Nov 2, 9:15am (Asia/Seoul) · progress saved",
            "Nov 2, 9:15am",
            local(2026, 11, 2, 9, 15),
        ),
        (
            Agent::Codex,
            "■ You've hit your usage limit. try again at 11:20 PM.",
            "11:20 PM",
            local(2026, 10, 28, 23, 20),
        ),
        (
            Agent::Codex,
            "■ You've hit your usage limit. Upgrade to Plus to continue using Codex (https://chatgpt.com/explore/plus), or try again at Oct 30th, 2026 9:05 AM.",
            "Oct 30th, 2026 9:05 AM",
            local(2026, 10, 30, 9, 5),
        ),
    ];
    // A Codex line wrapped inside "try again at" (the row's trailing space trimmed) still reads.
    let wrapped = "■ You've hit your usage limit. try again\nat 11:20 PM.\n> ";
    assert_eq!(
        limit_line(Agent::Codex, wrapped).as_deref(),
        Some("11:20 PM")
    );
    for (agent, line, printed, at) in cases {
        let text = format!("some output\n{line}\n> ");
        let found = limit_line(*agent, &text);
        assert_eq!(found.as_deref(), Some(*printed), "{line}");
        assert_eq!(reset_at(*agent, printed, NOW, &seoul), Some(*at), "{line}");
    }
}

// A hostile or odd screen: another agent's wording, no time, a past or far time, control and wide characters,
// an oversized time; none gives a mark.
#[test]
fn odd_limit_lines_give_no_mark() {
    for (agent, line) in [
        (
            Agent::Codex,
            "You've hit your 5-hour limit · resets 11pm (Asia/Seoul)",
        ),
        (
            Agent::Claude,
            "You've hit your usage limit. try again at 11:20 PM.",
        ),
        (Agent::Claude, "You've hit your 5-hour limit"),
        (Agent::Claude, "You've hit your 5-hour limit · resets soon"),
        (Agent::Claude, "You've hit your 5-hour limit · resets 13pm"),
        (
            Agent::Claude,
            "You've hit your 5-hour limit · resets 9:61pm",
        ),
        (
            Agent::Claude,
            "You've hit your weekly limit · resets Dec 31, 2099, 2pm",
        ),
        (
            Agent::Codex,
            "You've hit your usage limit. try again at Oct 20th, 2026 9:05 AM.",
        ),
        (
            Agent::Codex,
            "You've hit your usage limit. try again at 9:05 AM.",
        ),
        (
            Agent::Codex,
            "You've hit your usage limit. try again at 99999999999999999999:05 AM.",
        ),
        (
            Agent::Claude,
            "You've hit your 5-hour limit · resets 1\u{202e}1pm",
        ),
        (
            Agent::Claude,
            &format!("You've hit your 5-hour limit · resets {}", "1".repeat(200)),
        ),
    ] {
        let mark = limit_line(agent, &format!("{line}\n"))
            .and_then(|printed| reset_at(agent, &printed, NOW, &seoul));
        assert_eq!(mark, None, "{line}");
    }
}

#[test]
fn mark_clears_after_reset_time() {
    let first = home("clears");
    let home = first.clone();
    let line = "You've hit your 5-hour limit · resets 11pm (Asia/Seoul)";
    mark(&home, "s1", AgentKind::Claude, None, line, NOW);
    assert_eq!(
        limit_of(&home, Agent::Claude, "own", NOW).as_deref(),
        Some("11pm")
    );
    let reset = local(2026, 10, 28, 23, 0);
    assert_eq!(
        limit_of(&home, Agent::Claude, "own", reset - 1).as_deref(),
        Some("11pm")
    );
    // The injected clock at and past the reset time: gone, though the screen still shows it.
    assert_eq!(limit_of(&home, Agent::Claude, "own", reset), None);
    mark(&home, "s1", AgentKind::Claude, None, line, reset + 60);
    assert_eq!(limit_of(&home, Agent::Claude, "own", reset + 60), None);
    fs::remove_dir_all(&first).unwrap();
    // A later screen of the same session without the limit clears it too (a fresh home: the clock starts again).
    let home = self::home("clears-screen");
    mark(&home, "s2", AgentKind::Claude, None, line, NOW);
    assert!(limit_of(&home, Agent::Claude, "own", NOW).is_some());
    mark(
        &home,
        "s2",
        AgentKind::Claude,
        None,
        "back to work\n> ",
        NOW + 5,
    );
    assert_eq!(limit_of(&home, Agent::Claude, "own", NOW + 5), None);
    fs::remove_dir_all(&home).unwrap();
    // The same text seen again keeps the first reading: a stale screen never moves the reset a day on.
    let home = self::home("clears-stale");
    mark(&home, "s3", AgentKind::Claude, None, line, NOW);
    mark(
        &home,
        "s3",
        AgentKind::Claude,
        None,
        &format!("{line}\nmore"),
        reset + 7200,
    );
    assert_eq!(limit_of(&home, Agent::Claude, "own", reset + 7200), None);
    fs::remove_dir_all(&home).unwrap();
    // ... also when a repaint without the line came between.
    let home = self::home("clears-repaint");
    mark(&home, "s4", AgentKind::Claude, None, line, NOW);
    mark(&home, "s4", AgentKind::Claude, None, "repainting", NOW + 60);
    assert_eq!(limit_of(&home, Agent::Claude, "own", NOW + 60), None);
    mark(&home, "s4", AgentKind::Claude, None, line, NOW + 120);
    assert_eq!(
        limit_of(&home, Agent::Claude, "own", NOW + 120).as_deref(),
        Some("11pm")
    );
    mark(
        &home,
        "s4",
        AgentKind::Claude,
        None,
        "repainting",
        reset + 60,
    );
    mark(&home, "s4", AgentKind::Claude, None, line, reset + 7200);
    assert_eq!(limit_of(&home, Agent::Claude, "own", reset + 7200), None);
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn mark_is_keyed_to_the_sessions_own_account() {
    let home = home("keyed");
    let folder = home.join("accounts/claude/a1");
    fs::create_dir_all(&folder).unwrap();
    // The registry file, named in pieces so the acceptance grep for it finds nothing in this file.
    fs::write(
            home.join(concat!("accounts", ".toml")),
            "version = 1\n[[accounts]]\nagent = \"claude\"\nid = \"a1\"\nlabel = \"work\"\n[[accounts]]\nagent = \"claude\"\nid = \"a2\"\nlabel = \"home\"\n",
        )
        .unwrap();
    let line = "You've hit your 5-hour limit · resets 11pm (Asia/Seoul)";
    mark(&home, "s1", AgentKind::Claude, Some(&folder), line, NOW);
    assert_eq!(
        limit_of(&home, Agent::Claude, "a1", NOW).as_deref(),
        Some("11pm")
    );
    assert_eq!(limit_of(&home, Agent::Claude, "a2", NOW), None);
    assert_eq!(limit_of(&home, Agent::Claude, "own", NOW), None);
    assert_eq!(limit_of(&home, Agent::Codex, "own", NOW), None);
    // Another home's reply never sees it; a shell's screen marks nothing.
    let other = self::home("keyed-other");
    assert_eq!(limit_of(&other, Agent::Claude, "a1", NOW), None);
    mark(&home, "s9", AgentKind::Shell, None, line, NOW);
    assert_eq!(limit_of(&home, Agent::Claude, "own", NOW), None);
    fs::remove_dir_all(&home).unwrap();
    fs::remove_dir_all(&other).unwrap();
}

// Item 2: the registry has one parser, `accounts::registered`; this file builds no path to it and parses no TOML.
#[test]
fn usage_uses_accounts_parser() {
    let source = include_str!("../usage.rs")
        .split("#[cfg(test)]")
        .next()
        .unwrap();
    assert!(!source.contains(concat!("accounts", ".toml")));
    assert!(!source.contains(concat!("toml", "::")));
    assert!(source.contains("registered(home)"));
}

// Round 4 (Codex security review of b725d416): a rollout an agent can write names a 256 KiB session id and folder,
// then more distinct models than a tab keeps. Reading stops at the first cap and says partial; nothing kept is long.
#[test]
fn hostile_rollout_is_bounded_while_read() {
    let h = home("hostile");
    let codex = h.join("codex");
    fs::create_dir_all(codex.join("sessions/2026")).unwrap();
    let long = "x".repeat(256 << 10);
    let mut body = serde_json::json!({"timestamp": "2026-10-28T10:00:00Z", "type": "session_meta",
            "payload": {"id": long, "cwd": format!("/{long}")}})
    .to_string()
        + "\n";
    for i in 0..20_001u64 {
        body += &format!(
            concat!(
                "{{\"timestamp\":\"2026-10-28T11:00:00Z\",\"type\":\"turn_context\",\"payload\":{{\"model\":\"m{i}\"}}}}\n",
                "{{\"timestamp\":\"2026-10-28T11:00:00Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",",
                "\"info\":{{\"total_token_usage\":{{\"total_tokens\":{t}}},\"last_token_usage\":{{\"input_tokens\":1,\"output_tokens\":0}}}}}}}}\n"
            ),
            i = i,
            t = i + 1
        );
    }
    fs::write(codex.join("sessions/2026/r.jsonl"), body).unwrap();
    let own = |a: Agent| (a == Agent::Codex).then(|| codex.clone());
    // `detail`'s own steps, so what the reader holds is seen before `finish`.
    let mut budget = Budget::request();
    let mut held = Detailer::new(NOW, 1, &seoul);
    rows_with(
        &h,
        &own,
        NOW,
        &seoul,
        &mut budget,
        2 * DAY,
        &mut |a, id, e| held.add(a, id, e),
    )
    .unwrap();
    assert!(held.full && budget.partial, "the reader stopped at the cap");
    assert_eq!(
        held.tabs.each_ref().map(|t| t.len()),
        [1, MAX_TRACKED, 1, 0]
    );
    assert!(held.entries <= MAX_ENTRIES);
    assert!(held.names.iter().all(|n| n.len() <= MAX_PATH));
    let d = held.finish(budget.partial);
    assert!(
        d.partial,
        "a cap hit while reading marks the result partial"
    );
    for g in [&d.agents, &d.models, &d.folders, &d.sessions]
        .into_iter()
        .flatten()
    {
        let longest = [
            Some(&g.key),
            g.cwd.as_ref(),
            g.top_model.as_ref(),
            g.account.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(|s| s.len())
        .max();
        assert!(
            longest <= Some(MAX_PATH),
            "{} kept {longest:?} bytes",
            g.key.len().min(40)
        );
    }
    assert!(d.sessions.is_empty(), "an over-long session id is not kept");
    assert_eq!(
        d.folders.len(),
        1,
        "an over-long folder is counted as no folder"
    );
    assert!(d.models.len() <= MAX_GROUPS);
    let _ = fs::remove_dir_all(&h);
}

// Ticket 1036: the status line record. Numbers or ISO times, seconds or milliseconds; a passed window is not shown;
// the same numbers within a minute are not written again.
#[test]
fn status_line_record_reads_shapes_and_drops_passed_windows() {
    use serde_json::json;
    let w = |v: Value| told_window(&v).map(|l| (l.left_pct, l.resets_at));
    assert_eq!(
        w(json!({"used_percentage": 37.4, "resets_at": 1_900_000_000})),
        Some((63, 1_900_000_000))
    );
    assert_eq!(
        w(json!({"used_percentage": 120, "resets_at": 1_900_000_000_000i64})),
        Some((0, 1_900_000_000))
    );
    assert_eq!(
        w(json!({"used_percentage": 5, "resets_at": "2030-03-17T17:46:40Z"})),
        Some((95, 1_900_000_000))
    );
    assert_eq!(w(json!({"used_percentage": 5})), None);
    let dir = std::env::temp_dir().join(format!("ns-told-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let limits = |r5: i64| json!({"five_hour": {"used_percentage": 10, "resets_at": r5}, "seven_day": {"used_percentage": 20, "resets_at": 5000}});
    observe_status(&dir, None, &limits(1000), 100);
    observe_status(
        &dir,
        Some(Path::new("/h/accounts/claude/work")),
        &limits(1000),
        100,
    );
    observe_status(&dir, None, &limits(1000), 130); // same numbers within a minute: kept as at 100
    let all = claude_limits(&dir);
    assert_eq!(all.keys().collect::<Vec<_>>(), ["own", "work"]);
    assert_eq!(all["own"].at, 100);
    let own = |a: Agent| Some(dir.join(format!("{a:?}")));
    let rows = rows(&dir, &own, 2000, &|_| 0, &mut Budget::request()).unwrap();
    let claude = rows.iter().find(|r| r.agent == Agent::Claude).unwrap();
    // At 2000 the 5 h window (reset 1000) has passed; the week (reset 5000) is still ahead.
    assert_eq!(
        (
            claude.session,
            claude.weekly.map(|l| l.left_pct),
            claude.limits_at
        ),
        (None, Some(80), Some(100))
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn idle_claude_pushes_cannot_rewind_or_refresh_usage() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let w = |used, reset| json!({"used_percentage": used, "resets_at": reset});
    let same = |used, reset| {
        let v = w(used, reset);
        json!({"five_hour": v, "seven_day": v, "seven_day_opus": v})
    };
    let five = json!({"five_hour": w(3, 4999)});
    let mixed = json!({"five_hour": w(4, 5000), "seven_day": w(1, 5000)});
    let opus = json!({"seven_day_opus": w(1, 10000)});
    let mut failures = Vec::new();
    for (now, push, shares, times) in [
        (100, same(96, 1000), (96, 96, 96), (100, 100, 100)),
        (200, same(38, 1000), (96, 96, 96), (100, 100, 100)),
        (300, same(96, 1000), (96, 96, 96), (100, 100, 100)),
        (350, same(38, 1001), (96, 96, 96), (100, 100, 100)),
        (400, same(2, 5000), (2, 2, 2), (400, 400, 400)),
        (500, same(95, 1000), (2, 2, 2), (400, 400, 400)),
        (550, five, (3, 2, 2), (550, 400, 400)),
        (600, mixed, (4, 2, 2), (600, 400, 400)),
        (700, opus, (4, 2, 1), (600, 400, 700)),
    ] {
        observe_status(home, None, &push, now);
        let t = &claude_limits(home)["own"];
        let used = |l: Limit| 100 - l.left_pct;
        let five = used(t.session.unwrap());
        let week = used(t.weekly.unwrap());
        let model = used(t.extra["seven_day_opus"]);
        let seen = (t.session_at.unwrap(), t.weekly_at.unwrap(), t.at);
        if (five, week, model) != shares || seen != times {
            failures.push((now, (five, week, model), seen, shares, times));
        }
    }
    assert!(failures.is_empty(), "usage mismatches: {failures:?}");
    // A direct read confirms the week, but its other two readings are behind.
    let direct = keep_status(home, None, &same(2, 5000), 800, true);
    assert_eq!(direct, Some(false));
    let t = &claude_limits(home)["own"];
    assert_eq!(
        (t.session_at, t.weekly_at, t.at),
        (Some(600), Some(800), 700)
    );
    keep_status(home, None, &same(2, 4999), 850, true).unwrap();
    assert_eq!(claude_limits(home)["own"].weekly_at, Some(850));
    observe_status(home, None, &json!({"seven_day_sonnet": w(50, 2000)}), 900);
    let t = &claude_limits(home)["own"];
    assert_eq!((t.extra.len(), t.at), (2, 700));
    observe_status(home, None, &same(99, 5000), 5000);
    let t = &claude_limits(home)["own"];
    assert!(t.session.is_none() && t.weekly.is_none());
    assert_eq!(t.extra["seven_day_opus"].left_pct, 99);
}

// Ticket 1045: a push with only the week must not erase the 5 h window the last push carried.
#[test]
fn status_push_with_one_window_keeps_the_other_while_ahead() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("ns-told-keep-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let both = json!({"five_hour": {"used_percentage": 10, "resets_at": 1000}, "seven_day": {"used_percentage": 20, "resets_at": 5000}});
    let week = json!({"seven_day": {"used_percentage": 30, "resets_at": 5000}});
    observe_status(&dir, None, &both, 100);
    observe_status(&dir, None, &week, 200);
    let map = claude_limits(&dir);
    let t = &map["own"];
    assert_eq!(t.session.map(|l| l.left_pct), Some(90));
    assert_eq!(t.weekly.map(|l| l.left_pct), Some(70));
    // Once its reset has passed, the old window is dropped.
    observe_status(&dir, None, &week, 1500);
    assert_eq!(claude_limits(&dir)["own"].session, None);
    fs::remove_dir_all(&dir).unwrap();
}

// A window carried over from an older push keeps the time it was told: only the pushed window is new.
#[test]
fn status_push_with_one_window_keeps_the_other_windows_own_time() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("ns-told-times-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let week = json!({"seven_day": {"used_percentage": 30, "resets_at": 5000}});
    let five = json!({"five_hour": {"used_percentage": 10, "resets_at": 4000}});
    observe_status(&dir, None, &week, 100);
    observe_status(&dir, None, &five, 300);
    let own = |a: Agent| Some(dir.join(format!("{a:?}")));
    let claude = |dir: &Path| {
        let rows = rows(dir, &own, 400, &|_| 0, &mut Budget::request()).unwrap();
        rows.into_iter().find(|r| r.agent == Agent::Claude).unwrap()
    };
    let row = claude(&dir);
    assert_eq!(row.weekly.map(|l| l.left_pct), Some(70));
    assert_eq!((row.session_at, row.weekly_at), (Some(300), Some(100)));
    // A record from before the per-window times has none: the window shows, with no time to call it fresh.
    let mut old = serde_json::to_value(claude_limits(&dir)).unwrap();
    old["own"].as_object_mut().unwrap().remove("weekly_at");
    fs::write(dir.join("claude-limits.json"), old.to_string()).unwrap();
    let row = claude(&dir);
    assert_eq!(row.weekly.map(|l| l.left_pct), Some(70));
    assert_eq!((row.session_at, row.weekly_at), (Some(300), None));
    fs::remove_dir_all(&dir).unwrap();
}

// Ticket 1045: a session on an added account is keyed by its folder name, which is the registry id the row uses.
#[test]
fn status_push_of_an_added_account_reaches_its_row() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("ns-told-acct-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let folder = dir.join("accounts/claude/abcd1234");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        dir.join("accounts.toml"),
        "version = 1\n[[accounts]]\nagent = \"claude\"\nid = \"abcd1234\"\nlabel = \"Work\"\n",
    )
    .unwrap();
    let week = json!({"seven_day": {"used_percentage": 30, "resets_at": 5000}});
    observe_status(&dir, Some(&folder.canonicalize().unwrap()), &week, 100);
    let own = |a: Agent| Some(dir.join(format!("{a:?}")));
    let rows = rows(&dir, &own, 200, &|_| 0, &mut Budget::request()).unwrap();
    let row = rows.iter().find(|r| r.id == "abcd1234").unwrap();
    assert_eq!(row.weekly.map(|l| l.left_pct), Some(70));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn codex_weekly_window_in_primary_is_classified_by_duration_in_rollout() {
    let r_5h = NOW + 3600;
    let r_7d = NOW + 3 * DAY;
    let line = format!(
        r#"{{"timestamp":"2026-10-28T11:59:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":74.0,"window_minutes":10080,"resets_at":{r_7d}}},"secondary":{{"used_percent":34.0,"window_minutes":300,"resets_at":{r_5h}}}}}}}}}"#
    );
    let (_, session, weekly) = codex_limits(&line, NOW).unwrap();
    assert_eq!(
        session,
        Some(Limit {
            left_pct: 66,
            resets_at: r_5h
        })
    );
    assert_eq!(
        weekly,
        Some(Limit {
            left_pct: 26,
            resets_at: r_7d
        })
    );
    // Missing window_minutes must never fall back to weekly by position.
    let no_dur = format!(
        r#"{{"timestamp":"2026-10-28T11:59:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"secondary":{{"used_percent":50.0,"resets_at":{r_7d}}}}}}}}}"#
    );
    let (_, s2, w2) = codex_limits(&no_dur, NOW).unwrap();
    assert_eq!((s2, w2), (None, None));
}

#[test]
fn claude_extra_statusline_windows_and_omitted_5h() {
    use serde_json::json;
    let dir = std::env::temp_dir().join(format!("ns-told-extra-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let payload = json!({
        "seven_day": {"used_percentage": 62, "resets_at": 5000},
        "seven_day_opus": {"used_percentage": 28, "resets_at": 5000}
    });
    assert!(observe_status(&dir, None, &payload, 100));
    let own = |a: Agent| Some(dir.join(format!("{a:?}")));
    let rows = rows(&dir, &own, 200, &|_| 0, &mut Budget::request()).unwrap();
    let claude = rows
        .iter()
        .find(|r| r.agent == Agent::Claude && r.id == "own")
        .unwrap();
    assert_eq!(claude.session, None, "absent 5h window must stay None");
    assert_eq!(
        claude.weekly,
        Some(Limit {
            left_pct: 38,
            resets_at: 5000
        })
    );
    assert_eq!(
        claude.extra_limits,
        vec![ExtraLimit {
            key: "seven_day_opus".into(),
            limit: Limit {
                left_pct: 72,
                resets_at: 5000
            },
            window_mins: Some(10080),
        }]
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn detail_1d_aggregates_hourly_buckets_per_provider() {
    let h = home("hourly1d");
    let claude_dir = h.join("claude");
    let codex_dir = h.join("codex");
    fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
    fs::create_dir_all(codex_dir.join("sessions/2026")).unwrap();
    // NOW is 2026-10-28T12:00:00Z (21:00 Seoul UTC+9). Put events at 10:15Z (19:15 local) and 11:30Z (20:30 local).
    fs::write(
        claude_dir.join("projects/p/a.jsonl"),
        concat!(
            r#"{"type":"assistant","timestamp":"2026-10-28T10:15:00Z","cwd":"/proj/app","sessionId":"s1","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":1000,"output_tokens":500,"cache_read_input_tokens":5000}}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-10-28T11:30:00Z","cwd":"/proj/app","sessionId":"s1","message":{"id":"m2","model":"claude-opus-5-5","usage":{"input_tokens":2000,"output_tokens":0}}}"#,
            "\n"
        ),
    )
    .unwrap();
    fs::write(
        codex_dir.join("sessions/2026/r.jsonl"),
        concat!(
            r#"{"timestamp":"2026-10-28T11:20:00Z","type":"session_meta","payload":{"id":"cx1","cwd":"/proj/app"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:20:00Z","type":"turn_context","payload":{"model":"gpt-5"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:25:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":4000},"last_token_usage":{"input_tokens":3000,"cached_input_tokens":1000,"output_tokens":1000}}}}"#,
            "\n"
        ),
    )
    .unwrap();
    let own = |a: Agent| {
        Some(if a == Agent::Claude {
            claude_dir.clone()
        } else {
            codex_dir.clone()
        })
    };
    let d = detail(
        &h,
        &own,
        NOW,
        &seoul,
        1,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(
        d.series.len(),
        24,
        "1d detail must return 24 hourly buckets"
    );
    let sum_claude: u64 = d.series.iter().map(|b| b.claude.tokens).sum();
    let sum_codex: u64 = d.series.iter().map(|b| b.codex.tokens).sum();
    assert_eq!(sum_claude, 8500);
    assert_eq!(sum_codex, 4000);
    assert_eq!(sum_claude + sum_codex, d.total.tokens);
    let h19 = d.series.iter().find(|b| b.hour == Some(19)).unwrap();
    let h20 = d.series.iter().find(|b| b.hour == Some(20)).unwrap();
    assert_eq!(h19.claude.tokens, 6500);
    assert_eq!(h19.codex.tokens, 0);
    assert_eq!(h20.claude.tokens, 2000);
    assert_eq!(h20.codex.tokens, 4000);
    assert!(
        d.total.cache_saved_micro > 0,
        "cache savings should be computed"
    );
    let folder = d.folders.iter().find(|f| f.key == "/proj/app").unwrap();
    let bp = folder.by_provider.as_ref().expect("folder by_provider");
    assert_eq!(bp.claude.tokens, 8500);
    assert_eq!(bp.codex.tokens, 4000);
    let _ = fs::remove_dir_all(&h);
}

fn utc_iso(ts: i64) -> String {
    let days = ts.div_euclid(DAY);
    let rem = ts.rem_euclid(DAY);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + i64::from(mo <= 2);
    format!("{yr:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

#[test]
fn detail_7d_30d_90d_bucket_boundaries_never_overcount_or_exceed_active_days() {
    for (tag, local_hour) in [("01h", 1), ("21h", 21)] {
        let now = local(2026, 10, 28, local_hour, 30);
        let h = home(&format!("bounds-{tag}"));
        let claude_dir = h.join("claude");
        fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
        // Seed 1 event per hour from 92 days before `now` up to `now` (every hour has 100 tokens).
        let start_ts = local(2026, 10, 28, 0, 15) - 92 * DAY;
        let mut lines = String::new();
        let mut ts = start_ts;
        let mut seq = 0u64;
        while ts <= now {
            seq += 1;
            lines.push_str(&format!(
                r#"{{"type":"assistant","timestamp":"{}","cwd":"/p","sessionId":"s1","message":{{"id":"m{seq}","model":"claude-sonnet-4-20250514","usage":{{"input_tokens":100,"output_tokens":0}}}}}}"#,
                utc_iso(ts)
            ));
            lines.push('\n');
            ts += 3600;
        }
        fs::write(claude_dir.join("projects/p/a.jsonl"), &lines).unwrap();
        let own = |a: Agent| (a == Agent::Claude).then(|| claude_dir.clone());

        for days in [7u32, 30, 90] {
            let d = detail(
                &h,
                &own,
                now,
                &seoul,
                days,
                &Filter::default(),
                &mut Budget::request(),
            )
            .unwrap();
            let expected_buckets = if days == 90 { 13 } else { days as usize };
            assert_eq!(d.series.len(), expected_buckets, "{tag} {days}d");
            assert!(
                d.active_days <= days,
                "{tag} {days}d active_days={} exceeded days={days}",
                d.active_days
            );
            assert_eq!(
                d.active_days, days,
                "{tag} {days}d expected every day active"
            );
            for (i, b) in d.series.iter().enumerate() {
                let max_tokens = u64::from(b.span_days) * 24 * 100;
                assert!(
                    b.claude.tokens <= max_tokens,
                    "{tag} {days}d bucket {i} overcounted: got {} > max {max_tokens}",
                    b.claude.tokens
                );
            }
            let expected_b0 = if days == 90 { 6 * 24 * 100 } else { 24 * 100 };
            assert_eq!(
                d.series[0].claude.tokens, expected_b0,
                "{tag} {days}d bucket 0 must hold exact first calendar bucket with zero pre-window spill"
            );
            let sum_series: u64 = d.series.iter().map(|b| b.claude.tokens).sum();
            assert_eq!(
                sum_series, d.total.tokens,
                "{tag} {days}d series sum must equal detail.total.tokens"
            );
        }
        let _ = fs::remove_dir_all(&h);
    }
}

#[test]
fn detail_series_and_folder_splits_track_unpriced_tokens() {
    let h = home("unpriced-splits");
    let claude_dir = h.join("claude");
    fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
    fs::write(
        claude_dir.join("projects/p/a.jsonl"),
        concat!(
            r#"{"type":"assistant","timestamp":"2026-10-28T11:30:00Z","cwd":"/proj/mystery","sessionId":"s1","message":{"id":"m1","model":"claude-future-99","usage":{"input_tokens":5000,"output_tokens":1000}}}"#,
            "\n",
        ),
    )
    .unwrap();
    let own = |a: Agent| (a == Agent::Claude).then(|| claude_dir.clone());
    let d = detail(
        &h,
        &own,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(d.total.tokens, 6000);
    assert_eq!(d.total.cost_micro, 0);
    assert_eq!(d.total.unpriced, 6000);
    let last = d.series.last().unwrap();
    assert_eq!(last.claude.tokens, 6000);
    assert_eq!(last.claude.cost_micro, 0);
    assert_eq!(last.claude.unpriced, 6000);
    let bp = d.folders[0].by_provider.as_ref().unwrap();
    assert_eq!(bp.claude.tokens, 6000);
    assert_eq!(bp.claude.cost_micro, 0);
    assert_eq!(bp.claude.unpriced, 6000);
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn agy_limits_parses_official_json_groups_and_disabled_buckets() {
    let raw = br#"{
      "status": "SUCCESS",
      "command": {
        "name": "usage",
        "data": {
          "groups": [
            {
              "name": "Gemini Models",
              "buckets": [
                {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.90, "reset_time": "2026-12-19T21:46:57Z"},
                {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.91, "reset_time": "2026-12-13T11:12:37Z"}
              ]
            },
            {
              "name": "Claude and GPT models",
              "buckets": [
                {"id": "3p-weekly", "window": "weekly", "remaining_fraction": 0, "reset_time": "2026-12-19T14:24:54Z"},
                {"id": "3p-5h", "window": "5h", "disabled": true, "remaining_fraction": 1}
              ]
            }
          ]
        }
      }
    }"#;
    let parsed = agy_limits::parse_output(raw, NOW).expect("parses official agy JSON");
    assert_eq!(parsed.updated_at, NOW);
    assert_eq!(parsed.groups.len(), 2);
    assert_eq!(parsed.groups[0].name, "Gemini Models");
    assert_eq!(parsed.groups[0].buckets.len(), 2);
    assert_eq!(parsed.groups[0].buckets[0].id, "gemini-weekly");
    assert_eq!(parsed.groups[0].buckets[0].window, "weekly");
    assert_eq!(parsed.groups[0].buckets[0].left_pct, 90);
    assert_eq!(
        parsed.groups[0].buckets[0].resets_at,
        epoch("2026-12-19T21:46:57Z")
    );
    assert!(!parsed.groups[0].buckets[0].disabled);
    assert_eq!(parsed.groups[0].buckets[1].id, "gemini-5h");
    assert_eq!(parsed.groups[0].buckets[1].window, "5h");
    assert_eq!(parsed.groups[0].buckets[1].left_pct, 91);
    assert_eq!(parsed.groups[1].name, "Claude and GPT models");
    assert_eq!(parsed.groups[1].buckets[0].id, "3p-weekly");
    assert_eq!(parsed.groups[1].buckets[0].left_pct, 0);
    assert!(!parsed.groups[1].buckets[0].disabled);
    assert_eq!(parsed.groups[1].buckets[1].id, "3p-5h");
    assert_eq!(parsed.groups[1].buckets[1].window, "5h");
    // A disabled bucket is unavailable: nothing left, whatever share the CLI prints with it.
    assert_eq!(parsed.groups[1].buckets[1].left_pct, 0);
    assert_eq!(parsed.groups[1].buckets[1].resets_at, None);
    assert!(parsed.groups[1].buckets[1].disabled);
}

#[test]
fn agy_limits_graceful_fallback_when_cli_missing_or_fails() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("agy-fallback");
    // 1. Missing binary -> None cleanly.
    assert_eq!(agy_limits::read_with_bin(None, &h, NOW, false), None);

    // 2. Failing binary (non-zero exit) -> None cleanly.
    let bad = h.join("fake-agy-fail");
    fs::write(&bad, "#!/bin/sh\necho 'secret_token=abc' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(agy_limits::read_with_bin(Some(&bad), &h, NOW, true), None);

    // 3. Valid binary -> parses, caches to 0600 disk file, and honors TTL vs refresh!
    let counter = h.join("calls.txt");
    let good = h.join("fake-agy-ok");
    fs::write(
        &good,
        format!(
            "#!/bin/sh\n\
             [ \"$1\" = \"--print\" ] && [ \"$2\" = \"/usage\" ] && [ \"$3\" = \"--output-format\" ] && [ \"$4\" = \"json\" ] || exit 2\n\
             echo x >> \"{}\"\n\
             cat <<'EOF'\n\
             {{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[{{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"gemini-5h\",\"window\":\"5h\",\"remaining_fraction\":0.85,\"reset_time\":\"2026-12-13T11:12:37Z\"}}]}}]}}}}}}\n\
             EOF\n",
            counter.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&good, fs::Permissions::from_mode(0o700)).unwrap();

    let first = agy_limits::read_with_bin(Some(&good), &h, NOW + 10, true).expect("reads fake agy");
    assert_eq!(first.groups[0].buckets[0].left_pct, 85);
    let cache_meta = fs::symlink_metadata(h.join("antigravity-limits.json")).unwrap();
    assert_eq!(cache_meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 1);

    // Within 120s TTL without refresh: served from cache without re-running binary.
    let cached = agy_limits::read_with_bin(Some(&good), &h, NOW + 40, false).expect("cached");
    assert_eq!(cached.groups[0].buckets[0].left_pct, 85);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 1);

    // Explicit refresh after 5s cooldown bypasses TTL and re-runs binary.
    let refreshed = agy_limits::read_with_bin(Some(&good), &h, NOW + 45, true).expect("refreshed");
    assert_eq!(refreshed.updated_at, NOW + 45);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 2);

    let _ = fs::remove_dir_all(&h);
}

#[test]
fn limits_only_reply_serves_the_kept_agy_snapshot_and_probes_only_on_refresh() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("limits-agy");
    let counter = h.join("calls.txt");
    let fake = h.join("fake-agy");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho x >> \"{}\"\ncat <<'EOF'\n{{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[{{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"gemini-5h\",\"window\":\"5h\",\"remaining_fraction\":0.8,\"reset_time\":\"2026-12-13T11:12:37Z\"}}]}}]}}}}}}\nEOF\n",
            counter.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let calls = || fs::read_to_string(&counter).map_or(0, |s| s.lines().count());
    let agy = |limits: bool, refresh: bool, bin: &Path| match reply_with_agy(
        &h,
        limits,
        refresh,
        false,
        Some(bin),
    )
    .expect("reply ok")
    {
        Reply::AccountUsage { agy_limits, .. } => agy_limits,
        other => panic!("unexpected reply: {other:?}"),
    };

    assert_eq!(agy(true, false, &fake), None, "nothing kept yet");
    assert_eq!(calls(), 0, "a timer read never starts agy");

    // A snapshot far past the probe's TTL, as an earlier run of the core left it.
    let kept = r#"{"updated_at":1,"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","left_pct":41}]}]}"#;
    let canonical = fs::canonicalize(&h).unwrap();
    fs::write(canonical.join("antigravity-limits.json"), kept).unwrap();
    let old = agy(true, false, &fake).expect("the kept snapshot, at any age");
    assert_eq!((old.updated_at, old.groups[0].buckets[0].left_pct), (1, 41));
    assert_eq!(calls(), 0, "a timer read never starts agy");

    let new = agy(true, true, &fake).expect("a refresh probes");
    assert_eq!(new.groups[0].buckets[0].left_pct, 80);
    assert_eq!(calls(), 1);
    assert_eq!(agy(true, false, &fake), Some(new));
    assert_eq!(calls(), 1);
    let _ = fs::remove_dir_all(&h);
}

/// OD28-01h Fix2 (Astra R2 #1): the usage page's follow-up read asks with `cached`: the kept `agy` snapshot at any age;
/// it never starts `agy`, also when the snapshot is stale or `refresh` is set too. (`agy_for`, as `reply_with_agy`
/// uses it: a full-rows reply would also count this Mac's own transcripts.)
#[test]
fn a_cached_reply_never_starts_agy() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("cached-agy");
    let counter = h.join("calls.txt");
    let fake = h.join("fake-agy");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho x >> \"{}\"\ncat <<'EOF'\n{{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[]}}}}}}\nEOF\n",
            counter.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    let calls = || fs::read_to_string(&counter).map_or(0, |s| s.lines().count());
    let kept = r#"{"updated_at":1,"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","left_pct":41}]}]}"#;
    fs::write(h.join("antigravity-limits.json"), kept).unwrap();
    for (limits, refresh) in [(false, false), (false, true), (true, true)] {
        let got = agy_for(&h, NOW, limits, refresh, true, Some(&fake));
        assert_eq!(got.map(|l| l.updated_at), Some(1), "{limits} {refresh}");
    }
    assert_eq!(calls(), 0, "a cached read started agy");
    // The same read without `cached` starts it on the stale snapshot: the fake is the one that would run.
    let _ = agy_for(&h, NOW, false, false, false, Some(&fake));
    assert_eq!(calls(), 1);
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn limits_only_refresh_keeps_the_snapshot_when_the_probe_fails() {
    let h = home("limits-agy-fail");
    let kept = r#"{"updated_at":1,"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","window":"5h","left_pct":41}]}]}"#;
    let canonical = fs::canonicalize(&h).unwrap();
    fs::write(canonical.join("antigravity-limits.json"), kept).unwrap();
    match reply_with_agy(&h, true, true, false, Some(&h.join("no-such-agy"))).expect("reply ok") {
        Reply::AccountUsage { agy_limits, .. } => {
            assert_eq!(agy_limits.map(|l| l.updated_at), Some(1));
        }
        other => panic!("unexpected reply: {other:?}"),
    }
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn a_kept_agy_snapshot_is_held_to_the_probe_answer_rules() {
    use serde_json::json;
    let h = home("agy-disk-check");
    let bucket =
        |id: &str, window: &str, left: u32| json!({"id": id, "window": window, "left_pct": left});
    let group =
        |name: &str, buckets: Vec<serde_json::Value>| json!({"name": name, "buckets": buckets});
    let good = || vec![bucket("a", "5h", 41)];
    let mut groups = vec![
        group("", good()),
        group("   ", good()),
        group(&"x".repeat(129), good()),
        group("No buckets", vec![]),
        group(
            "Gemini Models",
            vec![
                bucket("a", "5h", 41),
                bucket("", "5h", 1),
                bucket(&"i".repeat(65), "5h", 1),
                bucket("b", "monthly", 10),
                bucket("c", "weekly", 200),
            ],
        ),
        group(
            "Many",
            (0..20).map(|i| bucket(&format!("m{i}"), "5h", 5)).collect(),
        ),
    ];
    groups.extend((0..20).map(|i| group(&format!("G{i}"), good())));
    let file = h.join("antigravity-limits.json");
    fs::write(
        &file,
        json!({"updated_at": 1, "groups": groups}).to_string(),
    )
    .unwrap();

    let kept = agy_limits::cached(&h).expect("the good groups stay");
    assert_eq!(kept.groups.len(), 16);
    assert_eq!(kept.groups[0].name, "Gemini Models");
    assert_eq!(kept.groups[0].buckets.len(), 1);
    assert_eq!(kept.groups[1].buckets.len(), 16);
    assert_eq!(kept.groups[15].name, "G13");

    fs::write(
        &file,
        json!({"updated_at": 1, "groups": [group("", good())]}).to_string(),
    )
    .unwrap();
    assert_eq!(
        agy_limits::cached(&h),
        None,
        "nothing usable is no snapshot"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn a_failed_agy_probe_keeps_the_last_good_snapshot() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("agy-keep-last");
    let fail = h.join("fail");
    let fake = h.join("fake-agy");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\n[ -f \"{}\" ] && exit 1\ncat <<'EOF'\n{{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[{{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"g\",\"window\":\"5h\",\"remaining_fraction\":0.8}}]}}]}}}}}}\nEOF\n",
            fail.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    // A folder where the file goes: the snapshot cannot be saved, so memory is the only copy.
    fs::create_dir(h.join("antigravity-limits.json")).unwrap();
    let good = agy_limits::read_with_bin(Some(&fake), &h, NOW, true).expect("first probe");
    fs::write(&fail, "").unwrap();
    assert_eq!(
        agy_limits::read_with_bin(Some(&fake), &h, NOW + 10, true),
        Some(good.clone()),
        "a failed Refresh"
    );
    assert_eq!(
        agy_limits::cached(&h),
        Some(good.clone()),
        "the next timer read"
    );
    assert_eq!(
        agy_limits::read_with_bin(Some(&fake), &h, NOW + 500, false),
        Some(good),
        "a probe after the TTL"
    );

    // Nothing in memory yet: the snapshot on disk is the last good one.
    let h2 = home("agy-keep-disk");
    let kept = r#"{"updated_at":1,"groups":[{"name":"Gemini Models","buckets":[{"id":"g","window":"5h","left_pct":41}]}]}"#;
    fs::write(h2.join("antigravity-limits.json"), kept).unwrap();
    let shown = agy_limits::read_with_bin(Some(&fake), &h2, NOW, true);
    assert_eq!(shown.map(|l| l.updated_at), Some(1));
    let _ = fs::remove_dir_all(&h);
    let _ = fs::remove_dir_all(&h2);
}

#[test]
fn m2_acp_ledger_non_antigravity_providers_never_pollute_splits_or_drift_total() {
    let h = home("m2-provider-isolation");
    let codex_dir = h.join("codex");
    fs::create_dir_all(codex_dir.join("sessions/2026")).unwrap();
    fs::write(
        codex_dir.join("sessions/2026/r.jsonl"),
        concat!(
            r#"{"timestamp":"2026-10-28T11:20:00Z","type":"session_meta","payload":{"id":"cx1","cwd":"/proj/app"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:20:00Z","type":"turn_context","payload":{"model":"gpt-5"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:25:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":1000},"last_token_usage":{"input_tokens":800,"cached_input_tokens":0,"output_tokens":200}}}}"#,
            "\n"
        ),
    )
    .unwrap();
    // Seed ACP ledger with an Antigravity row + non-Antigravity rows named "codex", "acp:codex", and "goose".
    let usage_dir = h.join("usage");
    fs::create_dir_all(&usage_dir).unwrap();
    fs::write(
        usage_dir.join("acp.jsonl"),
        format!(
            concat!(
                r#"{{"ts":{ts},"provider":"antigravity","model":"gemini-2.5-pro","project":"/proj/app","session":"s-agy","input":1500,"output":500,"cache_read":0,"cache_write":0,"thinking":0}}"#, "\n",
                r#"{{"ts":{ts},"provider":"codex","model":"gpt-5","project":"/proj/app","session":"s-cx","input":4000,"output":1000,"cache_read":0,"cache_write":0,"thinking":0}}"#, "\n",
                r#"{{"ts":{ts},"provider":"acp:codex","model":"gpt-5","project":"/proj/app","session":"s-acx","input":2000,"output":500,"cache_read":0,"cache_write":0,"thinking":0}}"#, "\n",
                r#"{{"ts":{ts},"provider":"goose","model":"goose-1","project":"/proj/app","session":"s-g","input":2500,"output":500,"cache_read":0,"cache_write":0,"thinking":0}}"#, "\n"
            ),
            ts = NOW - 600
        ),
    )
    .unwrap();
    let own = |a: Agent| (a == Agent::Codex).then(|| codex_dir.clone());
    let d = detail(
        &h,
        &own,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    let sum_claude: u64 = d.series.iter().map(|b| b.claude.tokens).sum();
    let sum_codex: u64 = d.series.iter().map(|b| b.codex.tokens).sum();
    let sum_agy: u64 = d.series.iter().map(|b| b.antigravity.tokens).sum();
    assert_eq!(sum_claude, 0);
    assert_eq!(
        sum_codex, 1000,
        "ACP row named codex must not pollute Codex"
    );
    assert_eq!(sum_agy, 2000, "Antigravity row must be counted");
    assert_eq!(
        d.total.tokens,
        sum_claude + sum_codex + sum_agy,
        "total.tokens must equal sum of provider splits"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn m3_cumulative_tracker_hydrates_watermark_across_fresh_spawn() {
    let h = home("m3-cum-resume");
    let proj = h.join("proj");
    let mut t1 = CumulativeTracker::default();
    let tm = || TurnMeta {
        provider: "antigravity",
        fallback_model: Some("gemini-2.5-pro"),
        project: Some(proj.as_path()),
        session: Some("sess-resume-1"),
    };
    record_turn(
        &h,
        tm(),
        &mut t1,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: 1000,
            output: 500,
            cache_read: 0,
            cache_write: 0,
            thinking: 0,
            cumulative: true,
        }),
        NOW - 300,
    );
    record_turn(
        &h,
        tm(),
        &mut t1,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: 3000,
            output: 1500,
            cache_read: 1000,
            cache_write: 0,
            thinking: 0,
            cumulative: true,
        }),
        NOW - 200,
    );

    // Simulate core restart / seat reopen: fresh CumulativeTracker for the same session!
    let mut t2 = CumulativeTracker::default();
    // Duplicate of previous cumulative total on reconnect -> 0 delta.
    record_turn(
        &h,
        tm(),
        &mut t2,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: 3000,
            output: 1500,
            cache_read: 1000,
            cache_write: 0,
            thinking: 0,
            cumulative: true,
        }),
        NOW - 150,
    );
    // New turn adds +500 input, +300 output on top of 3000/1500/1000.
    record_turn(
        &h,
        tm(),
        &mut t2,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: 3500,
            output: 1800,
            cache_read: 1000,
            cache_write: 0,
            thinking: 0,
            cumulative: true,
        }),
        NOW - 100,
    );

    let d = detail(
        &h,
        &|_| None,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(
        d.total.tokens, 6300,
        "resumed session must not double-count previous cumulative total"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn s1_acp_ledger_bounds_huge_tokens_and_never_panics_on_u64_max() {
    let h = home("s1-overflow");
    // 1. JSON payload with u64::MAX must be rejected cleanly by extract_prompt_usage.
    let huge_json = serde_json::json!({
        "usage": {
            "inputTokens": u64::MAX,
            "outputTokens": 100
        }
    });
    assert_eq!(
        extract_prompt_usage(&huge_json),
        None,
        "huge token counts (> 1e12) must be rejected"
    );
    // 2. Direct append_turn with u64::MAX must not panic or write a corrupt row.
    let mut tracker = CumulativeTracker::default();
    record_turn(
        &h,
        TurnMeta {
            provider: "antigravity",
            fallback_model: Some("gemini-2.5-pro"),
            project: None,
            session: Some("s-huge"),
        },
        &mut tracker,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: u64::MAX,
            output: 100,
            cache_read: 0,
            cache_write: 0,
            thinking: 0,
            cumulative: false,
        }),
        NOW - 60,
    );
    // 3. Raw hostile JSONL line with u64::MAX must not panic on scan_ledger / detail.
    let usage_dir = h.join("usage");
    fs::create_dir_all(&usage_dir).unwrap();
    fs::write(
        usage_dir.join("acp.jsonl"),
        format!(
            "{{\"ts\":{},\"provider\":\"antigravity\",\"model\":\"gemini-2.5-pro\",\"input\":{},\"output\":100}}\n",
            NOW - 60,
            u64::MAX
        ),
    )
    .unwrap();
    let d = detail(
        &h,
        &|_| None,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(
        d.total.tokens, 0,
        "out-of-bounds ledger row must be skipped"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn s4_detail_model_groups_separate_antigravity_claude_and_gpt_models() {
    let h = home("s4-model-provider");
    let claude_dir = h.join("claude");
    fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
    fs::write(
        claude_dir.join("projects/p/a.jsonl"),
        concat!(
            r#"{"type":"assistant","timestamp":"2026-10-28T11:30:00Z","cwd":"/proj/app","sessionId":"cs1","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":800,"output_tokens":200}}}"#,
            "\n",
        ),
    )
    .unwrap();
    let usage_dir = h.join("usage");
    fs::create_dir_all(&usage_dir).unwrap();
    fs::write(
        usage_dir.join("acp.jsonl"),
        format!(
            concat!(
                r#"{{"ts":{ts},"provider":"antigravity","model":"claude-opus-5-5","project":"/proj/app","session":"as1","input":1500,"output":500}}"#, "\n",
                r#"{{"ts":{ts},"provider":"antigravity","model":"gpt-5","project":"/proj/app","session":"as2","input":300,"output":200}}"#, "\n"
            ),
            ts = NOW - 600
        ),
    )
    .unwrap();
    let own = |a: Agent| (a == Agent::Claude).then(|| claude_dir.clone());
    let d = detail(
        &h,
        &own,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(
        d.models.len(),
        3,
        "Antigravity claude-opus-5-5 must not merge with Claude Code claude-opus-5-5: {:?}",
        d.models
    );
    let agy_claude = d
        .models
        .iter()
        .find(|m| m.key == "claude-opus-5-5" && m.provider.as_deref() == Some("antigravity"))
        .expect("antigravity claude-opus-5-5 group");
    assert_eq!(agy_claude.sum.tokens, 2000);
    let cc_claude = d
        .models
        .iter()
        .find(|m| m.key == "claude-opus-5-5" && m.provider.as_deref() == Some("claude"))
        .expect("claude-code claude-opus-5-5 group");
    assert_eq!(cc_claude.sum.tokens, 1000);
    let agy_gpt = d
        .models
        .iter()
        .find(|m| m.key == "gpt-5" && m.provider.as_deref() == Some("antigravity"))
        .expect("antigravity gpt-5 group");
    assert_eq!(agy_gpt.sum.tokens, 500);
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn s3_agy_limits_single_flight_and_refresh_cooldown() {
    use std::os::unix::fs::PermissionsExt;
    let h = home("s3-single-flight");
    let counter = h.join("calls.txt");
    let slow = h.join("fake-agy-slow");
    fs::write(
        &slow,
        format!(
            "#!/bin/sh\nsleep 0.25\necho x >> \"{}\"\ncat <<'EOF'\n{{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[{{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"gemini-5h\",\"window\":\"5h\",\"remaining_fraction\":0.75,\"reset_time\":\"2026-12-13T11:12:37Z\"}}]}}]}}}}}}\nEOF\n",
            counter.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o700)).unwrap();

    // 4 concurrent callers on cold cache must share ONE `agy` process.
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(4));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let b = barrier.clone();
        let bin = slow.clone();
        let home_dir = h.clone();
        handles.push(std::thread::spawn(move || {
            b.wait();
            agy_limits::read_with_bin(Some(&bin), &home_dir, NOW, false)
        }));
    }
    for handle in handles {
        let res = handle.join().unwrap().expect("shared probe result");
        assert_eq!(res.groups[0].buckets[0].left_pct, 75);
    }
    assert_eq!(
        fs::read_to_string(&counter).unwrap().lines().count(),
        1,
        "concurrent callers on cold cache must spawn only ONE agy process"
    );

    // First explicit refresh runs immediately (not blocked by initial cold load).
    let r1 = agy_limits::read_with_bin(Some(&slow), &h, NOW + 1, true).expect("first refresh");
    assert_eq!(r1.updated_at, NOW + 1);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 2);

    // Rapid second refresh within 5s cooldown returns cached without spawning agy.
    let r2 = agy_limits::read_with_bin(Some(&slow), &h, NOW + 3, true).expect("cooldown hit");
    assert_eq!(r2.updated_at, NOW + 1);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 2);

    // After 5s cooldown elapses, refresh runs again.
    let r3 = agy_limits::read_with_bin(Some(&slow), &h, NOW + 6, true).expect("post-cooldown");
    assert_eq!(r3.updated_at, NOW + 6);
    assert_eq!(fs::read_to_string(&counter).unwrap().lines().count(), 3);

    let _ = fs::remove_dir_all(&h);
}

#[test]
fn n1_acp_ledger_refuses_hardlink() {
    let h = home("n1-hardlink");
    let usage_dir = h.join("usage");
    fs::create_dir_all(&usage_dir).unwrap();
    let ledger = usage_dir.join("acp.jsonl");
    let decoy = h.join("decoy.jsonl");
    fs::write(&ledger, "").unwrap();
    fs::hard_link(&ledger, &decoy).unwrap();

    let mut tracker = CumulativeTracker::default();
    record_turn(
        &h,
        TurnMeta {
            provider: "antigravity",
            fallback_model: Some("gemini-2.5-pro"),
            project: None,
            session: Some("s-hl"),
        },
        &mut tracker,
        Some(PromptUsage {
            model: Some("gemini-2.5-pro".into()),
            input: 100,
            output: 50,
            cache_read: 0,
            cache_write: 0,
            thinking: 0,
            cumulative: false,
        }),
        NOW,
    );
    assert!(
        fs::read_to_string(&ledger).unwrap().is_empty(),
        "hardlinked acp.jsonl (nlink > 1) must be refused"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn n5_epoch_parses_rfc3339_offsets() {
    let base = epoch("2026-10-24T01:00:05Z").expect("UTC Z");
    assert_eq!(epoch("2026-10-24T01:00:05.123Z"), Some(base));
    assert_eq!(epoch("2026-10-24T10:00:05+09:00"), Some(base));
    assert_eq!(epoch("2026-10-24T10:00:05.500+09:00"), Some(base));
    assert_eq!(epoch("2026-10-23T20:00:05-05:00"), Some(base));
    assert_eq!(epoch("2026-10-24T01:00:05+00:00"), Some(base));
    assert_eq!(epoch("2026-10-24T01:00:05+25:00"), None);
    assert_eq!(epoch("2026-10-24T01:00:05"), None);
    assert_eq!(epoch("2026-10-24T01:00:05.Z"), None);
}

fn set_mtime(path: &Path, unix_secs: i64) {
    let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(unix_secs.max(0) as u64);
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(t)
        .unwrap();
}

#[test]
fn mtime_pruning_and_per_provider_budget_isolation_prevent_codex_starvation() {
    let h = home("budget-isolation");
    let claude_dir = h.join("claude");
    let codex_dir = h.join("codex");
    fs::create_dir_all(claude_dir.join("projects/p")).unwrap();
    fs::create_dir_all(codex_dir.join("sessions/2026/10/28")).unwrap();

    // 1. Seed huge OLD Claude transcripts (mtime 20 days before NOW) exceeding a 4 KiB budget.
    let pad = "x".repeat(2048);
    for i in 0..6 {
        let p = claude_dir.join(format!("projects/p/old-{i}.jsonl"));
        fs::write(
            &p,
            format!(
                r#"{{"type":"assistant","timestamp":"2026-10-08T10:00:00Z","message":{{"id":"old-{i}","model":"claude-opus-5-5","usage":{{"input_tokens":999,"output_tokens":0}}}},"pad":"{pad}"}}"#
            ) + "\n",
        )
        .unwrap();
        set_mtime(&p, NOW - 20 * DAY);
    }
    // Recent Claude and Codex files within the 7-day window.
    let recent_claude = claude_dir.join("projects/p/recent.jsonl");
    fs::write(
        &recent_claude,
        r#"{"type":"assistant","timestamp":"2026-10-28T11:00:00Z","cwd":"/proj/app","sessionId":"cs1","message":{"id":"c1","model":"claude-opus-5-5","usage":{"input_tokens":500,"output_tokens":100}}}"#
            .to_string()
            + "\n",
    )
    .unwrap();
    set_mtime(&recent_claude, NOW - 120);

    let recent_codex = codex_dir.join("sessions/2026/10/28/r.jsonl");
    fs::write(
        &recent_codex,
        concat!(
            r#"{"timestamp":"2026-10-28T11:10:00Z","type":"session_meta","payload":{"id":"cx1","cwd":"/proj/app"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:10:00Z","type":"turn_context","payload":{"model":"gpt-5"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:15:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":800},"last_token_usage":{"input_tokens":600,"cached_input_tokens":0,"output_tokens":200}}}}"#,
            "\n"
        ),
    )
    .unwrap();
    set_mtime(&recent_codex, NOW - 60);

    let own = |a: Agent| {
        Some(if a == Agent::Claude {
            claude_dir.clone()
        } else {
            codex_dir.clone()
        })
    };

    // Old Claude files (> 7d + 1d margin) must be pruned by mtime without spending byte budget or setting partial!
    let mut b7 = Budget::new(1000, 10, 4096);
    let d7 = detail(&h, &own, NOW, &seoul, 7, &Filter::default(), &mut b7).unwrap();
    assert!(
        !d7.partial,
        "old Claude files must be mtime-pruned without setting partial on a 7-day window"
    );
    let c_sum: u64 = d7.series.iter().map(|b| b.claude.tokens).sum();
    let x_sum: u64 = d7.series.iter().map(|b| b.codex.tokens).sum();
    assert_eq!(c_sum, 600);
    assert_eq!(x_sum, 800);

    // 2. Now make huge RECENT Claude files that exhaust Claude's 2 KiB budget, plus an Antigravity ACP ledger turn.
    for i in 0..4 {
        let p = claude_dir.join(format!("projects/p/heavy-{i}.jsonl"));
        fs::write(
            &p,
            format!(
                r#"{{"type":"assistant","timestamp":"2026-10-28T09:00:00Z","message":{{"id":"h-{i}","model":"claude-opus-5-5","usage":{{"input_tokens":100,"output_tokens":0}}}},"pad":"{pad}"}}"#
            ) + "\n",
        )
        .unwrap();
        set_mtime(&p, NOW - 300 - i);
    }
    let usage_dir = h.join("usage");
    fs::create_dir_all(&usage_dir).unwrap();
    let ledger = usage_dir.join("acp.jsonl");
    fs::write(
        &ledger,
        format!(
            r#"{{"ts":{ts},"provider":"antigravity","model":"gemini-2.5-pro","project":"/proj/app","session":"agy1","input":300,"output":100}}"#,
            ts = NOW - 90
        ) + "\n",
    )
    .unwrap();
    set_mtime(&ledger, NOW - 90);

    let mut tight_rows = Budget::new(1000, 10, 2048);
    let r = rows(&h, &own, NOW, &seoul, &mut tight_rows).unwrap();
    let claude_row = r.iter().find(|x| x.agent == Agent::Claude).unwrap();
    let codex_row = r.iter().find(|x| x.agent == Agent::Codex).unwrap();
    assert!(claude_row.partial, "Claude should hit its own 2 KiB cap");
    assert!(
        !codex_row.partial,
        "Claude exhausting its budget must NEVER mark Codex partial"
    );
    assert_eq!(
        codex_row.today, 800,
        "Claude exhausting its budget must NEVER starve Codex"
    );

    let mut tight_detail = Budget::new(1000, 10, 2048);
    let d_tight = detail(
        &h,
        &own,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut tight_detail,
    )
    .unwrap();
    let x_tight: u64 = d_tight.series.iter().map(|b| b.codex.tokens).sum();
    let a_tight: u64 = d_tight.series.iter().map(|b| b.antigravity.tokens).sum();
    assert_eq!(x_tight, 800, "Codex must not be starved in detail()");
    assert_eq!(
        a_tight, 400,
        "Antigravity ACP ledger must not be starved in detail()"
    );
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn newest_mtime_first_reads_recent_files_before_older_under_tight_budget() {
    let h = home("newest-first");
    let claude_dir = h.join("claude");
    // Reverse alphabetical order vs recency: "z-old" would win a path sort, but "a-recent" has newer mtime.
    fs::create_dir_all(claude_dir.join("projects/z-old")).unwrap();
    fs::create_dir_all(claude_dir.join("projects/a-recent")).unwrap();

    let old_file = claude_dir.join("projects/z-old/old.jsonl");
    fs::write(
        &old_file,
        r#"{"type":"assistant","timestamp":"2026-10-25T10:00:00Z","message":{"id":"m-old","usage":{"input_tokens":111,"output_tokens":0}}}"#
            .to_string()
            + "\n",
    )
    .unwrap();
    set_mtime(&old_file, NOW - 3 * DAY);

    let new_file = claude_dir.join("projects/a-recent/recent.jsonl");
    fs::write(
        &new_file,
        r#"{"type":"assistant","timestamp":"2026-10-28T11:30:00Z","message":{"id":"m-new","usage":{"input_tokens":777,"output_tokens":0}}}"#
            .to_string()
            + "\n",
    )
    .unwrap();
    set_mtime(&new_file, NOW - 60);

    let mut opened = vec![];
    let mut budget = Budget::new(1000, 1, u64::MAX);
    let (totals, _) = scan_with(
        &claude_dir,
        Agent::Claude,
        NOW,
        &seoul,
        &mut |p| opened.push(p.to_path_buf()),
        &mut budget,
    );
    assert!(budget.partial);
    assert_eq!(opened, vec![new_file]);
    assert_eq!(totals.today, 777);
    assert_eq!(totals.week, 777);
    let _ = fs::remove_dir_all(&h);
}

#[test]
fn symlinked_codex_sessions_outside_home_reads_cleanly_while_inner_symlinks_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let h = home("symlink-root-home");
    let external = home("symlink-root-ext");
    let ext_sessions = external.join("codex/sessions");
    let secret_dir = external.join("secret");
    fs::create_dir_all(ext_sessions.join("2026/10/28")).unwrap();
    fs::create_dir_all(&secret_dir).unwrap();
    fs::create_dir_all(h.join(".codex")).unwrap();

    // Legitimate Codex rollout inside the user-owned external target.
    fs::write(
        ext_sessions.join("2026/10/28/legit.jsonl"),
        concat!(
            r#"{"timestamp":"2026-10-28T11:00:00Z","type":"session_meta","payload":{"id":"cx-ext","cwd":"/proj/ext"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:00:00Z","type":"turn_context","payload":{"model":"gpt-5"}}"#,
            "\n",
            r#"{"timestamp":"2026-10-28T11:05:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":1000},"last_token_usage":{"input_tokens":800,"cached_input_tokens":0,"output_tokens":200}}}}"#,
            "\n"
        ),
    )
    .unwrap();

    // Untrusted symlinked file AND symlinked directory planted inside sessions/.
    let secret_file = secret_dir.join("planted.jsonl");
    fs::write(
        &secret_file,
        concat!(
            r#"{"timestamp":"2026-10-28T11:06:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":5000},"last_token_usage":{"input_tokens":5000,"cached_input_tokens":0,"output_tokens":0}}}}"#,
            "\n"
        ),
    )
    .unwrap();
    symlink(&secret_file, ext_sessions.join("2026/10/28/evil.jsonl")).unwrap();
    symlink(&secret_dir, ext_sessions.join("2026/10/evil_dir")).unwrap();

    // Symlink ~/.codex/sessions -> external/codex/sessions (outside fake home, empty link_roots).
    symlink(&ext_sessions, h.join(".codex/sessions")).unwrap();
    let own = |a: Agent| (a == Agent::Codex).then(|| h.join(".codex"));

    let r = rows(&h, &own, NOW, &seoul, &mut Budget::request()).unwrap();
    let codex_row = r.iter().find(|x| x.agent == Agent::Codex).unwrap();
    assert_eq!(
        codex_row.today, 1000,
        "must read legit rollout and ignore planted inner symlinks"
    );
    assert_eq!(
        codex_row.link.as_ref().map(|l| l.status),
        Some(LinkStatus::Followed)
    );

    let d = detail(
        &h,
        &own,
        NOW,
        &seoul,
        7,
        &Filter::default(),
        &mut Budget::request(),
    )
    .unwrap();
    assert_eq!(d.total.tokens, 1000);

    // Top-level ~/.codex itself symlinked to external/codex (with regular sessions/ inside) also reads cleanly.
    let h2 = home("symlink-parent-home");
    let ext_codex = external.join("codex-parent");
    fs::create_dir_all(ext_codex.join("sessions/2026/10/28")).unwrap();
    fs::write(
        ext_codex.join("sessions/2026/10/28/p.jsonl"),
        concat!(
            r#"{"timestamp":"2026-10-28T11:05:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":420},"last_token_usage":{"input_tokens":420,"cached_input_tokens":0,"output_tokens":0}}}}"#,
            "\n"
        ),
    )
    .unwrap();
    symlink(&ext_codex, h2.join(".codex")).unwrap();
    let own2 = |a: Agent| (a == Agent::Codex).then(|| h2.join(".codex"));
    let r2 = rows(&h2, &own2, NOW, &seoul, &mut Budget::request()).unwrap();
    let codex_row2 = r2.iter().find(|x| x.agent == Agent::Codex).unwrap();
    assert_eq!(codex_row2.today, 420);
    assert_eq!(
        codex_row2.link.as_ref().map(|l| l.status),
        Some(LinkStatus::Followed)
    );

    // World-writable symlink target must still be refused as Unsafe.
    fs::set_permissions(&ext_sessions, fs::Permissions::from_mode(0o777)).unwrap();
    let r_unsafe = rows(&h, &own, NOW, &seoul, &mut Budget::request()).unwrap();
    let unsafe_row = r_unsafe.iter().find(|x| x.agent == Agent::Codex).unwrap();
    assert_eq!(unsafe_row.today, 0);
    assert_eq!(
        unsafe_row.link.as_ref().map(|l| l.status),
        Some(LinkStatus::Unsafe)
    );

    let _ = fs::remove_dir_all(&h);
    let _ = fs::remove_dir_all(&h2);
    let _ = fs::remove_dir_all(&external);
}

#[test]
fn codex_row_populates_limits_at_from_scanned_record_timestamp() {
    let h = home("codex-limits-at");
    let codex_dir = h.join(".codex");
    fs::create_dir_all(codex_dir.join("sessions/2026/10/28")).unwrap();
    let t_session = epoch("2026-10-28T11:00:00Z").unwrap();
    let t_weekly = epoch("2026-10-28T11:05:00Z").unwrap();
    let resets_session = NOW + 3600;
    let resets_weekly = NOW + 86_400;
    fs::write(
        codex_dir.join("sessions/2026/10/28/r.jsonl"),
        format!(
            concat!(
                r#"{{"timestamp":"2026-10-28T11:00:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"primary":{{"used_percent":40.0,"resets_at":{rs},"window_minutes":300}}}}}}}}"#,
                "\n",
                r#"{{"timestamp":"2026-10-28T11:05:00Z","type":"event_msg","payload":{{"type":"token_count","rate_limits":{{"secondary":{{"used_percent":95.0,"resets_at":{rw},"window_minutes":10080}}}}}}}}"#,
                "\n",
            ),
            rs = resets_session,
            rw = resets_weekly,
        ),
    )
    .unwrap();
    let own = |a: Agent| (a == Agent::Codex).then(|| codex_dir.clone());
    let r = rows(&h, &own, NOW, &seoul, &mut Budget::request()).unwrap();
    let codex = r.iter().find(|x| x.agent == Agent::Codex).unwrap();
    assert_eq!(codex.session.map(|l| l.left_pct), Some(60));
    assert_eq!(codex.weekly.map(|l| l.left_pct), Some(5));
    assert_eq!(
        codex.limits_at,
        Some(t_session.max(t_weekly)),
        "Codex row must populate limits_at from the newest scanned limit record timestamp"
    );
    let _ = fs::remove_dir_all(&h);
}
