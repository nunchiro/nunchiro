//! Coordinator turnover, on the user's press alone (`Op::TeamTurnover`): nothing here starts one by itself. The
//! coordinator is asked for its handoff note, and the core checks it: the note was written after the ask, and every
//! open task of the place is named in it (its id or its title). A pass opens a fresh session with the note in its first
//! prompt: the same bot's seat when a bot coordinates (its old session ends), else a session of the same agent, model,
//! account and arguments, in Full access (`starts_lead`), that becomes the place's coordinator, with its tasks and
//! workers (the old session stays open until it closes itself or the user does: `last_step`). A fail leaves the role
//! with the old session: the user picks on a card (finish the note, start anyway). A fresh start that fails asks nothing again: its card offers
//! Retry and Keep this session. No model judges. The coordinator is the place's (`Sessions::coordinator_key`): the
//! session the user named, else its lead bot.
use super::place::check_opened;
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Where a coordinator writes its handoff note, in its project (the `ASK` prompt's path).
pub(crate) const NOTE: &str = ".scratch/lead/handoff.md";
/// Where the shown states are, in the core's home: a card comes back after a restart.
const FILE: &str = "turnover.json";
/// How long the old session has for the turn that writes its note; past it the note is checked as it is. Also how long
/// a fresh start waits for the old session to finish a turn before it ends it.
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How often the core's loop looks for cards to take away, per core.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
/// How often a held start is tried again.
const HELD_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

/// What the window shows for a session (`api::Session::turnover`). Kept in `FILE`, except an asked or held state: a
/// restart ends that handover.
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
    /// The fresh session's start is held by memory pressure: the old session keeps coordinating, and the start is tried
    /// again until the hold ends.
    Held { turn: u64, asked: u64 },
    /// The note passed (or the user said Start anyway), but the fresh session could not start (`reason`): nothing is
    /// asked again until the user picks Retry or Keep this session.
    StartFailed {
        turn: u64,
        asked: u64,
        at: u64,
        reason: String,
        anyway: bool,
    },
    /// Never made any more: an older version's card of a session past its turn budget. Read, so the rest of its file
    /// still reads, and dropped.
    Past { turn: u64, budget: u64 },
    /// On the new session: it took over from a session at turn `turn`. `anyway`: the user started it past a failed check.
    TookOver {
        turn: u64,
        anyway: bool,
        note: String,
        /// The project notes started with this handover (the first of the place): the line offers their Undo.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        notes_started: bool,
    },
}

/// The user's ask (`Op::TeamTurnover`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The ⋯ menu's "New Lead": the ask for the note, then the check.
    Now,
    /// A failed check's "Ask it to finish the note": the missing items go to the old session, then the check again.
    Finish,
    /// A failed check's "Start anyway": the fresh session starts with the note as it is, and is told what failed.
    Anyway,
    /// A failed start's "Retry": the note is checked again and the fresh session started again; nothing is asked.
    Retry,
    /// A failed start's "Keep this session": the card goes.
    Keep,
}

/// One core's file: the shown states.
#[derive(Default, Serialize, Deserialize)]
struct Disk {
    #[serde(default)]
    shown: BTreeMap<String, Turnover>,
    /// Nothing acts on these two: what an older version stored for its automatic handovers (a session's raised turn
    /// budget, a place's last context handover), written back as read so that version finds it again.
    #[serde(default)]
    kept: BTreeMap<String, u64>,
    #[serde(default)]
    context_at: BTreeMap<PathBuf, u64>,
}
/// Every core of the process (tests run several homes), by home.
static STATE: Mutex<BTreeMap<PathBuf, Disk>> = Mutex::new(BTreeMap::new());

