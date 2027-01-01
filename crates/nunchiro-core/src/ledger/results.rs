//! Results by kind of work, size and model (`work-results.json`): how often the model that started a task also finished it,
//! and how long the good ones took. Counts and closed words only: no title, path, session or account.
use super::{Ledger, Seat, SignalOutcome, Task, breaker};
use crate::staffing::makers::level_of;
use crate::store;
use crate::team::Level;
use nunchiro_vocab::Harness;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;

pub(super) const FILE: &str = "work-results.json";
/// The closed words bound the file: 13 kinds, 3 sizes and 10 models make 390 rows (`results_file_stays_under_its_limit`).
pub(super) const FILE_MAX: u64 = 512 << 10;
const VERSION: u32 = 1;
const OTHER: &str = "other";
/// The kinds that a seat can finish without a write.
const READING: [&str; 4] = ["review", "security_review", "research", "read"];
pub(super) const MODELS: [&str; 9] = [
    "opus", "sonnet", "haiku", "fable", "astra", "sol", "neon", "helium", "carbon",
];
/// The upper ends of the first seven steps of working time, in minutes. The eighth step holds the rest.
const STEPS: [u64; 7] = [2, 4, 8, 16, 32, 64, 128];

static ONE: Mutex<()> = Mutex::new(());

/// The model that ran a turn, as a closed word: a model name can be free text of the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Ran {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
}

impl Ran {
    pub(crate) fn new(harness: &Harness, model: Option<&str>, effort: Option<&str>) -> Self {
        let word = model_word(model);
        // `level_of` reads the families that a quota window names, and Fable is none of them.
        let fable = (word == "fable").then_some(Level::Deep);
        Self {
            level: level_of(harness, model, effort).or(fable),
            model: word,
        }
    }

    pub(crate) fn is_other(&self) -> bool {
        self.model == OTHER
    }
}

/// `Task.result`: what the core itself saw of the work until the task closed. The word of an agent only tells which of
/// several reading seats counts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct WorkResult {
    /// The first session of the reading seat that these turns belong to; absent when they belong to the seats that write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<Ran>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Ran>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Level>,
    /// Working time of the ended turns. Only a good result takes it into the counts.
    pub worked_ms: u64,
    pub failed_tests: u32,
    /// Set in the write that closed the task, so a task that opens and closes again counts once.
    pub counted: bool,
}

