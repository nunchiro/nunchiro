use super::*;
use crate::store::scratch_fixture::ScratchDir;
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf};

const NOW: i64 = 1_800_000_000;
const ALL: Limits = Limits {
    time: Duration::from_secs(60),
    entries: 10_000,
};

/// Writes one file that was last changed `days` ago, and returns the space it takes.
fn put(home: &Path, rel: &str, days: i64) -> u64 {
    let path: PathBuf = home.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, [7; 9000]).unwrap();
    let at = UNIX_EPOCH + Duration::from_secs((NOW - days * DAY) as u64);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(at)
        .unwrap();
    fs::metadata(&path).unwrap().blocks() * 512
}

fn row(id: &str, state: &str, artifacts: Option<&str>) -> Session {
    serde_json::from_value(serde_json::json!({
        "id": id, "kind": "codex", "project": "/p", "cwd": "/p", "label": "private name", "state": state,
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": null, "artifacts": artifacts}))
    .unwrap()
}

#[test]
fn sizes_stand_under_their_kind_age_and_state_without_a_name() {
    use {Age::*, Kind::*, State::*};
    let home = ScratchDir::new("storage-kinds");
    let rows = [
        row("run", "running", None),
        row("end", "exited", None),
        row("shut", "closed", None),
        row("again", "running", Some("first")),
        row("first", "closed", None),
    ];
    let known = states(rows.iter());
    let table = [
        (
            "codex-seats/run/sessions/a.jsonl",
            0,
            CodexSessions,
            Running,
            Day,
        ),
        ("codex-seats/end/a", 3, CodexSessions, Ended, Week),
        ("codex-seats/shut/a", 10, CodexSessions, Closed, Month),
        ("codex-seats/lost/a", 40, CodexSessions, Gone, Older),
        // A resumed session works in the folder of its first run.
        ("codex-seats/first/a", 3, CodexSessions, Running, Week),
        (
            "codex-seats/.trash-run.1/a",
            3,
            CodexSessions,
            Unknown,
            Week,
        ),
        ("accounts/claude/one/a", 3, ClaudeSessions, Unknown, Week),
        (
            "antigravity-seats/profile-x/a",
            3,
            AntigravitySessions,
            Unknown,
            Week,
        ),
        ("artifacts/shut/private.html", 3, SessionFiles, Closed, Week),
        ("hooks-run.json", 3, SessionFiles, Running, Week),
        ("providers/p/runtime", 40, Providers, Unknown, Older),
        ("chat/x.events", 3, ChatEvents, Unknown, Week),
        ("ledger.json", 3, BoardTasks, Unknown, Week),
        ("ledger.json.pre-m2", 40, Backups, Unknown, Older),
        ("logs/sessions/run.log", 3, Logs, Unknown, Week),
        ("worktrees/w/a", 3, Worktrees, Unknown, Week),
        ("settings.json", 3, Other, Unknown, Week),
    ];
    let mut want = BTreeMap::new();
    for (rel, days, kind, state, age) in table {
        *want.entry((kind, state, age)).or_insert(0) += put(&home, rel, days);
    }
    // The newest file gives the age of a session's folder.
    *want.get_mut(&(CodexSessions, Running, Day)).unwrap() += put(&home, "codex-seats/run/old", 90);

    let report = scan(&home, Some(&known), &ALL, NOW).unwrap();
    let mut got = BTreeMap::new();
    for row in &report.rows {
        assert_eq!(row.bytes, row.parts.iter().map(|p| p.bytes).sum::<u64>());
        for part in &row.parts {
            got.insert((row.kind, part.state, part.age), part.bytes);
        }
    }
    assert_eq!(got, want);
    assert!(report.complete && report.rows.iter().all(|row| row.complete));
    assert_eq!(report.files, 18);
    assert_eq!(report.bytes, want.values().sum::<u64>());
    assert!(report.free_bytes.is_some());
    let text = serde_json::to_string(&report).unwrap();
    for name in ["private", "shut", "first", "profile", "/"] {
        assert!(!text.contains(name), "{name} in {text}");
    }

    // Records that cannot be read: no folder is called gone.
    let blind = scan(&home, None, &ALL, NOW).unwrap();
    let mut parts = blind.rows.iter().flat_map(|row| &row.parts);
    assert!(parts.all(|part| part.state == Unknown));
}

#[test]
fn a_link_is_not_followed_and_a_file_with_two_names_counts_once() {
    let (home, away) = (
        ScratchDir::new("storage-links"),
        ScratchDir::new("storage-away"),
    );
    put(&away, "big/a", 1);
    let once = put(&home, "chat/a.events", 1);
    fs::hard_link(home.join("chat/a.events"), home.join("chat/b.events")).unwrap();
    for (to, name) in [
        ("big", "codex-seats"),
        ("big", "chat/c"),
        ("big/a", "core.log"),
    ] {
        std::os::unix::fs::symlink(away.join(to), home.join(name)).unwrap();
    }
    let report = scan(&home, None, &ALL, NOW).unwrap();
    assert_eq!((report.bytes, report.files), (once, 1));
    assert!(report.complete);
    // The links `codex-seats` and `core.log` take no space, so their kinds have no row.
    fs::create_dir(home.join("worktrees")).unwrap();
    let kinds = |report: Report| report.rows.iter().map(|r| r.kind).collect::<Vec<_>>();
    let report = scan(&home, None, &ALL, NOW).unwrap();
    assert_eq!(kinds(report), [Kind::ChatEvents]);
}

#[test]
fn a_folder_of_all_agents_that_is_not_read_marks_each_agent_and_no_other_kind() {
    use {Kind::*, std::os::unix::fs::PermissionsExt};
    let home = ScratchDir::new("storage-agents");
    put(&home, "codex-seats/run/a", 1);
    put(&home, "accounts/codex/a1/big", 1);
    put(&home, "accounts/claude/a1/secret", 1);
    put(&home, "chat/a.events", 1);
    let shut = |rel: &str| {
        let mode = |bits| fs::set_permissions(home.join(rel), fs::Permissions::from_mode(bits));
        mode(0o000).unwrap();
        let report = scan(&home, None, &ALL, NOW).unwrap();
        mode(0o700).unwrap();
        assert_eq!((report.complete, report.unreadable), (false, 1), "{rel}");
        not_complete(&report)
    };
    fn not_complete(report: &Report) -> Vec<Kind> {
        let rows = report.rows.iter().filter(|r| !r.complete);
        rows.map(|r| r.kind).collect()
    }
    let agents = [CodexSessions, AntigravitySessions, ClaudeSessions, Other];
    assert_eq!(shut("accounts"), agents);
    // The agent is known here, so only its row says it.
    assert_eq!(shut("accounts/claude/a1"), [ClaudeSessions]);

    // A limit that ends the look before `daily-agent-state`: what it holds is not known either.
    let home = ScratchDir::new("storage-agents-cut");
    for n in 0..9 {
        put(&home, &format!("codex-seats/run/{n}"), 1);
    }
    put(&home, "daily-agent-state/claude/a", 1);
    let cut = scan(&home, None, &Limits { entries: 4, ..ALL }, NOW).unwrap();
    assert_eq!(not_complete(&cut), agents);
}

#[test]
fn a_limit_or_a_closed_folder_says_not_complete() {
    use std::os::unix::fs::PermissionsExt;
    let home = ScratchDir::new("storage-limits");
    let first = put(&home, "chat/a.events", 1);
    for n in 0..20 {
        put(&home, &format!("worktrees/w/{n}"), 1);
    }
    // `chat` and its file are two entries; `worktrees` is the last that may be read.
    let few = Limits { entries: 3, ..ALL };
    let cut = scan(&home, None, &few, NOW).unwrap();
    assert_eq!((cut.stopped, cut.complete), (Some(Stop::Entries), false));
    let row = |report: &Report, kind| {
        report
            .rows
            .iter()
            .find(|r| r.kind == kind)
            .cloned()
            .unwrap()
    };
    let chat = row(&cut, Kind::ChatEvents);
    assert_eq!((chat.bytes, chat.complete), (first, true));
    assert!(!row(&cut, Kind::Worktrees).complete);

    let no_time = Limits {
        time: Duration::ZERO,
        ..ALL
    };
    let late = scan(&home, None, &no_time, NOW).unwrap();
    assert_eq!((late.stopped, late.bytes), (Some(Stop::Time), 0));
    assert!(late.rows.len() == 2 && late.rows.iter().all(|r| !r.complete));

    let shut = home.join("chat");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
    let hidden = scan(&home, None, &ALL, NOW).unwrap();
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!((hidden.stopped, hidden.unreadable), (None, 1));
    assert!(!hidden.complete && !row(&hidden, Kind::ChatEvents).complete);
    assert!(row(&hidden, Kind::Worktrees).complete);
}
