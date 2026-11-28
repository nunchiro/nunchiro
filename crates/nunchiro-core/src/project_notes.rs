//! Project notes: three plain Markdown files in the project (`.nunchiro/notes/`), so the user can read, edit and commit
//! them. Decisions (date, the decision, where it came from), Roadmap (milestones and their judge status) and Progress
//! (one line per handover and judge pass). The core creates them on signals only (the first handover of a place), never
//! for small work, and says so with one Undo line. Writers: the core appends progress; a decision comes only from the
//! user's own words or the user's card (the core records the source, an agent never names it); an agent's roadmap goes
//! to the user on a card. "Design it with me first" (fixed phrases, no model) holds every seat start of the place until
//! the user approves a direction or says "just do it".
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The notes folder, in the project.
pub const DIR: &str = ".nunchiro/notes";
pub const DECISIONS: &str = "decisions.md";
pub const ROADMAP: &str = "roadmap.md";
pub const PROGRESS: &str = "progress.md";
const FILES: [&str; 3] = [DECISIONS, ROADMAP, PROGRESS];
/// The core's own state, in its home: what it last wrote in each place's notes (so Undo deletes only its own text)
/// and the places in design-first mode.
const STATE: &str = "project-notes.json";
/// The longest decision, roadmap or progress line, in characters.
const LINE_MAX: usize = 300;
/// The longest roadmap an agent proposes.
const ROADMAP_MAX: usize = 4000;
/// A design question's options, at most.
const OPTIONS_MAX: usize = 4;

/// The refusal of a seat start while a place designs first.
pub const DESIGN_HOLD: &str = "design first: the user has not approved a direction for this project yet, so no session starts; ask your questions one at a time (`nunchiro task design-ask`), then wait for the user's approval";

pub(crate) fn dir(place: &Path) -> PathBuf {
    place.join(DIR)
}
/// The notes exist: the decisions file is there, a plain file.
pub fn exists(place: &Path) -> bool {
    fs::symlink_metadata(dir(place).join(DECISIONS)).is_ok_and(|m| m.is_file())
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    /// By place, by file: the sha256 of the bytes the core last wrote.
    #[serde(default)]
    written: BTreeMap<PathBuf, BTreeMap<String, String>>,
    /// By place: the session that heard "design it with me first".
    #[serde(default)]
    design: BTreeMap<PathBuf, String>,
}
/// Each core home's state, read from its file once; the core is its only writer.
static CACHE: Mutex<BTreeMap<PathBuf, State>> = Mutex::new(BTreeMap::new());
fn cached<T>(home: &Path, write: bool, f: impl FnOnce(&mut State) -> T) -> T {
    let mut all = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let path = home.join(STATE);
    let s = all.entry(home.to_path_buf()).or_insert_with(|| {
        crate::store::read_regular(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    });
    let out = f(s);
    if write
        && let Ok(bytes) = serde_json::to_vec(&*s)
        && let Err(e) = crate::store::atomic_write(&path, &bytes)
    {
        eprintln!("project notes: {STATE} not written: {e}");
    }
    out
}
fn state<T>(home: &Path, f: impl FnOnce(&mut State) -> T) -> T {
    cached(home, true, f)
}
fn peek<T>(home: &Path, f: impl FnOnce(&State) -> T) -> T {
    cached(home, false, |s| f(s))
}
/// A core restart, for tests: this home's state leaves memory.
#[cfg(test)]
pub(crate) fn forget(home: &Path) {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).remove(home);
}
fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Local date and time of `ms`: ("2026-11-29", "05:58").
fn stamp(ms: u64) -> (String, String) {
    let t = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live locals; localtime_r writes only `tm`.
    unsafe { libc::localtime_r(&t, &mut tm) };
    (
        format!(
            "{:04}-{:02}-{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday
        ),
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min),
    )
}
/// One line of text: no line breaks or control characters, no " · " of its own beyond what the caller puts, capped.
fn line(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(LINE_MAX).collect()
}