impl WorkResult {
    /// The turns of another seat go: two seats never share one result.
    fn belongs_to(&mut self, by: Option<String>) {
        if self.by != by {
            *self = Self {
                by,
                failed_tests: self.failed_tests,
                counted: self.counted,
                ..Self::default()
            };
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Row {
    pub kind: String,
    pub size: String,
    /// The model that started the work.
    pub model: String,
    pub good: u32,
    /// A stronger model finished the work: which one, and how often.
    pub stronger: BTreeMap<String, u32>,
    pub dropped: u32,
    pub failed_test: u32,
    pub fix_rounds: u32,
    /// Working time of the good ones, by `STEPS`.
    pub worked: [u32; 8],
    pub first_ms: u64,
    pub last_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct WorkResults {
    pub version: u32,
    pub rows: Vec<Row>,
    /// How often the user changed the kind that an agent named, by the agent's word.
    pub kind_corrected: BTreeMap<String, u32>,
}

/// One closed task, as `add` counts it.
pub(super) struct Counted {
    row: Row,
    result: WorkResult,
}

fn model_word(model: Option<&str>) -> String {
    let model = model.unwrap_or_default().to_ascii_lowercase();
    let mut parts = model.split(|c: char| !c.is_ascii_alphanumeric());
    parts.find(|p| MODELS.contains(p)).unwrap_or(OTHER).into()
}

fn kind_word(kind: &str) -> String {
    super::work::check(kind).map_or(OTHER, |()| kind).into()
}

/// `None`: the file is damaged. An error: a newer app wrote it or it cannot be read now, so nothing may replace it.
pub(super) fn load(home: &Path) -> Result<Option<WorkResults>, String> {
    let file = store::open_regular(&home.join(FILE));
    let bytes = match file.and_then(|file| store::read_capped(file, FILE_MAX)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Some(Default::default())),
        Err(e) => return Err(e.to_string()),
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(None);
    };
    if value["version"]
        .as_u64()
        .is_some_and(|v| v > VERSION.into())
    {
        return Err("a newer app wrote them".into());
    }
    let all = serde_json::from_value(value).ok();
    Ok(all.filter(|all: &WorkResults| all.version == VERSION))
}

/// A count that cannot be saved never stops the work it counts.
fn change(home: &Path, f: impl FnOnce(&mut WorkResults)) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = home.join(FILE);
    let saved = load(home).and_then(|all| {
        let mut all = match all {
            Some(all) => all,
            None => {
                let aside = home.join(format!("{FILE}.bad-{}", crate::queue::now_ms()));
                std::fs::rename(&path, &aside).map_err(|e| e.to_string())?;
                eprintln!("work results damaged: moved to {}", aside.display());
                WorkResults::default()
            }
        };
        f(&mut all);
        all.version = VERSION;
        let bytes = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        store::write_capped(&path, &bytes, FILE_MAX)
    });
    if let Err(e) = saved {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Tasks,
            format_args!("work results not saved: {e}"),
        );
    }
}

/// The seat whose work a task counts, and `WorkResult.by` for it. Seats that write come first. Without one it is a single
/// reading seat: the one that settled the task as done, else `last`, the one whose turn ended last.
fn counted_seat<'a>(task: &'a Task, last: Option<&str>) -> Option<(&'a Seat, Option<String>)> {
    if let Some(writer) = task.seats.iter().find(|s| s.writes) {
        return Some((writer, None));
    }
    let root = |s: &Seat| breaker::seat_lineage_root(task, &s.session);
    let seat = |id: &str| (task.seats.iter()).find(|s| s.session == id || root(s) == id);
    let done = (task.signal.as_ref()).filter(|s| s.outcome == SignalOutcome::Done);
    let reader = done
        .and_then(|s| seat(&s.by))
        .or_else(|| last.and_then(seat))
        .or(task.seats.last())?;
    Some((reader, Some(root(reader))))
}

/// Marks the tasks that this write closed and that never counted. A card with no seat had no model at work.
pub(super) fn mark(before: &HashMap<String, Task>, tasks: &mut [Task]) -> Vec<Counted> {
    let was_open = |id: &str| before.get(id).is_none_or(|t| t.closed.is_none());
    let mut counted = Vec::new();
    for task in tasks.iter_mut().filter(|t| was_open(&t.id)) {
        let mut result = task.result.clone().unwrap_or_default();
        let (Some(closed), Some((seat, by))) =
            (&task.closed, counted_seat(task, result.by.as_deref()))
        else {
            continue;
        };
        let kind = kind_word(task.work.as_ref().map_or(OTHER, |w| &w.row));
        if by.is_some() && !READING.contains(&&*kind) {
            continue;
        }
        result.belongs_to(by);
        if std::mem::replace(&mut result.counted, true) {
            continue;
        }
        // A seat that closes its task in its first turn ended none: the model that it was started with counts.
        let first = result.first.clone().unwrap_or_else(|| planned(task, seat));
        let size = result.size.or(first.level).unwrap_or(Level::Standard);
        let mut row = Row {
            kind,
            size: size.word().into(),
            failed_test: result.failed_tests,
            fix_rounds: task.fixes,
            last_ms: closed.at,
            ..Row::default()
        };
        let stronger = result.last.as_ref().filter(|last| last.level > first.level);
        match stronger.filter(|_| first.level.is_some()) {
            _ if !matches!(closed.how.as_str(), "done" | "merged") => row.dropped = 1,
            Some(last) => {
                row.stronger.insert(last.model.clone(), 1);
            }
            None => row.good = 1,
        }
        row.model = first.model;
        task.result = Some(result.clone());
        counted.push(Counted { row, result });
    }
    counted
}

