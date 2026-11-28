//! Coordinator turnover. At its turn budget (or on the user's "Hand over now") the coordinator is asked for its handoff
//! note, and the core checks it: the note was written after the ask, and every open task of the place is named in it
//! (its id or its title). A pass ends the old session and opens a fresh one of the same seat with the note in its first
//! prompt. A fail leaves the old session open: the user picks on a card (finish the note, start anyway). No model judges.
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Where a coordinator writes its handoff note, in its project (the `HANDOVER` prompt's path).
pub(crate) const NOTE: &str = ".scratch/lead/handoff.md";
/// The default turn budget.
pub(crate) const BUDGET: u64 = 150;
/// How long the old session has for the turn that writes its note; past it the note is checked as it is.
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How often the core's loop looks for a coordinator past its budget.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// What the window shows for a session (`api::Session::turnover`). In memory only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Turnover {
    /// The old session was asked for its note (or to finish it) at `asked` (ms), at its turn `turn`; that turn runs.
    Asking { turn: u64, asked: u64 },
    /// The check failed at `at` (ms): the old session waits for the user's pick. `written`: when the note was written
    /// (ms), absent when it was not written after the ask. `missing`: the titles of the open tasks the note does not name.
    Failed {
        turn: u64,
        asked: u64,
        at: u64,
        written: Option<u64>,
        missing: Vec<String>,
        note: String,
    },
    /// On the new session: it took over from a session at turn `turn`. `anyway`: the user started it past a failed check.
    TookOver {
        turn: u64,
        anyway: bool,
        note: String,
    },
}

/// The user's ask (`Op::TeamTurnover`), or the core's own at the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The core's loop: the coordinator reached its budget.
    #[serde(skip)]
    Budget,
    /// The ⋯ menu's "Hand over now": the same ask and check, before the budget.
    Now,
    /// A failed check's "Ask it to finish the note": the missing items go to the old session, then the check again.
    Finish,
    /// A failed check's "Start anyway": the fresh session starts with the note as it is.
    Anyway,
}

static SHOWN: Mutex<BTreeMap<String, Turnover>> = Mutex::new(BTreeMap::new());

/// The turnover a session shows, if any (sessions/read.rs fills `api::Session::turnover` from it).
pub(crate) fn shown(session: &str) -> Option<Turnover> {
    SHOWN.lock().ok()?.get(session).cloned()
}
fn show(session: &str, turnover: Option<Turnover>) {
    if let Ok(mut map) = SHOWN.lock() {
        match turnover {
            Some(t) => map.insert(session.to_string(), t),
            None => map.remove(session),
        };
    }
}

/// A place's coordinator turn budget; `None`: no turnover. The place setting `coordinator_turn_budget` (100, 150, 300
/// or none) comes with the change that makes any session the coordinator; until then every coordinator has `BUDGET`.
pub(crate) fn budget(_home: &Path, _place: &Path) -> Option<u64> {
    Some(BUDGET)
}

/// The check of a handoff note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    /// When the note was written (ms); `None` when it is missing, not a plain file, or older than the ask.
    pub written: Option<u64>,
    /// The open tasks the note names by neither id nor title (all of them when it was not written).
    pub missing: Vec<crate::ledger::Task>,
}
impl Check {
    pub(crate) fn passed(&self) -> bool {
        self.written.is_some() && self.missing.is_empty()
    }
}

/// Checks `note` against the ask at `asked` (ms) and the place's open tasks. Plain text matching, case-insensitive.
pub(crate) fn check(note: &Path, asked: u64, open: &[crate::ledger::Task]) -> Check {
    let written = fs::symlink_metadata(note)
        .ok()
        .filter(|m| m.is_file())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .filter(|ms| *ms >= asked);
    let text = written
        .and_then(|_| store::read_regular(note).ok())
        .map(|b| String::from_utf8_lossy(&b).to_lowercase())
        .unwrap_or_default();
    let named = |t: &crate::ledger::Task| {
        written.is_some()
            && (text.contains(&t.id.to_lowercase()) || text.contains(&t.title.to_lowercase()))
    };
    Check {
        written,
        missing: open.iter().filter(|t| !named(t)).cloned().collect(),
    }
}