fn kept_on_disk(t: &Turnover) -> bool {
    !matches!(
        t,
        Turnover::Asking { .. } | Turnover::Held { .. } | Turnover::Past { .. }
    )
}
/// This home's state, read from `FILE` the first time.
fn with<T>(home: &Path, f: impl FnOnce(&mut Disk) -> T) -> T {
    let mut all = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let disk = all.entry(home.to_path_buf()).or_insert_with(|| {
        let mut d: Disk = store::read_regular(&home.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        d.shown.retain(|_, t| kept_on_disk(t));
        d
    });
    f(disk)
}
fn save(home: &Path) {
    let bytes = with(home, |d| {
        let shown: BTreeMap<&String, &Turnover> =
            d.shown.iter().filter(|(_, t)| kept_on_disk(t)).collect();
        serde_json::to_vec(
            &serde_json::json!({ "shown": shown, "kept": d.kept, "context_at": d.context_at }),
        )
        .unwrap_or_default()
    });
    if let Err(e) = store::atomic_write(&home.join(FILE), &bytes) {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Team,
            format_args!("coordinator turnover: {FILE} not written: {e}"),
        );
    }
}

/// The turnover a session shows, if any (sessions/read.rs fills `api::Session::turnover` from it).
pub(crate) fn shown(home: &Path, session: &str) -> Option<Turnover> {
    with(home, |d| d.shown.get(session).cloned())
}
fn show(home: &Path, session: &str, turnover: Option<Turnover>) {
    with(home, |d| match turnover {
        Some(t) => d.shown.insert(session.to_string(), t),
        None => d.shown.remove(session),
    });
    save(home);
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

/// Whether `text` holds `word` with no letter, digit, `-` or `_` on either side (a task id `t1` is not in `t12`).
fn has_word(text: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    !word.is_empty()
        && text.match_indices(word).any(|(i, _)| {
            !text[..i].chars().next_back().is_some_and(part)
                && !text[i + word.len()..].chars().next().is_some_and(part)
        })
}

/// Checks `note` against the ask at `asked` (ms) and the place's open tasks: an id as a whole word, a title as a
/// phrase, both case-insensitive.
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
            && (has_word(&text, &t.id.to_lowercase()) || text.contains(&t.title.to_lowercase()))
    };
    Check {
        written,
        missing: open.iter().filter(|t| !named(t)).cloned().collect(),
    }
}

/// The ask for the handoff note.
const ASK: &str = "The user is starting a new Lead: a fresh session takes over from you once Nunchiro has checked your \
     handoff note. Start no new work. In this turn only: write what is unfinished (open tasks, workers still running, \
     questions waiting for the user, decisions not yet recorded) into .scratch/lead/handoff.md, and name every open \
     task of `nunchiro task list` in it by its id and title.";

/// The last step of `old`, in its ask: it closes itself once the new Lead has written. A text that it typed and that
/// still waits in a busy session goes with it; a room message stays. The core closes a bot's old seat, so it has none.
fn last_step(old: &crate::api::Session) -> String {
    if old.teammate.is_some() {
        return String::new();
    }
    format!(
        "\n\nStay open after this turn. When a message says that the new Lead has taken over, go through this list:\n\
         1. Its sender (`from` in `nunchiro agent check`) is the present Lead: `place.coordinator` in `nunchiro task \
         list --json`.\n\
         2. No text of yours waits in the `send_queue` of the new Lead (`nunchiro agent get <its id> --json`): it is \
         lost when you close.\n\
         3. No job of yours runs, here or on another machine, and the new Lead has every report of your running \
         workers.\n\
         4. As the last look, run `nunchiro agent check`. Send a report that it shows to the new Lead first, for its \
         card: `nunchiro agent send --to <its id> \"<report>\"`.\n\
         5. Directly before the close, your own `send_queue` is empty (`nunchiro agent get {id} --json`): a message of \
         the user that waits there is lost too.\n\
         Then say your last words and run `nunchiro session close {id}` as your last command. If something is left or \
         you are not sure, stay open and say why in one line.",
        id = old.id
    )
}