fn planned(task: &Task, seat: &Seat) -> Ran {
    Ran {
        model: model_word(task.writer_seat_model(seat).as_deref()),
        level: None,
    }
}

/// A stored count can be anything; an overflow would stop the write of the ledger that it follows.
fn more(count: &mut u32, by: u32) {
    *count = count.saturating_add(by);
}

pub(super) fn add(home: &Path, counted: Vec<Counted>) {
    if counted.is_empty() {
        return;
    }
    change(home, |all| {
        for Counted { row: new, result } in counted {
            let same = |r: &Row| (&r.kind, &r.size, &r.model) == (&new.kind, &new.size, &new.model);
            let at = all.rows.iter().position(same).unwrap_or_else(|| {
                all.rows.push(Row {
                    kind: new.kind.clone(),
                    size: new.size.clone(),
                    model: new.model.clone(),
                    first_ms: new.last_ms,
                    ..Row::default()
                });
                all.rows.len() - 1
            });
            let row = &mut all.rows[at];
            more(&mut row.good, new.good);
            more(&mut row.dropped, new.dropped);
            more(&mut row.failed_test, new.failed_test);
            more(&mut row.fix_rounds, new.fix_rounds);
            row.last_ms = new.last_ms;
            for (model, n) in new.stronger {
                more(row.stronger.entry(model).or_default(), n);
            }
            if new.good > 0 && result.first.is_some() {
                let step = STEPS.iter().position(|m| result.worked_ms <= m * 60_000);
                more(&mut row.worked[step.unwrap_or(STEPS.len())], 1);
            }
        }
    });
}

/// The user changed the kind `from` that an agent had named.
pub(super) fn corrected(home: &Path, from: &str) {
    change(home, |all| {
        more(all.kind_corrected.entry(kind_word(from)).or_default(), 1);
    });
}

impl Ledger {
    pub(crate) fn home(&self) -> &Path {
        self.file.parent().expect("ledger file has a parent")
    }

    /// A turn of `session` ended after `ms` of work. It counts only for the seat that does the work of its task.
    pub(crate) fn turn_ended(
        &self,
        session: &str,
        ran: &Ran,
        size: Option<Level>,
        ms: u64,
    ) -> Result<(), String> {
        let Some(task) = self.of_seat(session) else {
            return Ok(());
        };
        self.change_result(&task.id, |t| {
            let writes = (t.seats.iter()).any(|s| s.session == session && s.writes);
            let own = (!writes).then(|| breaker::seat_lineage_root(t, session));
            if counted_seat(t, Some(session)).is_none_or(|(_, by)| by != own) {
                return false;
            }
            let r = t.result.get_or_insert_default();
            r.belongs_to(own);
            if r.first.is_none() {
                (r.first, r.size) = (Some(ran.clone()), size);
            }
            r.last = Some(ran.clone());
            r.worked_ms = r.worked_ms.saturating_add(ms);
            true
        })
    }

    /// The tests of the project ran on task `id` and ended with `error`. A run that could not start, was cut off or
    /// met the sandbox says nothing about the work.
    pub(super) fn judged(&self, id: &str, judge: &str, error: &str) {
        let end = error
            .strip_prefix(&format!("the judge `{judge}` failed (exit "))
            .and_then(|rest| rest.split_once(')'));
        let failed = end.is_some_and(|(code, rest)| {
            !matches!(code, "126" | "127" | "a signal") && !rest.starts_with("; the sandbox denied")
        });
        let count = |t: &mut Task| {
            more(&mut t.result.get_or_insert_default().failed_tests, 1);
            true
        };
        if failed && let Err(e) = self.change_result(id, count) {
            crate::digest::faults::record(
                self.home(),
                crate::digest::faults::Place::Tasks,
                format_args!("failed test of {id} not counted: {e}"),
            );
        }
    }

    /// `f` tells whether it changed the task.
    fn change_result(&self, id: &str, f: impl FnOnce(&mut Task) -> bool) -> Result<(), String> {
        let changed = self.change_task_with_wakes(id, |t, _| Ok(t.closed.is_none() && f(t)));
        changed.map(drop)
    }
}
