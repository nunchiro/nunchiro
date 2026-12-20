//! Coordinator turnover. At its turn budget (or on the user's "Hand over now") the coordinator is asked for its handoff
//! note, and the core checks it: the note was written after the ask, and every open task of the place is named in it
//! (its id or its title). A pass ends the old session and opens a fresh one with the note in its first prompt: the same
//! bot's seat when a bot coordinates, else a session of the same agent, model, account, permission mode and arguments
//! that becomes the place's coordinator, with its tasks and workers. A fail leaves the old session open: the user picks
//! on a card (finish the note, start anyway). A fresh start that fails asks nothing again: its card offers Retry and
//! Keep this session. No model judges. The coordinator is the place's (`Sessions::coordinator_key`): the session the
//! user named, else its lead bot. Turns count over the session's whole life (they stand for its context fill).
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// A lead's rule sentences with the turn budget's: the turnover enforces the budget, so its sentence comes from here,
/// said once while the rule sentences still carry it too.
pub(crate) fn rules_with_budget(ledger: &crate::ledger::Ledger, p: &Path) -> String {
    let rules = crate::ledger::rule_sentences(&ledger.place(p), p);
    let rules = match budget_line(ledger.coordinator_turn_budget(p)) {
        Some(line) if !rules.contains(&line) => format!("{rules} {line}"),
        _ => rules,
    };
    match ledger.place(p).context_handover {
        0 => rules,
        at => format!("{rules} At {at}% of your context, a fresh session takes over the same way."),
    }
}

/// Allowed range and default of `Place.context_handover` (percent of the coordinator's context; 0 off).
pub const CONTEXT_MIN: u32 = 50;
pub const CONTEXT_MAX: u32 = 95;
pub const CONTEXT_DEFAULT: u32 = 80;
/// A place hands over on its context at most once in this long (ms), whatever the fill says after.
const CONTEXT_EVERY_MS: u64 = 4 * 60 * 60 * 1000;
/// A context handover that stopped after its ask went out is tried again this much later (ms), not on the next pass.
const CONTEXT_RETRY_MS: u64 = 10 * 60 * 1000;

/// How far a turnover got before it returned: what a failed context handover leaves done depends on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reached {
    /// Nothing happened yet (another turnover runs, no coordinator, no session).
    Nothing,
    /// The coordinator was asked (or the ask was being sent) for its handoff note.
    Asked,
    /// A fresh session started.
    Started,
}
pub(crate) fn context_default() -> u32 {
    CONTEXT_DEFAULT
}
pub(crate) fn is_context_default(at: &u32) -> bool {
    *at == CONTEXT_DEFAULT
}
/// The user's word for `context-handover` (`50..=95`, or `"none"` / `"0"` for off).
pub(crate) fn context_choice(text: &str) -> Result<u32, String> {
    let trimmed = text.trim();
    if trimmed == "none" || trimmed == "0" {
        return Ok(0);
    }
    trimmed
        .parse::<u32>()
        .ok()
        .filter(|at| (CONTEXT_MIN..=CONTEXT_MAX).contains(at))
        .ok_or_else(|| {
            format!("the coordinator's context handover is {CONTEXT_MIN} to {CONTEXT_MAX} percent, or none")
        })
}
/// The context rule: the percent of its window a coordinator has used (`used_percentage` when the agent reported it,
/// else `used` of `window` tokens), when that is at or past `at` (0: off) and the place's last context handover
/// (`last`, ms) is `CONTEXT_EVERY_MS` before `now`.
pub(crate) fn context_ready(
    fill: crate::session_context::Fill,
    at: u32,
    last: Option<u64>,
    now: u64,
) -> Option<u64> {
    let pct = fill.percent()?;
    let rested = last.is_none_or(|l| now.saturating_sub(l) >= CONTEXT_EVERY_MS);
    (at > 0 && pct >= u64::from(at) && rested).then_some(pct)
}

/// Where a coordinator writes its handoff note, in its project (the `ASK` prompt's path).
pub(crate) const NOTE: &str = ".scratch/lead/handoff.md";
/// Where the shown states and the kept budgets are, in the core's home: a card comes back after a restart.
const FILE: &str = "turnover.json";
/// How long the old session has for the turn that writes its note; past it the note is checked as it is. Also how long
/// a fresh start waits for the old session to finish a turn before it ends it.
pub(crate) const WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// How often the core's loop looks for a coordinator past its budget, per core.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
/// How often a held start is tried again.
const HELD_RETRY: std::time::Duration = std::time::Duration::from_secs(5);