const ASK: &str = "Your turn budget as coordinator is reached: a fresh session takes over from you once Nunchiro has \
     checked your handoff note. Start no new work. In this turn only: write what is unfinished (open tasks, workers \
     still running, questions waiting for the user, decisions not yet recorded) into .scratch/lead/handoff.md, and name \
     every open task of `nunchiro task list` in it by its id and title.";

fn finish_prompt(c: &Check) -> String {
    let mut what = vec![];
    if c.written.is_none() {
        what.push("it was not written after the handover was asked".to_string());
    }
    if !c.missing.is_empty() {
        let tasks: Vec<String> = c
            .missing
            .iter()
            .map(|t| format!("{} ({})", t.id, t.title))
            .collect();
        what.push(format!(
            "these open tasks are not named in it: {}",
            tasks.join("; ")
        ));
    }
    format!(
        "Nunchiro checked your handoff note and it is not finished: {}. In this turn only, complete \
         .scratch/lead/handoff.md; start no new work.",
        what.join(", and ")
    )
}

/// The coordinators past their budget, between turns, with no turnover asked or waiting: (teammate id, seat, turns).
pub(crate) fn due(
    sessions: &crate::sessions::Sessions,
    mates: &[Teammate],
    budget: impl Fn(&Path) -> Option<u64>,
) -> Vec<(String, String, u64)> {
    let busy = |id: &str| HANDING.lock().map_or(true, |on| on.contains(id));
    mates
        .iter()
        .filter(|m| hands_over(m) && !busy(&m.id))
        .filter_map(|m| {
            let seat = sessions.seat_of(&m.id)?;
            let limit = budget(m.project.as_deref()?)?;
            let turns = sessions.queue.attention(&seat).completion_seq;
            (turns >= limit && shown(&seat).is_none() && sessions.seat_idle(&seat))
                .then(|| (m.id.clone(), seat, turns))
        })
        .collect()
}