fn finish_prompt(c: &Check) -> String {
    let mut what = vec![];
    if c.written.is_none() {
        what.push("it was not written after the handover was asked".to_string());
    }
    if !c.missing.is_empty() {
        what.push(format!(
            "these open tasks are not named in it: {}",
            tasks_named(&c.missing)
        ));
    }
    format!(
        "Nunchiro checked your handoff note and it is not finished: {}. In this turn only, complete \
         .scratch/lead/handoff.md; start no new work.",
        what.join(", and ")
    )
}
fn tasks_named(tasks: &[crate::ledger::Task]) -> String {
    tasks
        .iter()
        .map(|t| format!("{} ({})", t.id, t.title))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The fresh session's takeover text, after its brief (a bot) or alone (a session the user named): what the check
/// found and the note, quoted so nothing in it can close the quote.
fn takeover(old: &crate::api::Session, notes: &str, c: &Check, note: &str, anyway: bool) -> String {
    let who = if old.teammate.is_some() {
        "## You take over\nYou are a fresh Lead conversation that takes over from an earlier one."
            .into()
    } else {
        format!(
            "You are a fresh session that takes over as the coordinator of this project from an earlier session. \
             Run `nunchiro task list` first. Read its handoff note, if there is one, and every open card (`nunchiro \
             task show <id>`). Then tell the earlier session in one message that you have taken over: `nunchiro agent \
             send --to {} \"I have taken over, <n> open cards read.\"`.",
            old.id
        )
    };
    let quoted = || {
        format!(
            "\n\n<handoff>\n{}\n</handoff>",
            note.replace("</handoff", "<\\/handoff")
        )
    };
    let found = match (c.written.is_some() && !note.is_empty(), anyway) {
        (true, false) => format!(
            " Its handoff note (.scratch/lead/handoff.md), as Nunchiro checked it, is below: take over from it.{}",
            quoted()
        ),
        (true, true) => format!(
            " The handoff check failed and the user started you anyway: these tasks were not in the note: {}. Read \
             them in `nunchiro task list`. Its note is below.{}",
            tasks_named(&c.missing),
            quoted()
        ),
        (false, _) => {
            " There is no handoff note from it: start from `nunchiro task list` and the room."
                .into()
        }
    };
    format!("{who}{notes}{found}")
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

/// When the loop last looked, per core home (`WATCH_EVERY`).
static LAST: Mutex<BTreeMap<PathBuf, std::time::Instant>> = Mutex::new(BTreeMap::new());
/// A test that drives `watch` itself makes its next call look at once, instead of sleeping out `WATCH_EVERY`.
#[cfg(test)]
pub(crate) fn look_now(home: &std::path::Path) {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).remove(home);
}
/// The core's loop: a closed session's state goes, and so does a card of a session that no longer coordinates.
pub(crate) fn watch(registry: &Mutex<crate::sessions::Sessions>) {
    let Ok(home) = registry.lock().map(|s| s.home().to_path_buf()) else {
        return;
    };
    {
        let Ok(mut last) = LAST.lock() else { return };
        if last.get(&home).is_some_and(|l| l.elapsed() < WATCH_EVERY) {
            return;
        }
        last.insert(home.clone(), std::time::Instant::now());
    }
    let places = places(&home);
    let Ok(mut sessions) = registry.lock() else {
        return;
    };
    let seats: Vec<String> = places
        .iter()
        .filter_map(|p| sessions.coordinator_key(p))
        .filter_map(|k| sessions.legacy_role_seat(&k))
        .collect();
    let mine: Vec<(String, Turnover)> = with(&home, |d| {
        d.shown
            .iter()
            .map(|(id, t)| (id.clone(), t.clone()))
            .collect()
    });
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
        if key.and_then(|k| sessions.legacy_role_seat(&k)).as_deref() != Some(session) {
            return Err("that session does not coordinate its project".into());
        }
        place
    };
    run(registry, &place, how, WAIT).map(|o| o.map_or(Reply::Ack, Opened::reply))
}

