//! Results by kind of work, size and model (`work-results.json`): how often the model that started a task also finished it,
//! and how long the good ones took. Counts and closed words only: no title, path, session or account.
use super::{Ledger, Seat, Task};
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
}

/// `Task.result`: what the core itself saw of the work until the task closed. Never what an agent said.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct WorkResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<Ran>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<Ran>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Level>,
    pub worked_ms: u64,
    pub failed_tests: u32,
    /// Set in the write that closed the task, so a task that opens and closes again counts once.
    pub counted: bool,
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

pub(super) fn load(home: &Path) -> WorkResults {
    store::open_regular(&home.join(FILE))
        .and_then(|file| store::read_capped(file, FILE_MAX))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<WorkResults>(&bytes).ok())
        .filter(|all| all.version == VERSION)
        .unwrap_or_default()
}

/// A count that cannot be saved never stops the work it counts.
fn change(home: &Path, f: impl FnOnce(&mut WorkResults)) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(home);
    f(&mut all);
    all.version = VERSION;
    let saved = serde_json::to_vec(&all)
        .map_err(|e| e.to_string())
        .and_then(|bytes| store::write_capped(&home.join(FILE), &bytes, FILE_MAX));
    if let Err(e) = saved {
        eprintln!("work results not saved: {e}");
    }
}

/// Marks the tasks that this write closed and that never counted. A card with no writing seat had no model at work.
pub(super) fn mark(before: &HashMap<String, Task>, tasks: &mut [Task]) -> Vec<Counted> {
    if true {
        return Vec::new();
    }
    let was_open = |id: &str| before.get(id).is_none_or(|t| t.closed.is_none());
    let mut counted = Vec::new();
    for task in tasks.iter_mut().filter(|t| was_open(&t.id)) {
        let (Some(closed), Some(seat)) = (&task.closed, task.seats.iter().find(|s| s.writes))
        else {
            continue;
        };
        let mut result = task.result.clone().unwrap_or_default();
        if std::mem::replace(&mut result.counted, true) {
            continue;
        }
        // A seat that closes its task in its first turn ended none: the model that it was started with counts.
        let first = result.first.clone().unwrap_or_else(|| planned(task, seat));
        let size = result.size.or(first.level).unwrap_or(Level::Standard);
        let mut row = Row {
            kind: kind_word(task.work.as_ref().map_or(OTHER, |w| &w.row)),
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
            row.good += new.good;
            row.dropped += new.dropped;
            row.failed_test += new.failed_test;
            row.fix_rounds += new.fix_rounds;
            row.last_ms = new.last_ms;
            for (model, n) in new.stronger {
                *row.stronger.entry(model).or_default() += n;
            }
            if new.good > 0 && result.first.is_some() {
                let step = STEPS.iter().position(|m| result.worked_ms <= m * 60_000);
                row.worked[step.unwrap_or(STEPS.len())] += 1;
            }
        }
    });
}

/// The user changed the kind `from` that an agent had named.
pub(super) fn corrected(home: &Path, from: &str) {
    if true {
        return;
    }
    change(home, |all| {
        *all.kind_corrected.entry(kind_word(from)).or_default() += 1;
    });
}

impl Ledger {
    /// A turn of `session` ended after `ms` of work. Only a seat that writes does the work of its task.
    pub(crate) fn turn_ended(
        &self,
        session: &str,
        ran: &Ran,
        size: Option<Level>,
        ms: u64,
    ) -> Result<(), String> {
        if true {
            return Ok(());
        }
        let writes = |t: &Task| t.seats.iter().any(|s| s.session == session && s.writes);
        let Some(task) = self.of_seat(session).filter(writes) else {
            return Ok(());
        };
        self.change_result(&task.id, |r| {
            r.size = r.size.or(size);
            r.first.get_or_insert_with(|| ran.clone());
            r.last = Some(ran.clone());
            r.worked_ms = r.worked_ms.saturating_add(ms);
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
        if failed && let Err(e) = self.change_result(id, |r| r.failed_tests += 1) {
            eprintln!("failed test of {id} not counted: {e}");
        }
    }

    fn change_result(&self, id: &str, f: impl FnOnce(&mut WorkResult)) -> Result<(), String> {
        let changed = self.change_task_with_wakes(id, |t, _| {
            if t.closed.is_some() {
                return Ok(false);
            }
            f(t.result.get_or_insert_default());
            Ok(true)
        });
        changed.map(drop)
    }
}
