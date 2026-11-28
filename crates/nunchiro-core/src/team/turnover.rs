//! Coordinator turnover. At its turn budget (or on the user's "Hand over now") the coordinator is asked for its handoff
//! note, and the core checks it: the note was written after the ask, and every open task of the place is named in it
//! (its id or its title). A pass ends the old session and opens a fresh one with the note in its first prompt: the same
//! bot's seat when a bot coordinates, else a session of the same agent, model and account that becomes the place's
//! coordinator. A fail leaves the old session open: the user picks on a card (finish the note, start anyway). No model
//! judges. The coordinator is the place's (`Sessions::coordinator_key`): the session the user named, else its lead bot.
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Where a coordinator writes its handoff note, in its project (the `HANDOVER` prompt's path).
pub(crate) const NOTE: &str = ".scratch/lead/handoff.md";
/// Where the shown states are kept, in the core's home: a failed card comes back after a restart.
const FILE: &str = "turnover.json";
/// How long the old session has for the turn that writes its note; past it the note is checked as it is.
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How often the core's loop looks for a coordinator past its budget.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// What the window shows for a session (`api::Session::turnover`). Kept in `FILE` (an asked or held state is not:
/// after a restart the coordinator is asked again).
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
    /// The note passed (or the user said Start anyway), and the fresh session's start is held by memory pressure: the
    /// old session keeps coordinating, and the start is tried again until the hold ends.
    Held { turn: u64, asked: u64 },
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

/// By session: its home and what it shows. One map for every core of the process (tests run several homes).
static SHOWN: Mutex<BTreeMap<String, (PathBuf, Turnover)>> = Mutex::new(BTreeMap::new());
/// The homes whose `FILE` was read into `SHOWN`.
static LOADED: Mutex<std::collections::BTreeSet<PathBuf>> =
    Mutex::new(std::collections::BTreeSet::new());

fn shown_map() -> std::sync::MutexGuard<'static, BTreeMap<String, (PathBuf, Turnover)>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}
/// Reads `FILE` once per home.
fn load(home: &Path) {
    let Ok(mut loaded) = LOADED.lock() else {
        return;
    };
    if !loaded.insert(home.to_path_buf()) {
        return;
    }
    let read: BTreeMap<String, Turnover> = store::read_regular(&home.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut map = shown_map();
    for (id, t) in read {
        if !matches!(t, Turnover::Asking { .. } | Turnover::Held { .. }) {
            map.entry(id).or_insert((home.to_path_buf(), t));
        }
    }
}
/// Writes this home's states (asked ones left out).
fn save(home: &Path, map: &BTreeMap<String, (PathBuf, Turnover)>) {
    let mine: BTreeMap<&String, &Turnover> = map
        .iter()
        .filter(|(_, (h, t))| {
            h == home && !matches!(t, Turnover::Asking { .. } | Turnover::Held { .. })
        })
        .map(|(id, (_, t))| (id, t))
        .collect();
    let bytes = serde_json::to_vec(&mine).unwrap_or_default();
    if let Err(e) = store::atomic_write(&home.join(FILE), &bytes) {
        eprintln!("coordinator turnover: {FILE} not written: {e}");
    }
}

/// The turnover a session shows, if any (sessions/read.rs fills `api::Session::turnover` from it).
pub(crate) fn shown(home: &Path, session: &str) -> Option<Turnover> {
    load(home);
    shown_map().get(session).map(|(_, t)| t.clone())
}
fn show(home: &Path, session: &str, turnover: Option<Turnover>) {
    load(home);
    let mut map = shown_map();
    match turnover {
        Some(t) => map.insert(session.to_string(), (home.to_path_buf(), t)),
        None => map.remove(session),
    };
    save(home, &map);
}

/// The brief's sentence for a place's turn budget; none without a budget.
pub(crate) fn budget_line(budget: Option<u32>) -> Option<String> {
    budget.map(|b| {
        format!(
            "Your turn budget is {b} turns; then a fresh session takes over with a checked handoff."
        )
    })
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
/// The first prompt of a fresh coordinator session that is no bot's seat (a bot's seat gets its brief and
/// `TAKEOVER_CHECKED`).
const TAKEOVER_PLAIN: &str = "You are a fresh session that takes over as the coordinator of this project from an \
     earlier session whose turn budget ran out. Run `nunchiro task list` first.";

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

/// The places a coordinator may work in: those with a session the user named, and the lead bots' projects.
fn places(home: &Path) -> Vec<PathBuf> {
    let mut all: std::collections::BTreeSet<PathBuf> = crate::ledger::Ledger::open(home)
        .coordinator_map()
        .into_keys()
        .collect();
    if let Ok(mates) = Team::open(home).list() {
        all.extend(
            mates
                .into_iter()
                .filter(hands_over)
                .filter_map(|m| m.project),
        );
    }
    all.into_iter().collect()
}

/// The coordinators past their place's budget, between turns, with no turnover asked or waiting: (place, seat, turns).
pub(crate) fn due(
    sessions: &crate::sessions::Sessions,
    places: &[PathBuf],
    budget: impl Fn(&Path) -> Option<u32>,
) -> Vec<(PathBuf, String, u64)> {
    let busy = |key: &str| HANDING.lock().map_or(true, |on| on.contains(key));
    places
        .iter()
        .filter_map(|place| {
            let key = sessions.coordinator_key(place)?;
            let seat = sessions.seat_of(&key).filter(|_| !busy(&key))?;
            let limit = u64::from(budget(place)?);
            let turns = sessions.queue.attention(&seat).completion_seq;
            (turns >= limit && shown(sessions.home(), &seat).is_none() && sessions.seat_idle(&seat))
                .then(|| (place.clone(), seat, turns))
        })
        .collect()
}

/// The core's loop: each coordinator past its budget gets its turnover on a thread of its own. A closed session's
/// state goes, and so does a card of a session that no longer coordinates.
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
    let places = places(&home);
    let ledger = crate::ledger::Ledger::open(&home);
    let due = {
        let Ok(mut sessions) = registry.lock() else {
            return;
        };
        let seats: Vec<String> = places
            .iter()
            .filter_map(|p| sessions.coordinator_key(p))
            .filter_map(|k| sessions.seat_of(&k))
            .collect();
        load(&home);
        let mine: Vec<(String, Turnover)> = shown_map()
            .iter()
            .filter(|(_, (h, _))| *h == home)
            .map(|(id, (_, t))| (id.clone(), t.clone()))
            .collect();
        for (id, t) in mine {
            let keep = match sessions.session_of(&id) {
                Err(_) => false,
                Ok(s) if s.state == crate::api::SessionState::Closed => false,
                Ok(s) => {
                    matches!(t, Turnover::TookOver { .. })
                        || s.state != crate::api::SessionState::Running
                        || seats.contains(&id)
                }
            };
            if !keep {
                show(&home, &id, None);
            }
        }
        due(&sessions, &places, |place| {
            ledger.coordinator_turn_budget(place)
        })
    };
    for (place, seat, turn) in due {
        // Marked before the thread starts, so the next pass does not start a second one.
        let asked = crate::queue::now_ms();
        show(&home, &seat, Some(Turnover::Asking { turn, asked }));
        let (registry, home) = (registry.clone(), home.clone());
        let spawned = std::thread::Builder::new()
            .name("turnover".into())
            .spawn(move || {
                if let Err(e) = run(&registry, &place, How::Budget, WAIT) {
                    eprintln!("coordinator turnover for {}: {e}", place.display());
                    // Refused before it asked (a new conversation was opening): the next pass tries again.
                    if matches!(shown(&home, &seat), Some(Turnover::Asking { .. })) {
                        show(&home, &seat, None);
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("coordinator turnover: no thread ({e})");
        }
    }
}

/// The window's ask on a session (the card, the ⋯ menu): only the session that coordinates its place.
pub(crate) fn window(
    registry: &Mutex<crate::sessions::Sessions>,
    session: &str,
    how: How,
) -> Result<Reply, String> {
    let place = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        let place = sessions.session_place(session)?;
        let key = sessions.coordinator_key(&place);
        if key.and_then(|k| sessions.seat_of(&k)).as_deref() != Some(session) {
            return Err("that session does not coordinate its project".into());
        }
        place
    };
    run(registry, &place, how, WAIT).map(|o| o.map_or(Reply::Ack, Opened::reply))
}

/// One turnover of `place`'s coordinator. `Ok(Some)`: a fresh session took over. `Ok(None)`: the check failed, and the
/// old session waits with its card. The old session is ended only once the check passed or the user said Start anyway.
pub(crate) fn run(
    registry: &Mutex<crate::sessions::Sessions>,
    place: &Path,
    how: How,
    wait: std::time::Duration,
) -> Result<Option<Opened>, String> {
    let unavailable = || "session registry unavailable".to_string();
    let lock = || registry.lock().map_err(|_| unavailable());
    let (home, key) = {
        let sessions = lock()?;
        let key = sessions.coordinator_key(place).ok_or_else(|| {
            format!(
                "{} has no coordinator",
                place.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
        (sessions.home().to_path_buf(), key)
    };
    if !HANDING
        .lock()
        .map_err(|_| unavailable())?
        .insert(key.clone())
    {
        return Err("a new conversation is already being opened".into());
    }
    let _one = Handing(key.clone());
    let note = place.join(NOTE);
    let (old, name, turn, prior) = {
        let mut sessions = lock()?;
        let old = sessions.seat_of(&key).ok_or_else(|| {
            format!(
                "{} has no open session",
                place.file_name().unwrap_or_default().to_string_lossy()
            )
        })?;
        let name = sessions.session_of(&old)?.label;
        let turn = sessions.queue.attention(&old).completion_seq;
        (old.clone(), name, turn, shown(&home, &old))
    };
    let open_tasks = || -> Result<Vec<crate::ledger::Task>, String> {
        Ok(crate::ledger::Ledger::open(&home)
            .list()?
            .into_iter()
            .filter(|t| t.place == place && t.closed.is_none())
            .collect())
    };
    let (asked, turn) = match (how, &prior) {
        (How::Finish | How::Anyway, Some(Turnover::Failed { asked, turn, .. })) => (*asked, *turn),
        (How::Finish | How::Anyway, _) => {
            return Err("there is no failed handoff check to answer".into());
        }
        _ => (crate::queue::now_ms(), turn),
    };
    let still = |sessions: &crate::sessions::Sessions| {
        sessions.seat_of(&key).as_deref() == Some(old.as_str())
    };
    if how != How::Anyway {
        let prompt = match how {
            How::Finish => finish_prompt(&check(&note, asked, &open_tasks()?)),
            _ => ASK.to_string(),
        };
        show(&home, &old, Some(Turnover::Asking { turn, asked }));
        if let Err(e) = lock()?.prompt_as_user(&old, prompt) {
            show(&home, &old, prior);
            return Err(e);
        }
        let until = std::time::Instant::now() + wait;
        loop {
            {
                let sessions = lock()?;
                if !still(&sessions) {
                    show(&home, &old, None);
                    return Err(format!(
                        "{name}'s session ended before its note was checked"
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
            &home,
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
    let shown_note = (checked.written.is_some() && !text.is_empty()).then_some(text.as_str());
    let seat = {
        let sessions = lock()?;
        if !still(&sessions) {
            drop(sessions);
            show(&home, &old, None);
            return Err(format!(
                "{name}'s session ended before the fresh one started"
            ));
        }
        drop(sessions);
        lock()?.session_of(&old)?
    };
    let opened = match seat.teammate.clone() {
        // A bot's seat: the same bot, a new conversation (its brief, then the note).
        Some(bot) => {
            // The checks the window's New conversation runs before the old seat ends (`Op::TeamOpen` with `fresh`):
            // a plugin's check and the memory hold, waited out here.
            let start = crate::api::StartSession {
                account: None,
                kind: seat.kind,
                project: place.to_path_buf(),
                worktree: false,
                label: seat.label.clone(),
                args: vec![],
                model: None,
                effort: None,
                resume: None,
            };
            unheld(registry, &home, &key, &old, turn, asked, || {
                crate::plugins::check_start(&home, crate::plugins::Asker::Owner, &start)?;
                crate::pressure::check_start(&start, crate::pressure::Who::Owner, false, "start")
            })?;
            lock()?.end_seat(&old)?;
            open_seat(
                registry,
                &bot,
                None,
                seat.level,
                Opener::Fresh(seat.parent.clone(), shown_note),
            )?
        }
        // A session the user named: a new one of the same agent, model and account, started before the old one ends.
        None => fresh_session(registry, &home, &key, &seat, turn, asked, shown_note)?,
    };
    // A coordinator the user named is a session id: the role moves to the new session.
    if key == old {
        crate::ledger::Ledger::open(&home).set_rule(place, |p| {
            p.coordinator = Some(opened.session.id.clone());
            Ok(())
        })?;
        crate::events::tasks(place);
        lock()?.end_seat(&old)?;
    }
    show(&home, &old, None);
    show(
        &home,
        &opened.session.id,
        Some(Turnover::TookOver {
            turn,
            anyway: how == How::Anyway,
            note: text,
        }),
    );
    Ok(Some(opened))
}

/// How often a held start is tried again.
const HELD_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs `go` until no memory-pressure hold refuses it, showing the hold on `old` meanwhile. Ends early, with an error,
/// when `old` is no longer the coordinator's seat or the core stops.
#[allow(clippy::too_many_arguments)]
fn unheld<T>(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    key: &str,
    old: &str,
    turn: u64,
    asked: u64,
    mut go: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    loop {
        match go() {
            Err(e) if crate::pressure::is_held(&e) => {
                show(home, old, Some(Turnover::Held { turn, asked }));
                std::thread::sleep(HELD_RETRY);
                let sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())?;
                if sessions.stopped() || sessions.seat_of(key).as_deref() != Some(old) {
                    drop(sessions);
                    show(home, old, None);
                    return Err(format!("{e}; the handover stopped"));
                }
            }
            r => return r,
        }
    }
}

/// A new session like `old` (no bot's seat) in its project, with the takeover prompt and the note as its first prompt.
fn fresh_session(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    key: &str,
    old: &crate::api::Session,
    turn: u64,
    asked: u64,
    note: Option<&str>,
) -> Result<Opened, String> {
    let budget = turnover_budget_line(registry, &old.project);
    let start = crate::api::StartSession {
        account: old.account.clone(),
        kind: old.kind,
        project: old.project.clone(),
        worktree: false,
        label: old.label.clone(),
        args: old.acp_agent.clone().into_iter().collect(),
        // An ACP agent's model and thinking level are its own options, set once it listed them (`seat_wants`).
        model: old.model.clone().filter(|_| old.kind != AgentKind::Acp),
        effort: old.effort.clone().filter(|_| old.kind != AgentKind::Acp),
        resume: None,
    };
    // The owner's own Start path: every start check and hook applies, a memory hold too (waited out, never passed).
    let session = match unheld(registry, home, key, &old.id, turn, asked, || {
        crate::server::start_as_owner(registry, home, &start)
    })? {
        Reply::Started { session } => session,
        _ => return Err("the fresh session did not start".into()),
    };
    if session.state != crate::api::SessionState::Running {
        return Err(format!(
            "the fresh session did not start: {}",
            session
                .problem
                .as_ref()
                .map(|p| p.cause.as_str())
                .unwrap_or("it failed")
        ));
    }
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    if old.kind == AgentKind::Acp {
        sessions.seat_wants(&session.id, old.model.clone(), old.effort.clone());
    }
    let prompt = match note {
        Some(note) => format!(
            "{TAKEOVER_PLAIN}{budget} Its handoff note (.scratch/lead/handoff.md), as Nunchiro checked it, is below: take \
             over from it.\n\n<handoff>\n{note}\n</handoff>"
        ),
        None => format!(
            "{TAKEOVER_PLAIN}{budget} When .scratch/lead/handoff.md exists, read it first and take over from it."
        ),
    };
    sessions.prompt_as_user(&session.id, prompt)?;
    Ok(Opened {
        session,
        started: true,
        why: None,
    })
}

/// " <budget sentence>" for the place of `project`, or nothing without a budget.
fn turnover_budget_line(registry: &Mutex<crate::sessions::Sessions>, project: &Path) -> String {
    let Ok(home) = registry.lock().map(|s| s.home().to_path_buf()) else {
        return String::new();
    };
    let place = fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    budget_line(crate::ledger::Ledger::open(&home).coordinator_turn_budget(&place))
        .map(|l| format!(" {l}"))
        .unwrap_or_default()
}

/// A core restart, for tests: this home's states leave memory; the next read takes them from `FILE`.
#[cfg(test)]
pub(crate) fn forget(home: &Path) {
    shown_map().retain(|_, (h, _)| h != home);
    if let Ok(mut loaded) = LOADED.lock() {
        loaded.remove(home);
    }
}