/// One turnover of `place`'s coordinator. `Ok(Some)`: a fresh session took over. `Ok(None)`: a card waits (a failed
/// check or start), or Keep took one away. A session the user named stays open after it. Whatever goes wrong, no
/// asked or held state is left behind: the card the user answered comes back, or none.
pub(crate) fn run(
    registry: &Mutex<crate::sessions::Sessions>,
    place: &Path,
    how: How,
    wait: std::time::Duration,
) -> Result<Option<Opened>, String> {
    let (home, seat) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        let seat = sessions
            .coordinator_key(place)
            .and_then(|k| sessions.seat_in(&k, place));
        (sessions.home().to_path_buf(), seat)
    };
    let prior = seat.as_deref().and_then(|s| shown(&home, s));
    let out = turn_over(registry, &home, place, how, wait);
    if let Some(seat) = &seat
        && matches!(
            shown(&home, seat),
            Some(Turnover::Asking { .. } | Turnover::Held { .. })
        )
    {
        let back =
            prior.filter(|t| matches!(t, Turnover::Failed { .. } | Turnover::StartFailed { .. }));
        show(&home, seat, back);
    }
    out
}

/// The ask for the handoff note; a place with project notes is pointed at them rather than having them copied.
fn ask_prompt(home: &Path, place: &Path, old: &crate::api::Session) -> String {
    let last = last_step(old);
    match crate::project_notes::paths_line(home, place, false) {
        Some(notes) => {
            format!(
                "{ASK} {notes} Point to them in the handoff note rather than copying them.{last}"
            )
        }
        None => format!("{ASK}{last}"),
    }
}

/// Whether this handover starts the place's project notes (its first, never small work: once the fresh session
/// started), and the line with the notes' paths for the fresh session's first prompt.
fn takeover_notes(home: &Path, place: &Path) -> (bool, String) {
    let starting = crate::project_notes::will_start(home, place);
    let line = crate::project_notes::paths_line(home, place, starting);
    (starting, line.map(|l| format!(" {l}")).unwrap_or_default())
}

/// The handover's line in the project notes' progress (how its check went, the tasks carried over), after the notes
/// started when this is the place's first handover. Whether they started.
fn handover_noted(
    home: &Path,
    place: &Path,
    starting: bool,
    (anyway, how): (bool, How),
    carried: usize,
) -> bool {
    let started = starting
        && crate::project_notes::start(home, place, "at the first handover").unwrap_or_else(|e| {
            eprintln!("project notes not started: {e}");
            false
        });
    let how_line = match (anyway, how) {
        (true, _) => "started anyway, past the check",
        (false, How::Finish | How::Retry) => "note finished after the check asked",
        _ => "checked",
    };
    let line = format!(
        "Handover {} · {how_line} · {carried} {} carried over",
        crate::project_notes::handovers(home, place) + 1,
        if carried == 1 { "task" } else { "tasks" }
    );
    crate::project_notes::progress(home, place, &line, "coordinator", started);
    started
}

/// `place`'s open tasks.
fn open_tasks(home: &Path, place: &Path) -> Result<Vec<crate::ledger::Task>, String> {
    Ok(crate::ledger::Ledger::open(home)
        .list()?
        .into_iter()
        .filter(|t| t.place == place && t.closed.is_none())
        .collect())
}