/// What the window shows for a session (`api::Session::turnover`). Kept in `FILE`, except an asked or held state
/// (after a restart that coordinator is asked again).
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
    /// The user named this session the coordinator when it was past its turn budget (`budget`) already: it hands over
    /// once a turn ends after `turn`, unless the user keeps it.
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

/// The user's ask (`Op::TeamTurnover`), or the core's own at the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The core's loop: the coordinator reached its budget.
    #[serde(skip)]
    Budget,
    /// The core's loop: the coordinator's context reached the place's `context_handover`.
    #[serde(skip)]
    Context,
    /// The ⋯ menu's "Hand over now": the same ask and check, before the budget.
    Now,
    /// A failed check's "Ask it to finish the note": the missing items go to the old session, then the check again.
    Finish,
    /// A failed check's "Start anyway": the fresh session starts with the note as it is, and is told what failed.
    Anyway,
    /// A failed start's "Retry": the note is checked again and the fresh session started again; nothing is asked.
    Retry,
    /// "Keep this session" (a failed start) and "Keep" (a session past its budget when named): its limit becomes its
    /// turns now plus one budget of the place's setting, and the card goes.
    Keep,
}

impl How {
    pub(super) fn admission(self) -> Admission<'static> {
        match self {
            Self::Now | Self::Finish | Self::Anyway | Self::Retry => Admission::Tab,
            Self::Budget | Self::Context | Self::Keep => Admission::Turnover,
        }
    }
}

/// One core's file: the shown states, and the turns each kept session's budget was raised by.
#[derive(Default, Serialize, Deserialize)]
struct Disk {
    #[serde(default)]
    shown: BTreeMap<String, Turnover>,
    #[serde(default)]
    kept: BTreeMap<String, u64>,
    /// When each place last handed over on its context (ms).
    #[serde(default)]
    context_at: BTreeMap<PathBuf, u64>,
}
/// Every core of the process (tests run several homes), by home.
static STATE: Mutex<BTreeMap<PathBuf, Disk>> = Mutex::new(BTreeMap::new());

