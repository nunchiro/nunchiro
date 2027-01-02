//! `nunchiro machine storage`: what uses the disk in the data folder (`nunchiro_core::storage_report`).
use nunchiro_core::api::{MachineReq, Reply, Request};
use nunchiro_core::storage_report::{Age, Kind, Report, State, Stop, StoragePart};
use std::{fmt::Write, path::Path};

const AGES: [Age; 4] = [Age::Day, Age::Week, Age::Month, Age::Older];

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => return Err("use nunchiro machine storage [--json]".into()),
    };
    super::ensure_core(home)?;
    let reply = super::call(home, Request::Machine(MachineReq::StorageReport))?;
    if json {
        let text = serde_json::to_string(&reply).map_err(|e| e.to_string())?;
        println!("{text}");
        return Ok(());
    }
    let Reply::StorageReport { report } = reply else {
        return Err("unexpected storage reply".into());
    };
    print!("{}", text(&report));
    Ok(())
}

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::CodexSessions => "Codex sessions",
        Kind::AntigravitySessions => "Antigravity sessions",
        Kind::ClaudeSessions => "Claude, added accounts",
        Kind::SessionFiles => "Files of sessions",
        Kind::Providers => "Providers",
        Kind::ChatEvents => "Chat events",
        Kind::BoardTasks => "Board and tasks",
        Kind::Backups => "Backups",
        Kind::Logs => "Logs",
        Kind::Worktrees => "Worktrees",
        Kind::Other => "Other",
    }
}

fn state(state: State) -> &'static str {
    match state {
        State::Running => "Running",
        State::Ended => "Ended",
        State::Closed => "Closed",
        State::Gone => "Record gone",
        State::Unknown => "Not known",
    }
}

/// Decimal units, as the Finder shows them.
fn size(bytes: u64) -> String {
    match bytes as f64 {
        0.0 => "0".into(),
        b if b < 1e6 => format!("{:.0} KB", (b / 1e3).max(1.0)),
        b if b < 1e9 => format!("{:.0} MB", b / 1e6),
        b => format!("{:.2} GB", b / 1e9),
    }
}

/// One line: a name, the size with `+` when there is more, and the size for each age.
fn line(out: &mut String, name: &str, parts: &[&StoragePart], more: bool) {
    let sum = |age: Option<Age>| {
        let of_age = parts.iter().filter(|p| age.is_none_or(|age| p.age == age));
        size(of_age.map(|p| p.bytes).sum())
    };
    let total = format!("{}{}", sum(None), if more { "+" } else { "" });
    let _ = write!(out, "{name:<24}{total:>11}");
    for age in AGES {
        let _ = write!(out, "{:>11}", sum(Some(age)));
    }
    out.push('\n');
}

fn head(out: &mut String, name: &str) {
    let _ = writeln!(
        out,
        "\n{name:<24}{:>11}{:>11}{:>11}{:>11}{:>11}",
        "Size", "< 1 day", "1-7 days", "7-30 days", "older"
    );
}

fn text(report: &Report) -> String {
    let mut out = format!(
        "Data folder: {} in {} files.",
        size(report.bytes),
        report.files
    );
    if let Some(free) = report.free_bytes {
        let _ = write!(out, " Free on this disk: {}.", size(free));
    }
    out.push('\n');
    if !report.complete {
        out.push_str("Not complete: ");
        out.push_str(match report.stopped {
            Some(Stop::Time) => "the time limit ended the look",
            Some(Stop::Entries) => "the limit of files ended the look",
            None => "some folders or files could not be read",
        });
        if report.stopped.is_some() && report.unreadable > 0 {
            out.push_str(", and some folders or files could not be read");
        }
        out.push_str(". A size with + is larger than shown.\n");
    }
    if report.rows.is_empty() {
        out.push_str("Nothing is stored yet.\n");
        return out;
    }
    head(&mut out, "Kind");
    let mut rows: Vec<_> = report.rows.iter().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.bytes));
    for row in rows {
        line(
            &mut out,
            kind(row.kind),
            &row.parts.iter().collect::<Vec<_>>(),
            !row.complete,
        );
    }
    head(&mut out, "State of the session");
    for of in [
        State::Running,
        State::Ended,
        State::Closed,
        State::Gone,
        State::Unknown,
    ] {
        let parts = report.rows.iter().flat_map(|row| &row.parts);
        let parts: Vec<_> = parts.filter(|part| part.state == of).collect();
        line(&mut out, state(of), &parts, !report.complete);
    }
    out.push_str(
        "\nAge: since the last change; the newest file counts for all files of a known session, and each Antigravity file by itself.\n\
         Not known: files that do not belong to one session, or cannot be matched to one.\n\
         Not measured: the folder that Claude keeps for itself outside the data folder.\n\
         Nothing was deleted. Closed sessions are resumed from these folders.\n",
    );
    out
}

#[test]
fn a_report_that_is_not_complete_says_so_in_words_and_at_each_size() {
    use nunchiro_core::storage_report::StorageRow;
    let part = |state, age, bytes| StoragePart { state, age, bytes };
    let row = |kind, complete, parts: Vec<StoragePart>| StorageRow {
        kind,
        bytes: parts.iter().map(|p| p.bytes).sum(),
        files: 2,
        complete,
        parts,
    };
    let chat = vec![part(State::Unknown, Age::Week, 1_800_000_000)];
    let codex = vec![
        part(State::Running, Age::Day, 600_000_000),
        part(State::Closed, Age::Month, 10_000_000_000),
    ];
    let mut report = Report {
        bytes: 12_400_000_000,
        files: 4,
        free_bytes: Some(19_000_000_000),
        complete: false,
        stopped: Some(Stop::Time),
        unreadable: 0,
        rows: vec![
            row(Kind::ChatEvents, true, chat),
            row(Kind::CodexSessions, false, codex),
        ],
    };
    let shown = text(&report);
    let cells = |shown: &str, name: &str| {
        let line = shown.lines().find(|l| l.starts_with(name)).unwrap();
        line[name.len()..]
            .split("  ")
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .collect::<Vec<_>>()
            .join("|")
    };
    assert!(shown.starts_with("Data folder: 12.40 GB in 4 files. Free on this disk: 19.00 GB.\nNot complete: the time limit"));
    assert_eq!(
        cells(&shown, "Codex sessions"),
        "10.60 GB+|600 MB|0|10.00 GB|0"
    );
    assert_eq!(cells(&shown, "Chat events"), "1.80 GB|0|1.80 GB|0|0");
    assert_eq!(cells(&shown, "Closed"), "10.00 GB+|0|0|10.00 GB|0");
    assert!(
        shown.find("Codex sessions") < shown.find("Chat events"),
        "largest first"
    );

    (report.complete, report.stopped) = (true, None);
    report.rows[1].complete = true;
    let whole = text(&report);
    assert!(
        !whole.contains("Not complete") && !whole.contains('+'),
        "{whole}"
    );
}