fn turn_over(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    place: &Path,
    how: How,
    wait: std::time::Duration,
) -> Result<Option<Opened>, String> {
    let unavailable = || "session registry unavailable".to_string();
    let lock = || registry.lock().map_err(|_| unavailable());
    let project = place
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let key = lock()?
        .coordinator_key(place)
        .ok_or_else(|| format!("{project} has no coordinator"))?;
    if !HANDING
        .lock()
        .map_err(|_| unavailable())?
        .insert(key.clone())
    {
        return Err("a new conversation is already being opened".into());
    }
    let _one = Handing(key.clone());
    let note = place.join(NOTE);
    let (old, turn, prior) = {
        let mut sessions = lock()?;
        let old = sessions
            .seat_in(&key, place)
            .ok_or_else(|| format!("{project} has no open session"))?;
        let row = sessions.session_of(&old)?;
        let turn = sessions.queue.attention(&old).completion_seq;
        (row, turn, shown(home, &old))
    };
    if how == How::Keep {
        if !matches!(prior, Some(Turnover::StartFailed { .. })) {
            return Err("there is no turnover card to answer".into());
        }
        show(home, &old.id, None);
        return Ok(None);
    }
    let (asked, turn, anyway) = match (how, &prior) {
        (How::Finish | How::Anyway, Some(Turnover::Failed { asked, turn, .. })) => {
            (*asked, *turn, how == How::Anyway)
        }
        (How::Finish | How::Anyway, _) => {
            return Err("there is no failed handoff check to answer".into());
        }
        (
            How::Retry,
            Some(Turnover::StartFailed {
                asked,
                turn,
                anyway,
                ..
            }),
        ) => (*asked, *turn, *anyway),
        (How::Retry, _) => return Err("there is no failed start to retry".into()),
        _ => (crate::queue::now_ms(), turn, false),
    };
    let still = |sessions: &crate::sessions::Sessions| {
        sessions.coordinator_key(place).as_ref() == Some(&key)
            && sessions.seat_in(&key, place).as_ref() == Some(&old.id)
            && old
                .teammate
                .as_ref()
                .is_none_or(|bot| check_opened(sessions, bot, &old).is_ok())
    };
    if matches!(how, How::Now | How::Finish) {
        let prompt = match how {
            How::Finish => finish_prompt(&check(&note, asked, &open_tasks(home, place)?)),
            _ => ask_prompt(home, place, &old),
        };
        {
            let mut sessions = lock()?;
            if !still(&sessions) {
                return Err("the coordinator changed".into());
            }
            if let Some(bot) = &old.teammate {
                check_change(&sessions, bot, place, false)?;
            }
            show(home, &old.id, Some(Turnover::Asking { turn, asked }));
            sessions.prompt_as_user(&old.id, prompt)?;
        }
        wait_for_note(registry, &old, still, wait)?;
    }
    let failed = |c: &Check| {
        show(
            home,
            &old.id,
            Some(Turnover::Failed {
                turn,
                asked,
                at: crate::queue::now_ms(),
                written: c.written,
                missing: c.missing.iter().map(|t| t.title.clone()).collect(),
                note: quote(&note),
            }),
        );
    };
    let mut checked = check(&note, asked, &open_tasks(home, place)?);
    if !anyway && !checked.passed() {
        failed(&checked);
        return Ok(None);
    }
    // The start's own checks (a plugin's, the memory hold), as the user's Start runs them; a hold is waited out.
    let start = fresh_start(lock()?, &old);
    let start_failed = |reason: String| {
        show(
            home,
            &old.id,
            Some(Turnover::StartFailed {
                turn,
                asked,
                at: crate::queue::now_ms(),
                reason,
                anyway,
            }),
        );
    };
    let held = match unheld(registry, home, still, &old.id, turn, asked, || {
        crate::plugins::check_start(home, crate::plugins::Asker::Owner, &start)?;
        crate::pressure::check_start(&start, crate::pressure::Who::Window, false, "window start")
    }) {
        Ok(held) => held,
        // A check that refuses the start (a plugin's) is a failed start: its card, nothing asked again.
        Err(e) if still(&*lock()?) => {
            start_failed(e);
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    // A hold took time: the tasks may have changed, so the note is checked again.
    if held {
        checked = check(&note, asked, &open_tasks(home, place)?);
        if !anyway && !checked.passed() {
            failed(&checked);
            return Ok(None);
        }
    }
    let text = quote(&note);
    // The tasks carried over, counted before the takeover (nothing fails after it).
    let (starting, notes_text) = takeover_notes(home, place);
    let carried = open_tasks(home, place)?.len();
    let section = takeover(&old, &notes_text, &checked, &text, anyway);
    let started = match &old.teammate {
        Some(bot) => bot_seat(registry, &old, bot, still, &section, wait),
        None => named_session(registry, home, place, &start, &old, &section),
    };
    let opened = match started {
        Ok(opened) => opened,
        Err(e) if e.starts_with(HELD_HERE) => {
            // The prompt went to this exact chat. It stays open on a hold.
            if still(&*lock()?) {
                show(home, &old.id, prior);
            }
            return Err(e);
        }
        // No fresh session: the old one keeps coordinating, and nothing is asked again until the user picks.
        Err(e) if still(&*lock()?) => {
            start_failed(e);
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    if key == old.id {
        let new = opened.session.id.as_str();
        // A bot's seat that the user named: its new seat has the workers already, and the old one ended.
        if old.teammate.is_some() {
            crate::ledger::Ledger::open(home).name_lead(place, None, new)?;
        }
        crate::events::tasks(place);
    }
    show(home, &old.id, None);
    show(
        home,
        &opened.session.id,
        Some(Turnover::TookOver {
            turn,
            anyway,
            note: text,
            notes_started: handover_noted(home, place, starting, (anyway, how), carried),
        }),
    );
    Ok(Some(opened))
}

/// The start of a session like `old`: its agent, model, account and launch arguments (never wider: unknown ones are
/// left out). An ACP agent's model and thinking level are its own options, set once it listed them (`seat_wants`).
fn fresh_start(
    sessions: std::sync::MutexGuard<'_, crate::sessions::Sessions>,
    old: &crate::api::Session,
) -> crate::api::StartSession {
    let args = sessions
        .launch_args(&old.id)
        .unwrap_or_else(|| old.acp_agent.clone().into_iter().collect());
    crate::api::StartSession {
        account: old.account.clone(),
        kind: old.kind,
        project: old.project.clone(),
        worktree: false,
        label: old.label.clone(),
        args,
        model: old.model.clone().filter(|_| old.kind != AgentKind::Acp),
        effort: old.effort.clone().filter(|_| old.kind != AgentKind::Acp),
        resume: None,
        permission_mode: None,
    }
}

fn wait_for_note(
    registry: &Registry,
    old: &crate::api::Session,
    still: impl Fn(&Sessions) -> bool,
    wait: std::time::Duration,
) -> Result<(), String> {
    let until = std::time::Instant::now() + wait;
    loop {
        {
            let sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            if !still(&sessions) {
                return Err(format!(
                    "{}'s session ended before its note was checked",
                    old.label
                ));
            }
            if sessions.seat_idle(&old.id) {
                break;
            }
        }
        // Past the wait the note is checked as it is; a failed check leaves the session open as always.
        if std::time::Instant::now() >= until {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(())
}

/// Runs `go` until no memory-pressure hold refuses it, showing the hold on `old` meanwhile. `Ok(true)`: it was held
/// at least once. Ends early, with an error, when `old` is no longer the coordinator's seat or the core stops.
fn unheld(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    still: impl Fn(&Sessions) -> bool,
    old: &str,
    turn: u64,
    asked: u64,
    mut go: impl FnMut() -> Result<(), String>,
) -> Result<bool, String> {
    let mut held = false;
    loop {
        match go() {
            Err(e) if crate::pressure::is_held(&e) => {
                held = true;
                show(home, old, Some(Turnover::Held { turn, asked }));
                std::thread::sleep(HELD_RETRY);
                let sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())?;
                if sessions.stopped() || !still(&sessions) {
                    return Err(format!("{e}; the handover stopped"));
                }
            }
            Err(e) => return Err(e),
            Ok(()) => return Ok(held),
        }
    }
}

/// Ends `old` once it is between turns (the check and the end in one lock, as `fresh_lead`); past `wait` it is ended
/// as it is, since its successor already runs.
fn end_when_idle(
    registry: &Mutex<crate::sessions::Sessions>,
    old: &crate::api::Session,
    bot: &str,
    still: impl Fn(&Sessions) -> bool,
    wait: std::time::Duration,
) -> Result<(), String> {
    let until = std::time::Instant::now() + wait;
    loop {
        {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?;
            if !still(&sessions) {
                return Err("the coordinator changed".into());
            }
            if sessions.seat_idle(&old.id) || std::time::Instant::now() >= until {
                check_change(&sessions, bot, &old.project, true)?;
                return sessions.end_seat(&old.id);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// A bot's seat: the same bot, a new conversation (its brief, then `section`). The old seat ends between turns first
/// (one seat per bot). A bot the user named as a session coordinates on through its new seat (`turn_over`).
fn bot_seat(
    registry: &Mutex<crate::sessions::Sessions>,
    old: &crate::api::Session,
    bot: &str,
    still: impl Fn(&Sessions) -> bool,
    section: &str,
    wait: std::time::Duration,
) -> Result<Opened, String> {
    end_when_idle(registry, old, bot, still, wait)?;
    open_seat(
        registry,
        bot,
        None,
        old.level,
        Opening::Pressed(
            Opener::Fresh(old.parent.clone(), Some(section)),
            Some(&old.project),
            Some(super::LeadPress::default()),
        ),
    )
}

/// A session the user named: a new one through the window's own Start (`start_like_window`: a plugin's check, the
/// memory hold, then the start) as a Lead of the user (`starts_lead`), and `section` as its first prompt. A row that
/// failed, or a first prompt that did not go, closes the new session again.
fn named_session(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    place: &Path,
    start: &crate::api::StartSession,
    old: &crate::api::Session,
    section: &str,
) -> Result<Opened, String> {
    let session =
        match crate::http::start_like_window(registry, home, start, &old.id, Admission::Tab)
            .map_err(|e| match crate::problems::failed_card(start, &e).1 {
                Some(problem) => format!("the fresh session did not start: {}", problem.cause),
                None => e,
            })? {
            Reply::Started { session, .. } => session,
            _ => return Err("the fresh session did not start".into()),
        };
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let gone = |sessions: &mut crate::sessions::Sessions, why: String| {
        let _ = sessions.close(&session.id, true, false);
        Err(why)
    };
    if session.state != crate::api::SessionState::Running {
        let why = session
            .problem
            .as_ref()
            .map(|p| p.cause.clone())
            .unwrap_or_else(|| "it failed".into());
        return gone(
            &mut sessions,
            format!("the fresh session did not start: {why}"),
        );
    }
    if sessions.coordinator_key(place).as_ref() != Some(&old.id)
        || sessions.seat_in(&old.id, place).is_none()
    {
        return gone(&mut sessions, "the coordinator changed".into());
    }
    if old.kind == AgentKind::Acp {
        sessions.seat_wants(&session.id, old.model.clone(), old.effort.clone());
    }
    // It reads the old one's note: it takes over the outside-read mark.
    if let Some(source) = sessions.read_outside(&old.id)
        && let Err(e) = crate::team::mark_outside(home, &session.id, source)
    {
        return gone(&mut sessions, e);
    }
    if let Err(e) = sessions.prompt_as_user(&session.id, section.to_string()) {
        return gone(
            &mut sessions,
            format!("the fresh session did not take its first prompt: {e}"),
        );
    }
    sessions.take_role(place, &old.id, &session.id)?;
    Ok(Opened {
        session,
        started: true,
        why: None,
    })
}

/// A core restart, for tests: this home's state leaves memory; the next read takes it from `FILE`.
#[cfg(test)]
pub(crate) fn forget(home: &Path) {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).remove(home);
}