fn kept_on_disk(t: &Turnover) -> bool {
    !matches!(t, Turnover::Asking { .. } | Turnover::Held { .. })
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
        eprintln!("coordinator turnover: {FILE} not written: {e}");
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
/// The turns a session's budget was raised by ("Keep").
fn kept(home: &Path, session: &str) -> u64 {
    with(home, |d| d.kept.get(session).copied().unwrap_or(0))
}

/// The brief's (and a named coordinator's room line's) sentence for a place's turn budget; none without a budget.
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

macro_rules! ask_rest {
    () => {
        "a fresh session takes over from you once Nunchiro has checked your handoff note. Start no new work. In this \
         turn only: write what is unfinished (open tasks, workers still running, questions waiting for the user, \
         decisions not yet recorded) into .scratch/lead/handoff.md, and name every open task of `nunchiro task list` in \
         it by its id and title."
    };
}
const ASK: &str = concat!("Your turn budget as coordinator is reached: ", ask_rest!());
const ASK_CONTEXT: &str = concat!("Your context as coordinator is nearly full: ", ask_rest!());
/// The ask for the handoff note: why the fresh session takes over.
fn ask(how: How) -> &'static str {
    if how == How::Context {
        ASK_CONTEXT
    } else {
        ASK
    }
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
fn takeover(bot: bool, budget: &str, c: &Check, note: &str, anyway: bool) -> String {
    let who = if bot {
        "## You take over\nYou are a fresh Lead conversation that takes over from an earlier one whose turn budget ran out."
    } else {
        "You are a fresh session that takes over as the coordinator of this project from an earlier session whose turn \
         budget ran out. Run `nunchiro task list` first."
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
    format!("{who}{budget}{found}")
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

/// What the loop does for a coordinator past its budget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Due {
    /// Ask it for its note: (place, seat, turns).
    Ask(PathBuf, String, u64),
    /// It was first seen past its budget (the user just named it, or the core just started): say so, and hand over
    /// once a turn ends after this one: (seat, turns, budget).
    Past(String, u64, u64),
}

/// The coordinators past their place's budget (raised by Keep), between turns, with no card up: what to do with each.
/// `seen`: each seat's turns at the last pass, so a seat first seen past its budget gets `Due::Past`, not an ask.
pub(crate) fn due(
    sessions: &crate::sessions::Sessions,
    places: &[PathBuf],
    budget: impl Fn(&Path) -> Option<u32>,
    seen: &mut BTreeMap<String, u64>,
) -> Vec<Due> {
    let busy = |key: &str| HANDING.lock().map_or(true, |on| on.contains(key));
    let home = sessions.home();
    let mut out = vec![];
    for place in places {
        let Some(key) = sessions.coordinator_key(place) else {
            continue;
        };
        let Some(seat) = sessions.seat_of(&key).filter(|_| !busy(&key)) else {
            continue;
        };
        let turns = sessions.queue.attention(&seat).completion_seq;
        let before = seen.insert(seat.clone(), turns);
        let Some(limit) = budget(place).map(|b| u64::from(b) + kept(home, &seat)) else {
            continue;
        };
        if turns < limit || !sessions.seat_idle(&seat) {
            continue;
        }
        match shown(home, &seat) {
            None if before.is_none_or(|b| b >= limit) => out.push(Due::Past(seat, turns, limit)),
            None => out.push(Due::Ask(place.clone(), seat, turns)),
            Some(Turnover::Past { turn, .. }) if turns > turn => {
                out.push(Due::Ask(place.clone(), seat, turns))
            }
            Some(_) => {}
        }
    }
    out
}

/// The coordinators the context rule may act on now, before any context is read: the place's rule is on, and its
/// coordinator is between turns, with no card up, no handover on its way and no merge card waiting in the place.
/// (place, seat).
pub(crate) fn context_candidates(
    sessions: &crate::sessions::Sessions,
    places: &[PathBuf],
    at: impl Fn(&Path) -> u32,
) -> Vec<(PathBuf, String)> {
    let busy = |key: &str| HANDING.lock().map_or(true, |on| on.contains(key));
    let merging = |place: &Path| {
        sessions.queue.owner_items().iter().any(
            |i| matches!(&i.owner, Some(crate::queue::OwnerAsk::Merge { place: p, .. }) if p == place),
        )
    };
    places
        .iter()
        .filter(|place| at(place) > 0 && !merging(place))
        .filter_map(|place| {
            let key = sessions.coordinator_key(place).filter(|k| !busy(k))?;
            let seat = sessions.seat_of(&key)?;
            let free = sessions.seat_idle(&seat) && shown(sessions.home(), &seat).is_none();
            free.then(|| (place.clone(), seat))
        })
        .collect()
}

/// Of `context_candidates`, those whose context (`fill`, by seat) is at or past their place's `context_handover` and
/// whose place last handed over on its context (`last`) long enough ago: (place, seat, percent).
pub(crate) fn context_due(
    sessions: &crate::sessions::Sessions,
    places: &[PathBuf],
    at: impl Fn(&Path) -> u32,
    fill: impl Fn(&str) -> Option<crate::session_context::Fill>,
    last: impl Fn(&Path) -> Option<u64>,
    now: u64,
) -> Vec<(PathBuf, String, u64)> {
    context_candidates(sessions, places, &at)
        .into_iter()
        .filter_map(|(place, seat)| {
            let pct = context_ready(fill(&seat)?, at(&place), last(&place), now)?;
            Some((place, seat, pct))
        })
        .collect()
}

/// A context handover that ended before any card of its own appeared (its seat still shows the placeholder ask, or
/// nothing): the placeholder goes and the room says so. Stopped before anything happened, the place's time is cleared
/// so the next pass may try again; once the ask went out (or a fresh session started) it waits `CONTEXT_RETRY_MS`.
pub(crate) fn context_not_done(home: &Path, place: &Path, seat: &str, why: &str, reached: Reached) {
    if !matches!(shown(home, seat), None | Some(Turnover::Asking { .. })) {
        return;
    }
    let retry = crate::queue::now_ms().saturating_sub(CONTEXT_EVERY_MS) + CONTEXT_RETRY_MS;
    with(home, |d| match reached {
        Reached::Nothing => d.context_at.remove(place),
        _ => d.context_at.insert(place.to_path_buf(), retry),
    });
    show(home, seat, None);
    let line = match reached {
        Reached::Nothing => format!(
            "The context handover did not happen ({why}); Nunchiro tries it again on a later pass."
        ),
        Reached::Asked => format!(
            "The context handover stopped after the coordinator was asked for its note ({why}); Nunchiro tries it again in 10 minutes."
        ),
        Reached::Started => format!(
            "A fresh session started, but the context handover did not finish ({why}); Nunchiro tries it again in 10 minutes if the context is still full."
        ),
    };
    let note = crate::room::advance_note(&line, Some(seat));
    if let Err(e) = crate::room::Log::open(home, place).team(seat, line, note) {
        eprintln!("coordinator turnover: room line not written: {e}");
    }
}

/// Tests: sets the place's last context handover (`Some`) and returns it as it is (`None` only reads).
#[cfg(test)]
pub(crate) fn test_context_at(home: &Path, place: &Path, at: Option<u64>) -> Option<u64> {
    with(home, |d| {
        if let Some(at) = at {
            d.context_at.insert(place.to_path_buf(), at);
        }
        d.context_at.get(place).copied()
    })
}
#[cfg(test)]
pub(crate) fn test_show(home: &Path, session: &str, turnover: Option<Turnover>) {
    show(home, session, turnover)
}

/// `context_due` of this core: the coordinators the rule may act on found first, then only their context read off
/// the registry lock (`session_context::sure_fill`), then each handover started, said once in the room, and the place's
/// time kept.
fn watch_context(
    registry: &std::sync::Arc<Mutex<crate::sessions::Sessions>>,
    home: &Path,
    places: &[PathBuf],
) {
    let ledger = crate::ledger::Ledger::open(home);
    let at = |p: &Path| ledger.place(p).context_handover;
    let seats = match registry.lock() {
        Ok(s) => context_candidates(&s, places, at),
        Err(_) => return,
    };
    let fills: BTreeMap<String, crate::session_context::Fill> = seats
        .into_iter()
        .filter_map(|(_, seat)| {
            let fill = crate::session_context::sure_fill(home, registry, &seat)?;
            Some((seat, fill))
        })
        .collect();
    if fills.is_empty() {
        return;
    }
    let now = crate::queue::now_ms();
    let due = match registry.lock() {
        Ok(sessions) => context_due(
            &sessions,
            places,
            at,
            |seat| fills.get(seat).copied(),
            |p| with(home, |d| d.context_at.get(p).copied()),
            now,
        ),
        Err(_) => return,
    };
    for (place, seat, pct) in due {
        with(home, |d| d.context_at.insert(place.clone(), now));
        let line = format!(
            "The coordinator's context is at {pct}%: Nunchiro asks it for its handoff note, and a fresh session takes over once the note passes its check."
        );
        let note = crate::room::advance_note(&line, Some(&seat));
        if let Err(e) = crate::room::Log::open(home, &place).team(&seat, line, note) {
            eprintln!("coordinator turnover: room line not written: {e}");
        }
        let turn = registry
            .lock()
            .map(|s| s.queue.attention(&seat).completion_seq)
            .unwrap_or(0);
        show(home, &seat, Some(Turnover::Asking { turn, asked: now }));
        let (registry, home2, place2, seat2) = (
            registry.clone(),
            home.to_path_buf(),
            place.clone(),
            seat.clone(),
        );
        let spawned = std::thread::Builder::new()
            .name("turnover".into())
            .spawn(move || context_turnover(&registry, &home2, &place2, &seat2, WAIT));
        if let Err(e) = spawned {
            eprintln!("coordinator turnover: no thread ({e})");
            context_not_done(home, &place, &seat, "no thread", Reached::Nothing);
        }
    }
}

/// One context handover of `place`'s coordinator `seat`, on its own thread; one that fails is undone as far as it got.
pub(crate) fn context_turnover(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    place: &Path,
    seat: &str,
    wait: std::time::Duration,
) {
    let reached = std::cell::Cell::new(Reached::Nothing);
    if let Err(e) = run_at(registry, place, How::Context, wait, &reached) {
        eprintln!("coordinator context handover for {}: {e}", place.display());
        context_not_done(home, place, seat, &e, reached.get());
    }
}

/// The core's loop: each coordinator past its budget gets its turnover on a thread of its own. A closed session's
/// state goes, and so does a card of a session that no longer coordinates.
/// When the loop last looked, per core home (`WATCH_EVERY`).
static LAST: Mutex<BTreeMap<PathBuf, std::time::Instant>> = Mutex::new(BTreeMap::new());
/// A test that drives `watch` itself makes its next call look at once, instead of sleeping out `WATCH_EVERY`.
#[cfg(test)]
pub(crate) fn look_now(home: &std::path::Path) {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).remove(home);
}
pub(crate) fn watch(registry: &std::sync::Arc<Mutex<crate::sessions::Sessions>>) {
    static SEEN: Mutex<BTreeMap<PathBuf, BTreeMap<String, u64>>> = Mutex::new(BTreeMap::new());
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
    watch_context(registry, &home, &places);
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
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        let seen = seen.entry(home.clone()).or_default();
        seen.retain(|id, _| seats.contains(id));
        due(
            &sessions,
            &places,
            |place| ledger.coordinator_turn_budget(place),
            seen,
        )
    };
    for d in due {
        let (place, seat, turn) = match d {
            Due::Past(seat, turn, budget) => {
                show(&home, &seat, Some(Turnover::Past { turn, budget }));
                continue;
            }
            Due::Ask(place, seat, turn) => (place, seat, turn),
        };
        // Marked before the thread starts, so the next pass does not start a second one.
        let asked = crate::queue::now_ms();
        show(&home, &seat, Some(Turnover::Asking { turn, asked }));
        let registry = registry.clone();
        let spawned = std::thread::Builder::new()
            .name("turnover".into())
            .spawn(move || {
                if let Err(e) = run(&registry, &place, How::Budget, WAIT) {
                    eprintln!("coordinator turnover for {}: {e}", place.display());
                }
            });
        if let Err(e) = spawned {
            eprintln!("coordinator turnover: no thread ({e})");
            show(&home, &seat, None);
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

/// One turnover of `place`'s coordinator. `Ok(Some)`: a fresh session took over. `Ok(None)`: a card waits (a failed
/// check or start), or Keep took one away. The old session ends only once its successor runs. Whatever goes wrong, no
/// asked or held state is left behind: the card the user answered comes back, or none.
pub(crate) fn run(
    registry: &Mutex<crate::sessions::Sessions>,
    place: &Path,
    how: How,
    wait: std::time::Duration,
) -> Result<Option<Opened>, String> {
    run_at(
        registry,
        place,
        how,
        wait,
        &std::cell::Cell::new(Reached::Nothing),
    )
}

/// `run`, keeping how far it got in `reached`.
fn run_at(
    registry: &Mutex<crate::sessions::Sessions>,
    place: &Path,
    how: How,
    wait: std::time::Duration,
    reached: &std::cell::Cell<Reached>,
) -> Result<Option<Opened>, String> {
    let (home, seat) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        let seat = sessions
            .coordinator_key(place)
            .and_then(|k| sessions.seat_of(&k));
        (sessions.home().to_path_buf(), seat)
    };
    let prior = seat.as_deref().and_then(|s| shown(&home, s));
    let out = turn_over(registry, &home, place, how, wait, reached);
    if let Some(seat) = &seat
        && matches!(
            shown(&home, seat),
            Some(Turnover::Asking { .. } | Turnover::Held { .. })
        )
    {
        let back = prior.filter(|t| {
            matches!(
                t,
                Turnover::Failed { .. } | Turnover::StartFailed { .. } | Turnover::Past { .. }
            )
        });
        show(&home, seat, back);
    }
    out
}

/// The ask for the handoff note; a place with project notes is pointed at them rather than having them copied.
fn ask_prompt(home: &Path, place: &Path, how: How) -> String {
    match crate::project_notes::paths_line(home, place, false) {
        Some(notes) => {
            format!(
                "{} {notes} Point to them in the handoff note rather than copying them.",
                ask(how)
            )
        }
        None => ask(how).to_string(),
    }
}

/// Whether this handover starts the place's project notes (its first, never small work: once the fresh session
/// started), and the lines after the note in the fresh session's first prompt: the turn budget and the notes' paths.
fn takeover_lines(home: &Path, place: &Path, budget: Option<u32>) -> (bool, String) {
    let starting = crate::project_notes::will_start(home, place);
    let line = |l: Option<String>| l.map(|l| format!(" {l}")).unwrap_or_default();
    let text =
        line(budget_line(budget)) + &line(crate::project_notes::paths_line(home, place, starting));
    (starting, text)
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
    reached: &std::cell::Cell<Reached>,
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
            .seat_of(&key)
            .ok_or_else(|| format!("{project} has no open session"))?;
        let row = sessions.session_of(&old)?;
        let turn = sessions.queue.attention(&old).completion_seq;
        (row, turn, shown(home, &old))
    };
    let budget = crate::ledger::Ledger::open(home).coordinator_turn_budget(place);
    if how == How::Keep {
        if !matches!(
            prior,
            Some(Turnover::StartFailed { .. } | Turnover::Past { .. })
        ) {
            return Err("there is no turnover card to answer".into());
        }
        // Its limit becomes its turns now plus one budget, however far past it is.
        with(home, |d| {
            let kept = d.kept.entry(old.id.clone()).or_default();
            *kept = (*kept + u64::from(budget.unwrap_or(0))).max(turn);
        });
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
        sessions.seat_of(&key).as_deref() == Some(old.id.as_str())
    };
    if matches!(how, How::Budget | How::Context | How::Now | How::Finish) {
        let prompt = match how {
            How::Finish => finish_prompt(&check(&note, asked, &open_tasks(home, place)?)),
            _ => ask_prompt(home, place, how),
        };
        show(home, &old.id, Some(Turnover::Asking { turn, asked }));
        reached.set(Reached::Asked);
        lock()?.prompt_as_user(&old.id, prompt)?;
        let until = std::time::Instant::now() + wait;
        loop {
            {
                let sessions = lock()?;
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
    let held = match unheld(registry, home, &key, &old.id, turn, asked, || {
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
    let (starting, budget_text) = takeover_lines(home, place, budget);
    let carried = open_tasks(home, place)?.len();
    let started = match old.teammate.clone() {
        Some(bot) => bot_seat(
            registry,
            &old,
            &bot,
            how,
            &takeover(true, &budget_text, &checked, &text, anyway),
            wait,
        ),
        None => named_session(
            registry,
            home,
            &start,
            &old,
            how,
            &takeover(false, &budget_text, &checked, &text, anyway),
        ),
    };
    let opened = match started {
        Ok(opened) => opened,
        // No fresh session: the old one keeps coordinating, and nothing is asked again until the user picks.
        Err(e) if still(&*lock()?) => {
            start_failed(e);
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    reached.set(Reached::Started);
    // A coordinator the user named is a session id: the role, its tasks and its workers move to the new session
    // before the old one ends, so its close leaves no "coordinator gone" behind.
    if key == old.id {
        let new = opened.session.id.clone();
        let ledger = crate::ledger::Ledger::open(home);
        ledger.set_rule(place, |p| {
            p.coordinator = Some(new.clone());
            p.coordinator_gone = None;
            Ok(())
        })?;
        ledger.rekey(place, &new)?;
        lock()?.hand_workers(&old.id, &new);
        crate::events::tasks(place);
        end_when_idle(registry, &old.id, wait)?;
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

/// Runs `go` until no memory-pressure hold refuses it, showing the hold on `old` meanwhile. `Ok(true)`: it was held
/// at least once. Ends early, with an error, when `old` is no longer the coordinator's seat or the core stops.
fn unheld(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    key: &str,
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
                if sessions.stopped() || sessions.seat_of(key).as_deref() != Some(old) {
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
    old: &str,
    wait: std::time::Duration,
) -> Result<(), String> {
    let until = std::time::Instant::now() + wait;
    loop {
        {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?;
            let ended = sessions
                .session_of(old)
                .is_ok_and(|s| s.state != crate::api::SessionState::Running);
            if ended || sessions.seat_idle(old) || std::time::Instant::now() >= until {
                return sessions.end_seat(old);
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
    how: How,
    section: &str,
    wait: std::time::Duration,
) -> Result<Opened, String> {
    end_when_idle(registry, &old.id, wait)?;
    open_seat(
        registry,
        bot,
        None,
        old.level,
        Opener::Fresh(old.parent.clone(), Some((section, how))),
    )
}

/// A session the user named: a new one through the window's own Start (`start_like_window`: a plugin's check, the
/// memory hold, then the start) in the permission mode `old` ran with, and `section` as its first prompt. A row that
/// failed, or a first prompt that did not go, closes the new session again.
fn named_session(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    start: &crate::api::StartSession,
    old: &crate::api::Session,
    how: How,
    section: &str,
) -> Result<Opened, String> {
    let session = match crate::http::start_like_window(
        registry,
        home,
        start,
        old.ran_mode.clone(),
        how.admission(),
    )? {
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
    if old.kind == AgentKind::Acp {
        sessions.seat_wants(&session.id, old.model.clone(), old.effort.clone());
    }
    if let Err(e) = sessions.prompt_as_user(&session.id, section.to_string()) {
        return gone(
            &mut sessions,
            format!("the fresh session did not take its first prompt: {e}"),
        );
    }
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