/// The core's loop: each coordinator past its budget gets its turnover on a thread of its own. Shown states of
/// sessions that are no longer a coordinator's seat are dropped (a closed old session's card goes with it).
pub(crate) fn watch(registry: &std::sync::Arc<Mutex<crate::sessions::Sessions>>) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let Ok(mut last) = LAST.lock() else { return };
        if last.is_some_and(|l| l.elapsed() < WATCH_EVERY) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let Ok(home) = registry.lock().map(|s| s.home().to_path_buf()) else {
        return;
    };
    let Ok(mates) = Team::open(&home).list() else {
        return;
    };
    let due = {
        let Ok(sessions) = registry.lock() else {
            return;
        };
        let seats: Vec<String> = mates
            .iter()
            .filter_map(|m| sessions.seat_of(&m.id))
            .collect();
        if let Ok(mut map) = SHOWN.lock() {
            map.retain(|id, t| matches!(t, Turnover::TookOver { .. }) || seats.contains(id));
        }
        due(&sessions, &mates, |place| budget(&home, place))
    };
    for (id, seat, turn) in due {
        // Marked before the thread starts, so the next pass does not start a second one.
        show(
            &seat,
            Some(Turnover::Asking {
                turn,
                asked: crate::queue::now_ms(),
            }),
        );
        let (registry, asked) = (registry.clone(), seat.clone());
        let spawned = std::thread::Builder::new()
            .name("turnover".into())
            .spawn(move || {
                if let Err(e) = run(&registry, &id, How::Budget, WAIT) {
                    eprintln!("coordinator turnover for {id}: {e}");
                    // Refused before it asked (a new conversation was opening): the next pass tries again.
                    if matches!(shown(&asked), Some(Turnover::Asking { .. })) {
                        show(&asked, None);
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("coordinator turnover: no thread ({e})");
            show(&seat, None);
        }
    }
}

/// One turnover of teammate `id`'s seat. `Ok(Some)`: a fresh session took over. `Ok(None)`: the check failed, and the
/// old session waits with its card. The old session is ended only once the check passed or the user said Start anyway.
pub(crate) fn run(
    registry: &Mutex<crate::sessions::Sessions>,
    id: &str,
    how: How,
    wait: std::time::Duration,
) -> Result<Option<Opened>, String> {
    let unavailable = || "session registry unavailable".to_string();
    if !HANDING
        .lock()
        .map_err(|_| unavailable())?
        .insert(id.to_string())
    {
        return Err("a new conversation is already being opened".into());
    }
    let _one = Handing(id.to_string());
    let lock = || registry.lock().map_err(|_| unavailable());
    let home = lock()?.home().to_path_buf();
    let mate = Team::open(&home)
        .list()?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("no teammate {id}"))?;
    let Some(project) = mate.project.clone().filter(|_| hands_over(&mate)) else {
        return Err(format!("{} does not coordinate a project", mate.name));
    };
    let note = project.join(NOTE);
    let (old, turn, prior) = {
        let sessions = lock()?;
        let old = sessions
            .seat_of(id)
            .ok_or_else(|| format!("{} has no open session", mate.name))?;
        let turn = sessions.queue.attention(&old).completion_seq;
        let prior = shown(&old);
        (old, turn, prior)
    };
    let open_tasks = || -> Result<Vec<crate::ledger::Task>, String> {
        Ok(crate::ledger::Ledger::open(&home)
            .list()?
            .into_iter()
            .filter(|t| t.place == project && t.closed.is_none())
            .collect())
    };
    let (asked, turn) = match (how, &prior) {
        (How::Finish | How::Anyway, Some(Turnover::Failed { asked, turn, .. })) => (*asked, *turn),
        (How::Finish | How::Anyway, _) => {
            return Err("there is no failed handoff check to answer".into());
        }
        _ => (crate::queue::now_ms(), turn),
    };
    if how != How::Anyway {
        let prompt = match how {
            How::Finish => finish_prompt(&check(&note, asked, &open_tasks()?)),
            _ => ASK.to_string(),
        };
        show(&old, Some(Turnover::Asking { turn, asked }));
        if let Err(e) = lock()?.prompt_as_user(&old, prompt) {
            show(&old, prior);
            return Err(e);
        }
        let until = std::time::Instant::now() + wait;
        loop {
            {
                let sessions = lock()?;
                if sessions.seat_of(id).as_deref() != Some(old.as_str()) {
                    show(&old, None);
                    return Err(format!(
                        "{}'s session ended before its note was checked",
                        mate.name
                    ));
                }
                if sessions.seat_idle(&old) {
                    break;
                }
            }
            // Past the wait the note is checked as it is; a failed check leaves the session open as always.
            if std::time::Instant::now() >= until {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    let checked = check(&note, asked, &open_tasks()?);
    let text = quote(&note);
    if how != How::Anyway && !checked.passed() {
        show(
            &old,
            Some(Turnover::Failed {
                turn,
                asked,
                at: crate::queue::now_ms(),
                written: checked.written,
                missing: checked.missing.into_iter().map(|t| t.title).collect(),
                note: text,
            }),
        );
        return Ok(None);
    }
    let (level, parent) = {
        let mut sessions = lock()?;
        if sessions.seat_of(id).as_deref() != Some(old.as_str()) {
            show(&old, None);
            return Err(format!(
                "{}'s session ended before the fresh one started",
                mate.name
            ));
        }
        let seat = sessions.session_of(&old)?;
        sessions.end_seat(&old)?;
        (seat.level, seat.parent)
    };
    show(&old, None);
    let shown_note = (checked.written.is_some() && !text.is_empty()).then_some(text.as_str());
    let opened = open_seat(registry, id, None, level, Opener::Fresh(parent, shown_note))?;
    show(
        &opened.session.id,
        Some(Turnover::TookOver {
            turn,
            anyway: how == How::Anyway,
            note: text,
        }),
    );
    Ok(Some(opened))
}
