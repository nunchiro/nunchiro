//! A bot's track record (owner decision, lead structure m5 F2): what its tasks came to, counted by the core per bot x
//! model family x task kind from the ledger the core alone writes (`ledger::Seat::bot` and `family`, set from the
//! core's own session record; `Task::fixes`, `kind`, `review` and `closed`). No request writes it: an agent changes
//! the record only by doing the work. A row with fewer than `SAMPLE_MIN` tasks is a small sample, shown so and never
//! used as a reason to pick.
use crate::api::AgentKind;
use crate::ledger::Task;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Below this many tasks a row is a small sample.
pub const SAMPLE_MIN: u32 = 5;

/// One bot's tasks of one kind on one model family.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Row {
    /// What the tasks touched (`kind_of`).
    pub kind: String,
    /// The model family it ran on (`family`).
    pub family: String,
    /// Closed as merged or done.
    pub done: u32,
    /// Merged with its review passing and no fix round.
    pub passed: u32,
    /// Dropped.
    pub dropped: u32,
    /// Fewer than `SAMPLE_MIN` tasks.
    pub small: bool,
    /// Optional `(skill, hash8)` stamp when every task in this row ran under the same managed skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<(String, String)>,
}

/// One closed task's first-pass outcome stamped with `(skill, hash8)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct SkillRun {
    pub task: String,
    pub skill: String,
    pub hash8: String,
    pub passed: bool,
    pub closed_at: u64,
}

/// Closed tasks stamped with `skill`, ordered chronologically by close timestamp.
pub fn skill_runs(tasks: &[Task], skill: &str) -> Vec<SkillRun> {
    let mut out: Vec<SkillRun> = tasks
        .iter()
        .filter_map(|t| {
            let closed = t.closed.as_ref()?;
            if closed.how != "merged" {
                return None;
            }
            let (_, h8) = t.skills.iter().find(|(s, _)| s == skill)?;
            let passed = t.fixes == 0 && t.review.as_ref().is_some_and(|v| v.pass);
            Some(SkillRun {
                task: t.id.clone(),
                skill: skill.into(),
                hash8: h8.clone(),
                passed,
                closed_at: closed.at,
            })
        })
        .collect();
    out.sort_by_key(|r| (r.closed_at, r.task.clone()));
    out
}

/// What one bot's work came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Record {
    /// When the bot was made (ms): its folder's creation time (`of_bots`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// Tasks it built that closed, and the places they were in.
    pub tasks: u32,
    pub places: u32,
    /// Of those, merged with the review passing and no fix round.
    pub passed: u32,
    /// Tasks it reviewed, and of those the ones its review sent back for a fix.
    pub reviews: u32,
    pub found: u32,
    /// Tasks it built per model family.
    pub families: BTreeMap<String, u32>,
    pub rows: Vec<Row>,
}

/// The model family of a session: `claude`, `codex`, an ACP agent's name, or `shell`.
pub fn family(kind: AgentKind, acp: Option<&str>) -> String {
    match kind {
        AgentKind::Claude => "claude".into(),
        AgentKind::Codex => "codex".into(),
        AgentKind::Shell => "shell".into(),
        AgentKind::Acp => acp.unwrap_or("acp").into(),
    }
}

/// What a task touched, by the files it changed: the kind most of them are (`UI`, `Rust`, `Tests`, `Docs and
/// strings`, `Other`); none for no file.
pub fn kind_of(files: &[String]) -> Option<String> {
    const KINDS: [&str; 5] = ["Tests", "UI", "Rust", "Docs and strings", "Other"];
    let one = |f: &str| {
        let ext = f.rsplit_once('.').map(|(_, e)| e).unwrap_or_default();
        if f.starts_with("tests/")
            || f.contains("/tests/")
            || f.ends_with(".spec.ts")
            || f.ends_with("tests.rs")
        {
            0
        } else if ["ts", "tsx", "js", "jsx", "css", "html", "svelte", "vue"].contains(&ext) {
            1
        } else if ext == "rs" {
            2
        } else if ["md", "txt", "json", "toml", "yml", "yaml"].contains(&ext) {
            3
        } else {
            4
        }
    };
    let mut n = [0usize; 5];
    for f in files {
        n[one(f)] += 1;
    }
    let most = *n.iter().max()?;
    (most > 0).then(|| KINDS[n.iter().position(|c| *c == most).unwrap_or(4)].to_string())
}