/// A notes file, refused when it (or the folder) is a link: the core writes only real files in the project.
fn file(place: &Path, name: &str) -> Result<PathBuf, String> {
    let d = dir(place);
    for p in [place.join(".nunchiro"), d.clone(), d.join(name)] {
        if fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "{} is a link; project notes are written only to real files",
                p.display()
            ));
        }
    }
    Ok(d.join(name))
}
fn read(place: &Path, name: &str) -> String {
    file(place, name)
        .ok()
        .and_then(|p| crate::store::read_regular(&p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}
/// Writes `text` as the whole file and records it as the core's own.
fn write(home: &Path, place: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = file(place, name)?;
    fs::create_dir_all(dir(place)).map_err(|e| format!("{}: {e}", dir(place).display()))?;
    crate::store::atomic_write(&path, text.as_bytes())?;
    state(home, |s| {
        s.written
            .entry(place.to_path_buf())
            .or_default()
            .insert(name.to_string(), sha(text.as_bytes()));
    });
    Ok(())
}
fn append(home: &Path, place: &Path, name: &str, row: &str) -> Result<(), String> {
    let mut text = read(place, name);
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(row);
    text.push('\n');
    write(home, place, name, &text)
}

/// Starts the notes of `place` when it has none (`why`: "at the first handover"). `Ok(true)`: made now.
pub(crate) fn start(home: &Path, place: &Path, why: &str) -> Result<bool, String> {
    if FILES.iter().any(|f| dir(place).join(f).exists()) {
        return Ok(false);
    }
    let (date, _) = stamp(crate::queue::now_ms());
    write(
        home,
        place,
        DECISIONS,
        "# Decisions\n\nWritten when you decide: the date, the decision, and where you decided it.\n\n",
    )?;
    write(
        home,
        place,
        ROADMAP,
        "# Roadmap\n\nMilestones and their judge, one a line: `1. Title · status`.\n\n",
    )?;
    write(
        home,
        place,
        PROGRESS,
        &format!(
            "<!-- started {date} {why} -->\n# Progress log\n\nOne line per handover and judge pass.\n\n"
        ),
    )?;
    crate::events::tasks(place);
    Ok(true)
}

/// The Undo of `start`: the three files go, when they hold only what the core wrote. Edited ones stay.
pub(crate) fn undo(home: &Path, place: &Path) -> Result<(), String> {
    let mine = peek(home, |s| s.written.get(place).cloned().unwrap_or_default());
    for name in FILES {
        let now = file(place, name)
            .ok()
            .and_then(|p| crate::store::read_regular(&p).ok());
        if let Some(bytes) = now
            && mine.get(name) != Some(&sha(&bytes))
        {
            return Err(format!(
                "{name} changed since Nunchiro wrote it, so the project notes were kept; delete {DIR} by hand"
            ));
        }
    }
    for name in FILES {
        if let Ok(p) = file(place, name) {
            let _ = fs::remove_file(p);
        }
    }
    let _ = fs::remove_dir(dir(place));
    let _ = fs::remove_dir(place.join(".nunchiro"));
    state(home, |s| s.written.remove(place));
    crate::events::tasks(place);
    Ok(())
}

/// A progress line (`who`: "coordinator", "core"), when the place has notes.
pub(crate) fn progress(home: &Path, place: &Path, text: &str, who: &str) {
    if !exists(place) {
        return;
    }
    let (date, time) = stamp(crate::queue::now_ms());
    let row = format!("- {date} {time} · {} · {}", line(text), line(who));
    if let Err(e) = append(home, place, PROGRESS, &row) {
        eprintln!("project notes: progress not written: {e}");
    }
    crate::events::tasks(place);
}
/// The handovers the progress log counts so far.
pub(crate) fn handovers(place: &Path) -> usize {
    read(place, PROGRESS)
        .lines()
        .filter(|l| l.contains(" · Handover "))
        .count()
}

/// A decision with the source the core worked out ("you, in <session>" or "your card"), when the place has notes.
pub(crate) fn decide(home: &Path, place: &Path, text: &str, source: &str) -> Result<(), String> {
    let text = line(text);
    if text.is_empty() {
        return Err("a decision needs its words".into());
    }
    if !exists(place) {
        return Err(format!(
            "this project has no notes yet ({DIR} starts at its first handover)"
        ));
    }
    let (date, _) = stamp(crate::queue::now_ms());
    append(
        home,
        place,
        DECISIONS,
        &format!("- {date} · {text} · {}", line(source)),
    )?;
    crate::events::tasks(place);
    Ok(())
}

/// The user's yes on a roadmap card: the roadmap's milestones, one `N. Title · status` a line.
pub(crate) fn set_roadmap(home: &Path, place: &Path, text: &str) -> Result<(), String> {
    let rows: Vec<String> = text.lines().map(line).filter(|l| !l.is_empty()).collect();
    write(
        home,
        place,
        ROADMAP,
        &format!(
            "# Roadmap\n\nMilestones and their judge, one a line: `1. Title · status`.\n\n{}\n",
            rows.join("\n")
        ),
    )?;
    crate::events::tasks(place);
    Ok(())
}

/// What the window shows of a place's notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct View {
    pub place: PathBuf,
    /// "started 2026-11-29 at the first handover".
    pub started: String,
    /// When a file last changed (ms).
    pub updated: u64,
    pub decisions: Vec<Decision>,
    pub roadmap: Vec<Milestone>,
    /// Newest first.
    pub progress: Vec<Progress>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Decision {
    pub date: String,
    pub text: String,
    pub source: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Milestone {
    pub n: String,
    pub title: String,
    pub status: String,
    /// `done` (its judge passed), `run` (under way) or `idle` (not started).
    pub state: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Progress {
    pub at: String,
    pub text: String,
    pub who: String,
}

/// The notes of `place` as the window shows them; `None` without notes.
pub fn view(place: &Path) -> Option<View> {
    if !exists(place) {
        return None;
    }
    let updated = FILES
        .iter()
        .filter_map(|f| fs::metadata(dir(place).join(f)).ok()?.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .max()
        .unwrap_or(0);
    let progress_text = read(place, PROGRESS);
    let started = progress_text
        .lines()
        .find_map(|l| {
            l.strip_prefix("<!-- ")?
                .strip_suffix(" -->")
                .map(str::to_string)
        })
        .unwrap_or_default();
    fn item(l: &str) -> Option<Vec<&str>> {
        l.strip_prefix("- ").map(|r| r.split(" · ").collect())
    }
    let decisions = read(place, DECISIONS)
        .lines()
        .filter_map(item)
        .filter(|p| p.len() >= 2)
        .map(|p| Decision {
            date: p[0].to_string(),
            text: p[1..p.len().max(2) - usize::from(p.len() > 2)].join(" · "),
            source: if p.len() > 2 {
                p[p.len() - 1].to_string()
            } else {
                String::new()
            },
        })
        .collect();
    let roadmap = read(place, ROADMAP)
        .lines()
        .filter_map(|l| {
            let (n, rest) = l.split_once(". ")?;
            n.chars().all(|c| c.is_ascii_digit()).then_some(())?;
            let (title, status) = rest.split_once(" · ").unwrap_or((rest, ""));
            let low = status.to_lowercase();
            let state = if low.starts_with("judge passed") || low == "done" {
                "done"
            } else if low.is_empty() || low == "not started" {
                "idle"
            } else {
                "run"
            };
            Some(Milestone {
                n: n.to_string(),
                title: title.to_string(),
                status: status.to_string(),
                state: state.into(),
            })
        })
        .collect();
    let mut progress: Vec<Progress> = progress_text
        .lines()
        .filter_map(item)
        .filter(|p| p.len() >= 2)
        .map(|p| Progress {
            at: p[0].to_string(),
            text: p[1..p.len().max(2) - usize::from(p.len() > 2)].join(" · "),
            who: if p.len() > 2 {
                p[p.len() - 1].to_string()
            } else {
                String::new()
            },
        })
        .collect();
    progress.reverse();
    Some(View {
        place: place.to_path_buf(),
        started,
        updated,
        decisions,
        roadmap,
        progress,
    })
}

/// The paths a coordinator reads, for its brief and its handoff (never the content).
pub(crate) fn paths_line(place: &Path) -> Option<String> {
    exists(place).then(|| {
        format!(
            "Project notes: {DIR}/{DECISIONS} (the user's decisions), {DIR}/{ROADMAP} and {DIR}/{PROGRESS}. Read them; add a decision only with `nunchiro task decide`."
        )
    })
}

// ---- design first ----------------------------------------------------------------------------------------------

/// The fixed phrases that ask for the design first (lower case, whitespace folded). No model reads the message.
const DESIGN_PHRASES: [&str; 6] = [
    "design it with me first",
    "design this with me first",
    "design it with me before",
    "let's design it first",
    "lets design it first",
    "design first",
];
/// Whether the user's words ask to design first.
pub fn asks_design(text: &str) -> bool {
    let low = text
        .to_lowercase()
        .replace(['’', '\''], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    DESIGN_PHRASES.iter().any(|p| low.contains(p))
}
/// The session that asked to design first in `place`, while it holds.
pub(crate) fn design_of(home: &Path, place: &Path) -> Option<String> {
    peek(home, |s| s.design.get(place).cloned())
}
/// Whether session `id` shows the design-first line.
pub(crate) fn design_shown(home: &Path, id: &str) -> bool {
    peek(home, |s| s.design.values().any(|v| v == id))
}
pub(crate) fn set_design(home: &Path, place: &Path, session: Option<&str>) {
    state(home, |s| match session {
        Some(id) => s.design.insert(place.to_path_buf(), id.to_string()),
        None => s.design.remove(place),
    });
    crate::events::tasks(place);
}
/// A seat start in `project` while its place designs first is refused (the user's own starts are not seats).
pub(crate) fn hold_start(home: &Path, project: &Path) -> Result<(), String> {
    let place = fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    match design_of(home, &place) {
        Some(_) => Err(DESIGN_HOLD.into()),
        None => Ok(()),
    }
}

/// What the user typed in the window's composer, by session, newest last (in memory only): a decision's source.
static HEARD: Mutex<BTreeMap<String, std::collections::VecDeque<String>>> =
    Mutex::new(BTreeMap::new());
const HEARD_KEPT: usize = 50;
/// Whether the user typed `quote` (whole, case and spacing aside) to session `id` in the window.
pub(crate) fn user_said(id: &str, quote: &str) -> bool {
    let quote = line(quote).to_lowercase();
    HEARD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .is_some_and(|said| said.iter().any(|s| s.contains(&quote)))
}

/// The user's message to a session from the window's composer: kept as the user's words, and a coordinator told
/// "design it with me first" turns its place's design-first mode on.
pub(crate) fn heard(sessions: &crate::sessions::Sessions, id: &str, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    {
        let mut all = HEARD.lock().unwrap_or_else(|e| e.into_inner());
        let said = all.entry(id.to_string()).or_default();
        said.push_back(line(text).to_lowercase());
        while said.len() > HEARD_KEPT {
            said.pop_front();
        }
    }
    if !asks_design(text) {
        return;
    }
    let Ok(place) = sessions.session_place(id) else {
        return;
    };
    let coordinates = sessions
        .coordinator_key(&place)
        .and_then(|k| sessions.seat_of(&k))
        .as_deref()
        == Some(id);
    if coordinates {
        set_design(sessions.home(), &place, Some(id));
    }
}

// ---- the operations ----------------------------------------------------------------------------------------------

/// `nunchiro task decide|roadmap|design-ask|direction|just-do-it` and the window's notes ops.
/// `decide "<decision>" --who "<the user's words>"`: the coordinator records a decision; the words must be in a
/// message the user sent to it, and the source is the core's ("you, in <its name>"). `roadmap "<lines>"`: a card for
/// the user. `design-ask "<question>" --accept "<option>"...`: one question on a card at a time. `direction` and
/// `just-do-it`: the user's alone, they end design-first mode.
pub(crate) fn op(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    who: &crate::ledger::Who,
    operation: &str,
    text: &str,
    quote: Option<&str>,
    options: &[String],
) -> crate::api::Response {
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    let place = who.place.clone().ok_or("name the project with --project")?;
    let coordinator = || -> Result<String, String> {
        let session = who
            .session
            .clone()
            .ok_or("only the place's coordinator session does this")?;
        let sessions = lock()?;
        let seat = sessions
            .coordinator_key(&place)
            .and_then(|k| sessions.seat_of(&k));
        if seat.as_deref() != Some(session.as_str()) {
            return Err("only the place's coordinator session does this".into());
        }
        Ok(session)
    };
    let done = |text: String| Ok(crate::api::Reply::Text { text });
    match operation {
        "decide" => {
            // The user's own shell: the user is the source.
            let Some(_) = &who.session else {
                decide(home, &place, text, "you")?;
                return done("decision recorded".into());
            };
            let session = coordinator()?;
            let quote = line(quote.unwrap_or_default());
            if quote.chars().count() < 3 {
                return Err(
                    "a decision cites the user's words with --who \"<the user's words, exactly>\""
                        .into(),
                );
            }
            let label = lock()?.session_of(&session)?.label;
            if !user_said(&session, &quote) {
                return Err("those words are not in a message the user sent you; a decision needs the user's own words (or the user's card)".into());
            }
            decide(home, &place, text, &format!("you, in {label}"))?;
            done("decision recorded".into())
        }
        "roadmap" => {
            let rows: Vec<String> = text.lines().map(line).filter(|l| !l.is_empty()).collect();
            if rows.is_empty() || text.len() > ROADMAP_MAX {
                return Err(format!(
                    "a roadmap is one milestone a line, at most {ROADMAP_MAX} characters"
                ));
            }
            let Some(_) = &who.session else {
                set_roadmap(home, &place, &rows.join("\n"))?;
                return done("roadmap written".into());
            };
            let session = coordinator()?;
            lock()?.queue.ask_owner(
                &session,
                crate::queue::OwnerAsk::Roadmap {
                    place: place.clone(),
                    text: rows.join("\n"),
                },
            )?;
            done("the roadmap waits for the user's yes on a card".into())
        }
        "design-ask" => {
            let session = coordinator()?;
            if design_of(home, &place).is_none() {
                return Err("the user did not ask to design first; act on the work".into());
            }
            let question = line(text);
            if question.is_empty() || options.is_empty() || options.len() > OPTIONS_MAX {
                return Err(format!(
                    "a design question has its words and 1 to {OPTIONS_MAX} options (--accept)"
                ));
            }
            let mut sessions = lock()?;
            if sessions.queue.owner_items().iter().any(|i| {
                matches!(&i.owner, Some(crate::queue::OwnerAsk::Design { place: p, .. }) if *p == place)
            }) {
                return Err("one question at a time: the user has not answered the last one yet".into());
            }
            sessions.queue.ask_owner(
                &session,
                crate::queue::OwnerAsk::Design {
                    place: place.clone(),
                    question,
                    options: options.iter().map(|o| line(o)).collect(),
                },
            )?;
            done("asked; the answer comes to you, and goes to the project's decisions".into())
        }
        op @ ("direction" | "just-do-it") => {
            if who.session.is_some() {
                return Err(crate::ledger::RULES_USER_ONLY.into());
            }
            end_design(registry, home, &place, op == "direction")?;
            done(
                if op == "direction" {
                    "direction approved"
                } else {
                    "design first is off"
                }
                .into(),
            )
        }
        _ => Err("not a notes request".into()),
    }
}

/// The user approves the direction (a decision is written) or says "just do it": seats may start again, and the
/// coordinator hears it.
pub(crate) fn end_design(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    place: &Path,
    approved: bool,
) -> Result<(), String> {
    let Some(session) = design_of(home, place) else {
        return Err("this project is not designing first".into());
    };
    set_design(home, place, None);
    if approved && exists(place) {
        decide(home, place, "Direction approved", "you")?;
    }
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    let body = if approved {
        "The user approved the direction: you may start sessions and act on it."
    } else {
        "The user said just do it: design first is off, act on the work."
    };
    if let Err(e) = sessions.prompt_as_user(&session, body.into()) {
        eprintln!("design first: the coordinator was not told: {e}");
    }
    Ok(())
}

/// The window's notes requests (team frame `notes_*`).
pub(crate) fn window(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    op: &str,
    project: &Path,
    session: Option<&str>,
) -> Result<crate::api::Reply, String> {
    let place = fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
    match op {
        "undo" => undo(home, &place).map(|_| crate::api::Reply::Ack),
        "approve" | "just-do-it" => {
            // Only from the session that heard it, so a stale window cannot end another place's mode.
            if session.is_some() && design_of(home, &place).as_deref() != session {
                return Err("this session is not designing first".into());
            }
            end_design(registry, home, &place, op == "approve").map(|_| crate::api::Reply::Ack)
        }
        _ => Err("not a notes request".into()),
    }
}