/// Bot `bot`'s record from `tasks` (the ledger's list).
pub fn of(tasks: &[Task], bot: &str) -> Record {
    let mut r = Record::default();
    let mut rows: BTreeMap<(String, String), Row> = BTreeMap::new();
    let mut places = BTreeSet::new();
    let mine = |t: &Task| {
        t.seats
            .iter()
            .find(|s| s.writes && s.bot.as_deref() == Some(bot))
            .cloned()
    };
    for t in tasks {
        let how = t.closed.as_ref().map(|c| c.how.as_str());
        if let Some(seat) = mine(t)
            && let Some(how @ ("merged" | "done" | "dropped")) = how
        {
            let family = seat.family.unwrap_or_else(|| "unknown".into());
            let kind = t.kind.clone().unwrap_or_else(|| "Other".into());
            let row = rows.entry((kind.clone(), family.clone())).or_insert(Row {
                kind,
                family: family.clone(),
                ..Row::default()
            });
            let passed =
                how == "merged" && t.fixes == 0 && t.review.as_ref().is_some_and(|v| v.pass);
            if how == "dropped" {
                row.dropped += 1;
            } else {
                row.done += 1;
                row.passed += u32::from(passed);
            }
            r.tasks += 1;
            r.passed += u32::from(passed);
            *r.families.entry(family).or_default() += 1;
            places.insert(t.place.clone());
        }
        // A review counts for the seat that gave it: the last verdict's, or one that asked for changes.
        let fixed = |s: &crate::ledger::Seat| t.fixers.contains(&s.session);
        let gave = |s: &&crate::ledger::Seat| {
            t.review.as_ref().is_some_and(|v| v.by == s.session) || fixed(s)
        };
        if let Some(seat) = t
            .seats
            .iter()
            .filter(|s| !s.writes && s.bot.as_deref() == Some(bot))
            .find(gave)
        {
            r.reviews += 1;
            r.found += u32::from(fixed(seat));
        }
    }
    r.places = places.len() as u32;
    r.rows = rows
        .into_values()
        .map(|mut row| {
            row.small = row.done + row.dropped < SAMPLE_MIN;
            row
        })
        .collect();
    r
}

/// Every listed bot's record, by id.
pub fn all(tasks: &[Task], bots: &[String]) -> BTreeMap<String, Record> {
    bots.iter().map(|b| (b.clone(), of(tasks, b))).collect()
}

/// Why a bot is picked, from its record: its biggest row that is no small sample ("7 of 8 UI tasks on Claude passed
/// first review"), or none.
pub fn reason(r: &Record) -> Option<String> {
    let row = r
        .rows
        .iter()
        .filter(|row| !row.small)
        .max_by_key(|row| row.done + row.dropped)?;
    Some(format!(
        "{} of {} {} tasks on {} passed first review",
        row.passed,
        row.done + row.dropped,
        row.kind,
        family_word(&row.family)
    ))
}

/// A bot in a lead's team list, by its record: why it would be picked, or how far it got.
pub fn line(r: &Record) -> String {
    match (reason(r), r.tasks) {
        (Some(why), _) => why,
        (None, 0) => "no finished task yet".into(),
        (None, n) => format!("{n} finished tasks, a small sample"),
    }
}

/// The teammates of `mate`'s room (same place, not itself) as its brief lists them: each one's job line replaced by
/// its record line (`line`), read from the ledger in `home`.
pub(super) fn listed(
    home: Option<&std::path::Path>,
    all: &[super::Teammate],
    mate: &super::Teammate,
) -> Vec<super::Teammate> {
    let tasks = home.map_or(Ok(vec![]), |h| crate::ledger::Ledger::open(h).list());
    all.iter()
        .filter(|t| t.id != mate.id && t.project == mate.project)
        .map(|t| super::Teammate {
            job: match &tasks {
                Ok(tasks) => line(&of(tasks, &t.id)),
                Err(_) => "the task records cannot be read now".into(),
            },
            ..t.clone()
        })
        .collect()
}

/// Every bot's record, for the window's team list.
/// None while the tasks cannot be read: a record of zero would be false. The counts cover the tasks the ledger keeps (the recent ones); `since` is when each bot was made.
pub(super) fn of_bots(home: &std::path::Path, bots: &[super::Bot]) -> BTreeMap<String, Record> {
    let Ok(tasks) = crate::ledger::Ledger::open(home).list() else {
        return BTreeMap::new();
    };
    let made = |id: &str| {
        let at = std::fs::metadata(home.join("team").join(id))
            .ok()?
            .created()
            .ok()?;
        Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
    };
    let mut records = all(
        &tasks,
        &bots.iter().map(|b| b.id.clone()).collect::<Vec<_>>(),
    );
    for (id, r) in records.iter_mut() {
        r.since = made(id);
    }
    records
}

/// The team list as the window gets it: the roster, the bots with their track records, and each place's coordinator.
pub(super) fn team_reply(
    team: &super::Team,
    home: &std::path::Path,
    teammates: Vec<super::Teammate>,
    made: Option<String>,
) -> Result<crate::api::Reply, String> {
    let bots = team.bots()?;
    Ok(crate::api::Reply::Team {
        records: of_bots(home, &bots),
        faces: super::face::read_all(home, &bots),
        reaches: super::reach::read_all(home, &bots),
        group_choices: super::groups::choices(home, &bots),
        teammates,
        bots,
        home: team.home(),
        made,
        coordinators: crate::ledger::Ledger::open(home).coordinator_map(),
        gone: crate::ledger::Ledger::open(home).coordinators_gone(),
    })
}

/// A family as a person reads it.
pub fn family_word(family: &str) -> String {
    match family {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        other => other.into(),
    }
}

#[cfg(test)]
mod tests;
