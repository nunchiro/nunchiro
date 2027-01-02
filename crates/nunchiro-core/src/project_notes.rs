//! Project notes: three plain Markdown files in the project (`.nunchiro/notes/`), so the user can read, edit and commit
//! them. Decisions (date, the decision, where it came from), Roadmap (milestones and their test command) and Progress
//! (one line per handover and passed test command). The truth is the core's own record in its home (`project-notes/`, one
//! append-only file per place): every line the core writes, with its source and the user's quoted words. The files are
//! an export; a line in them the record does not hold shows as edited in the file, never as the user's. The core
//! creates them on signals only (the first handover of a place, or "design it with me first"), never for small work,
//! and says so with one Undo line. Writers: the core appends progress; a decision comes only from the user's own words
//! or the user's card (the core records the source, an agent never names it); an agent's roadmap goes to the user on a
//! card. "Design it with me first" (fixed phrases, no model) holds every seat start of the place until the user
//! approves a direction or says "just do it".
use crate::ledger::road::{self, legacy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[cfg(test)]
mod tests;

/// The notes folder, in the project.
pub const DIR: &str = ".nunchiro/notes";
pub const DECISIONS: &str = "decisions.md";
pub const ROADMAP: &str = "roadmap.md";
pub const PROGRESS: &str = "progress.md";
const FILES: [&str; 3] = [DECISIONS, ROADMAP, PROGRESS];
const CORE_NOTES: [&str; 2] = [DECISIONS, PROGRESS];
/// The core's own state, in its home: the places in design-first mode, and those whose notes the user turned off.
const STATE: &str = "project-notes.json";
/// The record of each place's notes, in the core's home: one JSON line per line the core wrote.
const RECORD: &str = "project-notes";
/// The longest decision, roadmap or progress line, in characters.
const LINE_MAX: usize = 300;
/// The largest notes file the core reads or adds to; a larger one is left alone.
const FILE_MAX: u64 = 256 * 1024;
/// The longest roadmap an agent proposes.
const ROADMAP_MAX: usize = 4000;
/// A design question's options, at most.
const OPTIONS_MAX: usize = 4;
/// A quote shorter than the user's whole message has at least this many whole words.
const QUOTE_WORDS: usize = 6;

/// The refusal of a seat start while a place designs first.
pub const DESIGN_HOLD: &str = "design first: the user has not approved a direction for this project yet, so no session starts; ask your questions one at a time (`nunchiro task design-ask`), then wait for the user's approval";

pub(crate) fn dir(place: &Path) -> PathBuf {
    place.join(DIR)
}
/// The notes exist: the decisions file is there, a plain file.
pub fn exists(place: &Path) -> bool {
    fs::symlink_metadata(dir(place).join(DECISIONS)).is_ok_and(|m| m.is_file())
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    /// The places designing first (by place, so a turnover, close or rename of the coordinator keeps it).
    #[serde(default)]
    design: BTreeSet<PathBuf>,
    /// The places whose notes the user undid: no handover starts them again until the user turns them on.
    #[serde(default)]
    off: BTreeSet<PathBuf>,
    /// An accepted design request is binding for this run even when the write failed.
    #[serde(skip)]
    unsaved: bool,
}
/// Each core home's state, read from its file once; the core is its only writer.
static CACHE: Mutex<BTreeMap<PathBuf, State>> = Mutex::new(BTreeMap::new());
fn read_state(home: &Path) -> Result<State, String> {
    match crate::store::read_regular(&home.join(STATE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{STATE}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{STATE}: {e}")),
    }
}
/// Only an explicit owner action can reset unreadable settings. Link the old file
/// under its new name before replacing it so even a crash cannot open a gap.
fn recover(home: &Path, hold: Option<&Path>) -> Result<(), String> {
    let mut all = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if all.contains_key(home) || read_state(home).is_ok() {
        return Ok(());
    }
    let path = home.join(STATE);
    let aside = home.join(format!("{STATE}.{}.aside", crate::store::new_id()?));
    let mut fresh = State::default();
    // Approval still has to record the decision before this project's hold goes.
    if let Some(place) = hold {
        fresh.design.insert(place.to_path_buf());
    }
    let bytes = serde_json::to_vec(&fresh).map_err(|e| format!("{STATE}: {e}"))?;
    fs::hard_link(&path, aside).map_err(|e| format!("{STATE}: {e}"))?;
    crate::store::atomic_write(&path, &bytes).map_err(|e| format!("{STATE}: {e}"))?;
    all.insert(home.to_path_buf(), fresh);
    Ok(())
}
fn cached<T>(home: &Path, f: impl FnOnce(&mut State) -> Result<T, String>) -> Result<T, String> {
    use std::collections::btree_map::Entry;
    let mut all = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let s = match all.entry(home.to_path_buf()) {
        Entry::Occupied(entry) => entry.into_mut(),
        Entry::Vacant(entry) => entry.insert(read_state(home)?),
    };
    f(s)
}
fn save_state(home: &Path, old: &State, next: &State) -> Result<(), String> {
    let bytes = serde_json::to_vec(next).map_err(|e| format!("{STATE}: {e}"))?;
    let path = home.join(STATE);
    if let Err(e) = crate::store::atomic_write(&path, &bytes) {
        // The directory sync can fail after rename. Restore the old hold under
        // the same lock, checking the file even when that sync also fails.
        if crate::store::read_regular(&path).is_ok_and(|saved| saved == bytes) {
            let old = serde_json::to_vec(old).map_err(|e| format!("{STATE}: {e}"))?;
            if let Err(restore) = crate::store::atomic_write(&path, &old)
                && !crate::store::read_regular(&path).is_ok_and(|saved| saved == old)
            {
                return Err(format!(
                    "could not save {STATE} ({e}) or restore it ({restore})"
                ));
            }
        }
        return Err(format!("could not save {STATE}: {e}"));
    }
    Ok(())
}
fn state(home: &Path, change: impl FnOnce(&mut State) -> bool) -> Result<(), String> {
    cached(home, |s| {
        let mut next = s.clone();
        if !change(&mut next) && !s.unsaved {
            return Ok(());
        }
        let result = save_state(home, s, &next);
        if result.is_ok() || !next.design.is_subset(&s.design) {
            // A new hold is effective even when unsaved. Never publish a failed release.
            next.unsaved = result.is_err();
            *s = next;
        }
        result
    })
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

// ---- the record ----------------------------------------------------------------------------------------------------

/// One line (or whole file) the core wrote to a place's notes. A row with an empty `file` is an Undo: the rows before
/// it are of notes that are gone.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Row {
    #[serde(default)]
    file: String,
    #[serde(default)]
    at: u64,
    /// The decision or progress words; "started <date> <why>" for a start; the milestones for a roadmap.
    #[serde(default)]
    text: String,
    /// Who it came from ("you, in <session>", "your card", "you", "coordinator", "core").
    #[serde(default)]
    source: String,
    /// The user's words a decision quotes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quote: Option<String>,
    /// Exactly what was written: one line without its line break, or the whole file (`whole`).
    #[serde(default)]
    line: String,
    /// sha256 of `line`.
    #[serde(default)]
    hash: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    whole: bool,
    /// The user's own content (a decision, a roadmap the user said yes to): Undo never deletes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    user: bool,
    /// Written by the start that the Undo line offers to take back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    opening: bool,
}
fn record_path(home: &Path, place: &Path) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    home.join(RECORD).join(format!(
        "{}.jsonl",
        &sha(place.as_os_str().as_bytes())[..32]
    ))
}
/// The rows of the place's current notes (after its last Undo). No record yet is no rows.
fn record(home: &Path, place: &Path) -> Result<Vec<Row>, String> {
    let path = record_path(home, place);
    let bytes = match crate::store::read_regular(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("the project notes' record cannot be read: {e}")),
    };
    let rows: Vec<Row> = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let from = rows
        .iter()
        .rposition(|r| r.file.is_empty())
        .map_or(0, |i| i + 1);
    Ok(rows[from..].to_vec())
}
fn keep(home: &Path, place: &Path, mut row: Row) -> Result<(), String> {
    row.at = crate::queue::now_ms();
    row.hash = sha(row.line.as_bytes());
    let path = record_path(home, place);
    let dir = path.parent().unwrap_or(home);
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut json = serde_json::to_string(&row).map_err(|e| e.to_string())?;
    json.push('\n');
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .and_then(|mut f| f.write_all(json.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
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
/// One line of text: no line breaks or control characters, capped.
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
/// A notes file's bytes; `Ok(None)` when it is not there. A file that cannot be read, or is over the limit, is an error.
fn read_file(place: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    let path = file(place, name)?;
    let f = match crate::store::open_regular(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "{DIR}/{name} cannot be read ({e}), so Nunchiro left it alone"
            ));
        }
    };
    crate::store::read_capped(f, FILE_MAX)
        .map(Some)
        .map_err(|_| {
            format!(
                "{DIR}/{name} is over {} KiB, so Nunchiro left it alone and added nothing",
                FILE_MAX / 1024
            )
        })
}
/// A file's text for the view: what cannot be read shows as empty (nothing is written from it).
fn read(place: &Path, name: &str) -> String {
    read_file(place, name)
        .ok()
        .flatten()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}
/// Writes a whole file the core makes (the start, a roadmap the user said yes to), and records it.
fn write_whole(home: &Path, place: &Path, name: &str, row: Row) -> Result<(), String> {
    // A road may have disappeared since will_start skipped the legacy file.
    // Under the legacy guard, leave an existing roadmap out of the start's Undo.
    let opening_roadmap = row.opening && name == ROADMAP;
    if opening_roadmap && dir(place).join(name).symlink_metadata().is_ok() {
        return Ok(());
    }
    let path = file(place, name)?;
    fs::create_dir_all(dir(place)).map_err(|e| format!("{}: {e}", dir(place).display()))?;
    if opening_roadmap {
        // Also refuse replacement if a file appears after the check above.
        let mut created = false;
        crate::store::write_new(&path, row.line.as_bytes(), Some(&mut created))?;
    } else {
        crate::store::atomic_write(&path, row.line.as_bytes())?;
    }
    keep(
        home,
        place,
        Row {
            file: name.into(),
            whole: true,
            ..row
        },
    )
}
/// Adds one line at the end of a file (O_APPEND: the rest of the file is never written), and records it. A file that
/// cannot be read or is over the limit gets nothing.
fn append(home: &Path, place: &Path, name: &str, row: Row) -> Result<(), String> {
    let path = file(place, name)?;
    let now = read_file(place, name)?;
    let mut bytes = String::new();
    if now
        .as_ref()
        .is_some_and(|b| !b.is_empty() && !b.ends_with(b"\n"))
    {
        bytes.push('\n');
    }
    bytes.push_str(&row.line);
    bytes.push('\n');
    fs::OpenOptions::new()
        .append(true)
        .create(now.is_none())
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .and_then(|mut f| f.write_all(bytes.as_bytes()))
        .map_err(|e| format!("{DIR}/{name}: {e}"))?;
    keep(
        home,
        place,
        Row {
            file: name.into(),
            ..row
        },
    )
}

/// Files active for `place`: when the Board has a road (or its road cannot be read), `roadmap.md` is retired.
fn active_files(home: &Path, place: &Path) -> &'static [&'static str] {
    if road::has_road(home, place).unwrap_or(true) {
        &CORE_NOTES
    } else {
        &FILES
    }
}
/// Whether a start would make the notes of `place` now: none yet, and the user did not undo them.
pub(crate) fn will_start(home: &Path, place: &Path) -> bool {
    !active_files(home, place)
        .iter()
        .any(|f| dir(place).join(f).exists())
        && !is_off(home, place)
}
/// Starts the notes of `place` when it has none (`why`: "at the first handover"). `Ok(true)`: made now.
pub(crate) fn start(home: &Path, place: &Path, why: &str) -> Result<bool, String> {
    if !will_start(home, place) {
        return Ok(false);
    }
    let (date, _) = stamp(crate::queue::now_ms());
    let started = format!("started {date} {why}");
    for (name, text) in [
        (
            DECISIONS,
            "# Decisions\n\nWritten when you decide: the date, the decision, and where you decided it.\n\n".to_string(),
        ),
        (
            ROADMAP,
            "# Roadmap\n\nMilestones and their test command, one a line: `1. Title · status`.\n\n".to_string(),
        ),
        (
            PROGRESS,
            format!("<!-- {started} -->\n# Progress log\n\nOne line per handover and passed test command.\n\n"),
        ),
    ] {
        let _write = if name == ROADMAP {
            let Ok(guard) = legacy(home, place) else { continue };
            Some(guard)
        } else {
            None
        };
        write_whole(
            home,
            place,
            name,
            Row {
                text: started.clone(),
                line: text,
                opening: true,
                ..Row::default()
            },
        )?;
    }
    crate::events::tasks(place);
    Ok(true)
}

/// Whether the start's Undo is still offered: nothing was written to the notes since the start (and its own line).
pub(crate) fn undo_open(home: &Path, place: &Path) -> bool {
    record(home, place).is_ok_and(|rows| !rows.is_empty() && rows.iter().all(|r| r.opening))
}
/// The Undo of `start`: recorded opening files go while each still equals what the core wrote (its record's hashes),
/// and the place's notes stay off until the user turns them on. Unrecorded files (such as a leftover `roadmap.md`) are untouched.
pub(crate) fn undo(home: &Path, place: &Path) -> Result<(), String> {
    let guard = road::gate()?;
    let rows = record(home, place)?;
    if !undo_open(home, place) {
        return Err(format!(
            "the project notes were written to since they started, so Undo no longer deletes them; delete {DIR} by hand"
        ));
    }
    let recorded: Vec<&str> = FILES
        .iter()
        .copied()
        .filter(|name| rows.iter().any(|r| r.file == *name))
        .collect();
    for &name in &recorded {
        let mut want = String::new();
        for r in rows.iter().filter(|r| r.file == name) {
            if sha(r.line.as_bytes()) != r.hash {
                return Err(
                    "the project notes' record does not match itself, so the notes were kept"
                        .into(),
                );
            }
            if r.whole {
                want = r.line.clone();
            } else {
                want = format!("{want}{}\n", r.line);
            }
        }
        match read_file(place, name)? {
            Some(bytes) if bytes != want.as_bytes() => {
                return Err(format!(
                    "{name} changed since Nunchiro wrote it, so the project notes were kept; delete {DIR} by hand"
                ));
            }
            _ => {}
        }
    }
    recover(home, None)?;
    state(home, |s| s.off.insert(place.to_path_buf()))?;
    for &name in &recorded {
        if let Ok(p) = file(place, name) {
            let _ = fs::remove_file(p);
        }
    }
    drop(guard);
    let _ = fs::remove_dir(dir(place));
    let _ = fs::remove_dir(place.join(".nunchiro"));
    keep(home, place, Row::default())?;
    crate::events::tasks(place);
    Ok(())
}
/// The place's menu's "Turn on": the notes start again now.
pub(crate) fn turn_on(home: &Path, place: &Path) -> Result<(), String> {
    recover(home, None)?;
    state(home, |s| s.off.remove(place))?;
    start(home, place, "when you turned them on").map(|_| ())
}
/// Whether the user turned the notes of `place` off (its Undo).
pub(crate) fn is_off(home: &Path, place: &Path) -> bool {
    cached(home, |s| Ok(s.off.contains(place))).unwrap_or_default()
}

/// A progress line (`who`: "coordinator", "core"), when the place has notes. `opening`: the handover that started them.
pub(crate) fn progress(home: &Path, place: &Path, text: &str, who: &str, opening: bool) {
    if !exists(place) {
        return;
    }
    let (date, time) = stamp(crate::queue::now_ms());
    let (text, who) = (line(text), line(who));
    let row = Row {
        line: format!("- {date} {time} · {text} · {who}"),
        text,
        source: who,
        opening,
        ..Row::default()
    };
    if let Err(e) = append(home, place, PROGRESS, row) {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Notes,
            format_args!("project notes: progress not written: {e}"),
        );
    }
    crate::events::tasks(place);
}
/// The handovers the record counts so far.
pub(crate) fn handovers(home: &Path, place: &Path) -> usize {
    record(home, place)
        .unwrap_or_default()
        .iter()
        .filter(|r| r.file == PROGRESS && r.text.starts_with("Handover "))
        .count()
}

/// A decision with the source the core worked out ("you, in <session>", "your card" or "you"), when the place has
/// notes. `quote`: the user's own words it rests on, written into the line.
pub(crate) fn decide(
    home: &Path,
    place: &Path,
    text: &str,
    source: &str,
    quote: Option<&str>,
) -> Result<(), String> {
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
    let source = line(source);
    let quote = quote.map(line);
    let shown = match &quote {
        Some(q) => format!("{source}: \u{201c}{}\u{201d}", esc(q)),
        None => esc(&source),
    };
    append(
        home,
        place,
        DECISIONS,
        Row {
            line: format!("- {date} · {} · {shown}", esc(&text)),
            text,
            source,
            quote,
            user: true,
            ..Row::default()
        },
    )?;
    crate::events::tasks(place);
    Ok(())
}

/// The user's yes on a roadmap card: the roadmap's milestones, one `N. Title · status` a line.
pub(crate) fn set_roadmap(home: &Path, place: &Path, text: &str) -> Result<(), String> {
    let _guard = legacy(home, place)?;
    set_roadmap_hashed(home, place, text).map(|_| ())
}

fn set_roadmap_hashed(home: &Path, place: &Path, text: &str) -> Result<String, String> {
    // As every write: read first (an unreadable or oversized file gets nothing), and a file changed since the core last
    // wrote it is not written over.
    if let Some(now) = read_file(place, ROADMAP)? {
        let last = record(home, place)?
            .into_iter()
            .rev()
            .find(|r| r.file == ROADMAP && r.whole);
        if last.is_none_or(|r| r.hash != sha(&now)) {
            return Err(format!(
                "{DIR}/{ROADMAP} changed since Nunchiro wrote it, so the approved roadmap was not written over it; edit the file yourself, or ask the coordinator to propose it again"
            ));
        }
    }
    let rows: Vec<String> = text.lines().map(line).filter(|l| !l.is_empty()).collect();
    let content = format!(
        "# Roadmap\n\nMilestones and their test command, one a line: `1. Title · status`.\n\n{}\n",
        rows.join("\n")
    );
    let after_hash = sha(content.as_bytes());
    write_whole(
        home,
        place,
        ROADMAP,
        Row {
            line: content,
            text: rows.join("\n"),
            source: "your card".into(),
            user: true,
            ..Row::default()
        },
    )?;
    crate::events::tasks(place);
    Ok(after_hash)
}

/// Applies a coordinator roadmap immediately and returns `(previous_bytes_utf8, new_sha256)` computed directly from
/// the exact bytes written by `write_whole` for a 24h Undo Receipt.
pub(crate) fn apply_roadmap_receipt(
    home: &Path,
    place: &Path,
    text: &str,
) -> Result<(Option<String>, String), String> {
    let _guard = legacy(home, place)?;
    let before = read_file(place, ROADMAP)?.map(|b| String::from_utf8_lossy(&b).into_owned());
    let after_hash = set_roadmap_hashed(home, place, text)?;
    Ok((before, after_hash))
}

/// Restores `.nunchiro/notes/roadmap.md` to `before` if its current contents still match `after_hash`.
pub(crate) fn undo_roadmap(
    home: &Path,
    place: &Path,
    before: Option<&str>,
    after_hash: &str,
) -> Result<(), String> {
    let _guard = road::gate()?;
    let current = read_file(place, ROADMAP)?;
    if current.as_ref().is_none_or(|b| sha(b) != after_hash) {
        return Err(crate::queue::receipt::CHANGED_AFTER.into());
    }
    match before {
        Some(prev) => {
            write_whole(
                home,
                place,
                ROADMAP,
                Row {
                    line: prev.to_string(),
                    text: String::new(),
                    source: "undo".into(),
                    user: true,
                    ..Row::default()
                },
            )?;
        }
        None => {
            let path = file(place, ROADMAP)?;
            let _ = fs::remove_file(&path);
            let _ = keep(
                home,
                place,
                Row {
                    file: ROADMAP.into(),
                    whole: true,
                    source: "undo".into(),
                    user: true,
                    ..Row::default()
                },
            );
        }
    }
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
    /// True when the project's Board has a road (the old roadmap file is retired).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_road: bool,
}
/// Where a line of a file stands against the core's record: `core` (its own, unchanged), `changed` (a core line
/// whose words were changed in the file), `removed` (a core line no longer in the file; its words are the record's)
/// or `file` (written in the file, not through Nunchiro).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Decision {
    pub date: String,
    pub text: String,
    /// The record's source; empty for a `changed` or `file` line.
    pub source: String,
    /// The user's own words the decision rests on (the record's); `text` is the coordinator's summary of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    pub state: String,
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
    /// The record's writer; empty for a `changed` or `file` line.
    pub who: String,
    /// As `Decision::state`.
    pub state: String,
}

/// The ` · ` that separates a line's parts, kept out of the words written into one.
fn esc(s: &str) -> String {
    s.replace(" · ", " \\· ")
}
/// Every non-empty line of a file that is not the core's own start text, each with its record row and state
/// (`core`, `changed`, `file`), then the record's rows that are no longer in the file (`removed`). A line equal to a
/// row (by hash) is the core's; a line left over is `changed` when a row left over sits in the same place (after the
/// same unchanged core line), else `file`.
/// shortcut: a line removed and another written in its place reads as one changed line; good enough to keep the
/// user's source off every line the record does not hold.
fn lines_of<'a>(
    text: &str,
    rows: &'a [Row],
    header: &str,
) -> Vec<(Vec<String>, Option<&'a Row>, &'static str)> {
    let mut start: Vec<&str> = header.lines().filter(|l| !l.trim().is_empty()).collect();
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| match start.iter().position(|h| h == l) {
            Some(i) => {
                start.remove(i);
                false
            }
            None => true,
        })
        .collect();
    let rows: Vec<&Row> = rows.iter().filter(|r| !r.whole).collect();
    let mut used = vec![false; rows.len()];
    let mut hit: Vec<Option<usize>> = lines
        .iter()
        .map(|l| {
            let h = sha(l.as_bytes());
            let i = (0..rows.len()).find(|&i| !used[i] && rows[i].hash == h)?;
            used[i] = true;
            Some(i)
        })
        .collect();
    let mut changed = vec![false; lines.len()];
    // Where a row sits: after the nearest row before it that a line still matches exactly.
    let matched = used.clone();
    let slot_of_row = |i: usize| (0..i).rev().find(|&j| matched[j]);
    let mut after: Option<usize> = None;
    for (n, h) in hit.iter_mut().enumerate() {
        match *h {
            Some(i) => after = Some(i),
            None => {
                if let Some(i) = (0..rows.len()).find(|&i| !used[i] && slot_of_row(i) == after) {
                    changed[n] = true;
                    used[i] = true;
                    *h = Some(i);
                }
            }
        }
    }
    let parts = |l: &str| -> Vec<String> {
        match l.strip_prefix("- ") {
            Some(rest) => rest.split(" · ").map(|p| p.replace(" \\·", " ·")).collect(),
            None => vec![String::new(), l.trim().to_string()],
        }
    };
    let mut out: Vec<_> = lines
        .iter()
        .zip(hit)
        .zip(changed)
        .map(|((l, h), changed)| match h {
            Some(i) if !changed => (parts(l), Some(rows[i]), "core"),
            _ if changed => (parts(l), None, "changed"),
            _ => (parts(l), None, "file"),
        })
        .collect();
    out.extend(
        (0..rows.len())
            .filter(|&i| !used[i])
            .map(|i| (parts(&rows[i].line), Some(rows[i]), "removed")),
    );
    out
}
/// A file line's words: between its date and its last part (the source it names, which only the record gives).
fn words_of(parts: &[String]) -> String {
    match parts.len() {
        0 | 1 => String::new(),
        2 => parts[1].clone(),
        n => parts[1..n - 1].join(" · "),
    }
}

/// The notes of `place` as the window shows them; `None` without notes.
pub fn view(home: &Path, place: &Path) -> Option<View> {
    if !exists(place) {
        return None;
    }
    let rows = record(home, place).unwrap_or_default();
    let of = |name: &str| -> Vec<Row> {
        rows.iter()
            .filter(|r| r.file == name && !r.whole)
            .cloned()
            .collect()
    };
    // Keep the check and legacy file reads together across a concurrent Board edit.
    let access = legacy(home, place);
    let has_road = access.is_err();
    let files: &[&str] = if has_road { &CORE_NOTES } else { &FILES };
    let updated = files
        .iter()
        .filter_map(|f| fs::metadata(dir(place).join(f)).ok()?.modified().ok())
        .filter_map(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .max()
        .unwrap_or(0);
    let milestones = access.map(|_| read(place, ROADMAP)).unwrap_or_default();
    let started = rows
        .iter()
        .find(|r| r.whole && r.opening)
        .map(|r| r.text.clone())
        .unwrap_or_default();
    // The core's own start text of a file, which is no line of its own.
    let header = |name: &str| {
        rows.iter()
            .find(|r| r.file == name && r.whole && r.opening)
            .map(|r| r.line.clone())
            .unwrap_or_default()
    };
    let decided = of(DECISIONS);
    let decisions = lines_of(&read(place, DECISIONS), &decided, &header(DECISIONS))
        .into_iter()
        .map(|(parts, row, state)| Decision {
            date: parts[0].clone(),
            text: row.map_or_else(|| words_of(&parts), |r| r.text.clone()),
            source: row.map(|r| r.source.clone()).unwrap_or_default(),
            quote: row.and_then(|r| r.quote.clone()),
            state: state.into(),
        })
        .collect();
    let roadmap = milestones
        .lines()
        .filter_map(|l| {
            let (n, rest) = l.split_once(". ")?;
            (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(())?;
            let (title, status) = rest.split_once(" · ").unwrap_or((rest, ""));
            let low = status.to_lowercase();
            // "judge passed" is the word of the roadmaps from before.
            let state = if ["test command passed", "judge passed"]
                .iter()
                .any(|w| low.starts_with(w))
                || low == "done"
            {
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
    let logged = of(PROGRESS);
    let mut progress: Vec<Progress> = lines_of(&read(place, PROGRESS), &logged, &header(PROGRESS))
        .into_iter()
        .map(|(parts, row, state)| Progress {
            at: parts[0].clone(),
            text: row.map_or_else(|| words_of(&parts), |r| r.text.clone()),
            who: row.map(|r| r.source.clone()).unwrap_or_default(),
            state: state.into(),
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
        has_road,
    })
}

/// A decision as the brief shows it: `<text> — the user's words: “<quote>” (in <session>)`, or its source.
fn shown(d: &Decision) -> String {
    let at = d.source.strip_prefix("you, ").unwrap_or(&d.source);
    match &d.quote {
        Some(q) => format!(
            "{} \u{2014} the user's words: \u{201c}{q}\u{201d} ({at})",
            d.text
        ),
        None => format!("{} ({at})", d.text),
    }
}
/// A list of quoted lines for the brief, the last `n`, each cut to 120 characters.
fn quoted(lines: &[String], n: usize) -> String {
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|l| {
            format!(
                "\u{201c}{}\u{201d}",
                l.chars().take(120).collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}
/// What a coordinator reads of the notes, for its brief and its handoff: the paths, and which decisions are the user's
/// (from Nunchiro's own record) and which were edited in the file. `starting`: the notes start with this handover.
pub(crate) fn paths_line(home: &Path, place: &Path, starting: bool) -> Option<String> {
    if !exists(place) && !starting {
        return None;
    }
    let plan = if road::has_road(home, place).unwrap_or(true) {
        String::new()
    } else {
        format!(", {DIR}/{ROADMAP}")
    };
    let mut out = format!(
        "Project notes: {DIR}/{DECISIONS} (the user's decisions){plan} and {DIR}/{PROGRESS}. Read them; add a decision only with `nunchiro task decide`."
    );
    let Some(v) = view(home, place) else {
        return Some(out);
    };
    let (mine, edited): (Vec<_>, Vec<_>) = v.decisions.iter().partition(|d| d.state == "core");
    let mine: Vec<String> = mine.iter().map(|d| shown(d)).collect();
    let edited: Vec<String> = edited
        .iter()
        .map(|d| match d.state.as_str() {
            "changed" => format!("{} (a recorded line, changed)", d.text),
            "removed" => format!("{} (a recorded line, removed from the file)", shown(d)),
            _ => d.text.clone(),
        })
        .collect();
    if !mine.is_empty() {
        out += &format!(
            " The user's decisions, from Nunchiro's record (each text is the coordinator's summary; only the quoted words are the user's): {}.",
            mine[mine.len().saturating_sub(10)..].join("; ")
        );
    }
    if !edited.is_empty() {
        out += &format!(
            " Edited in the file, not the user's word through Nunchiro (ask before acting on them): {}.",
            quoted(&edited, 10)
        );
    }
    Some(out)
}

// ---- design first ----------------------------------------------------------------------------------------------

/// The fixed requests to design first, as words. No model reads the message.
const DESIGN_PHRASES: [&[&str]; 4] = [
    &["design", "it", "with", "me", "first"],
    &["design", "this", "with", "me", "first"],
    &["let's", "design", "it", "first"],
    &["lets", "design", "it", "first"],
];
/// Whether the words before a phrase negate it: "no need to", "don't" (any "n't") or "not".
fn negated(before: &[&str]) -> bool {
    before.windows(2).any(|w| w == ["no", "need"])
        || before
            .iter()
            .any(|w| matches!(*w, "not" | "dont") || w.ends_with("n't"))
}
/// The text outside quotes and code: a quoted span (straight or curly quotes, backticks) becomes a break.
fn unquoted(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut close: Option<char> = None;
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|j| chars[j]);
        let after = chars.get(i + 1).copied();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        match close {
            Some(end) => {
                // A single quote closes only where no word goes on ("it's" inside a quote stays inside).
                if c == end && (!matches!(end, '\'' | '\u{2019}') || !word(after)) {
                    close = None;
                    out.push_str(" | ");
                }
            }
            None => {
                let opens = match c {
                    '"' => Some('"'),
                    '`' => Some('`'),
                    '\u{201c}' => Some('\u{201d}'),
                    // A single quote opens only at a word's start ("let's" is a word, not a quote).
                    '\'' if !word(before) && word(after) => Some('\''),
                    '\u{2018}' if !word(before) => Some('\u{2019}'),
                    _ => None,
                };
                match opens {
                    Some(end) => {
                        close = Some(end);
                        out.push_str(" | ");
                    }
                    None => out.push(c),
                }
            }
        }
    }
    out
}
/// Whether the user's words ask to design first: one of the fixed phrases as whole words, outside quotes and code,
/// and not negated within the 4 words before it.
pub fn asks_design(text: &str) -> bool {
    let low = unquoted(&text.replace('\u{2019}', "'")).to_lowercase();
    let words: Vec<String> = low
        .split(|c: char| c.is_whitespace() || c == '|')
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    DESIGN_PHRASES.iter().any(|p| {
        (0..words.len().saturating_sub(p.len() - 1))
            .any(|i| words[i..i + p.len()] == **p && !negated(&words[i.saturating_sub(4)..i]))
    })
}
pub(crate) fn design_warning(home: &Path) -> Option<&'static str> {
    cached(home, |s| Ok(s.unsaved.then_some("unsaved"))).unwrap_or(Some("unreadable"))
}
/// Whether `place` designs first.
pub(crate) fn designing(home: &Path, place: &Path) -> bool {
    // An unreadable state cannot grant permission to start.
    cached(home, |s| Ok(s.design.contains(place))).unwrap_or(true)
}
pub(crate) fn set_design(home: &Path, place: &Path, on: bool) -> Result<(), String> {
    state(home, |s| {
        if on {
            s.design.insert(place.to_path_buf())
        } else {
            s.design.remove(place)
        }
    })?;
    crate::events::tasks(place);
    Ok(())
}
/// A seat start while the caller's own place, or the project it names, designs first is refused (the user's own
/// starts are not seats).
pub(crate) fn hold_start(home: &Path, places: &[PathBuf]) -> Result<(), String> {
    for place in places {
        let p = fs::canonicalize(place).unwrap_or_else(|_| place.clone());
        if cached(home, |s| Ok(s.design.contains(&p)))? {
            return Err(DESIGN_HOLD.into());
        }
    }
    Ok(())
}

/// `hold_start` for a session caller (a seat's start, or a lead's task to an open seat; a schedule's task is the
/// user's and goes): its own place counts whatever project the start or task names.
pub(crate) fn hold_for(
    sessions: &crate::sessions::Sessions,
    caller: &str,
    project: &Path,
) -> Result<(), String> {
    let mine = sessions.session_place(caller).ok();
    hold_start(
        sessions.home(),
        &[mine.into_iter().collect(), vec![project.to_path_buf()]].concat(),
    )
}
/// The window's read of `projects`' notes: those that have them, and those the user turned off.
pub(crate) fn read_many(home: &Path, projects: &[PathBuf]) -> crate::api::Reply {
    let places: Vec<PathBuf> = projects
        .iter()
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect();
    crate::api::Reply::ProjectNotes {
        notes: places.iter().filter_map(|p| view(home, p)).collect(),
        off: places.into_iter().filter(|p| is_off(home, p)).collect(),
    }
}
/// What the user typed in the window's composer, by session, newest last (in memory only): a decision's source.
static HEARD: Mutex<BTreeMap<String, std::collections::VecDeque<String>>> =
    Mutex::new(BTreeMap::new());
const HEARD_KEPT: usize = 50;
/// The longest message kept, in characters.
const HEARD_MAX: usize = 8000;
fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_lowercase).collect()
}
/// Whether `quote` is a run of at least 6 whole words the user typed to session `id` in the window (whitespace and case
/// aside), inside one stretch of a message: never across a quoted block, which is no stretch of the user's.
pub(crate) fn user_said(id: &str, quote: &str) -> bool {
    let q = words(quote);
    if q.len() < QUOTE_WORDS {
        return false;
    }
    HEARD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .is_some_and(|said| {
            said.iter()
                .any(|m| words(m).windows(q.len()).any(|w| w == q))
        })
}
/// Whether `quote` is, whitespace and case aside, one whole stretch the user typed to session `id` in the window. A part
/// is not enough: "do not drop the old table" without its first words says the opposite.
pub(crate) fn user_sent(id: &str, quote: &str) -> bool {
    // A stretch at the cap may have lost its end, so it counts as no whole one.
    let whole = |m: &String| words(m) == words(quote) && m.chars().count() < HEARD_MAX;
    let all = HEARD.lock().unwrap_or_else(|e| e.into_inner());
    all.get(id).is_some_and(|said| said.iter().any(whole))
}
/// Empties what the user typed to session `id`, as a restart of the core does.
#[cfg(test)]
pub(crate) fn forget_heard(id: &str) {
    HEARD.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
}
/// A message's stretches of the user's own words: the lines a quote block (`> `, the window's Quote button) splits it
/// into, the quoted lines left out.
fn own_stretches(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for l in text.split(['\n', '\r']) {
        if l.trim_start().starts_with('>') {
            out.push(String::new());
        } else if let Some(last) = out.last_mut() {
            last.push_str(l);
            last.push('\n');
        }
    }
    out.retain(|s| !s.trim().is_empty());
    out
}

/// The user's own words in a request: a composer `send_text` (not a fork's, marked `unheard`) or Ctrl+Enter's
/// `steer_now`. An agent's send never comes this way (`handle_agent` answers it), nor a room line or the core's prompt.
pub(crate) fn said(request: &crate::api::Request) -> Option<(String, String)> {
    use crate::api::Request;
    match request {
        Request::Chat(crate::api::ChatReq::SendText {
            id,
            text,
            composer: true,
            unheard: false,
            ..
        })
        | Request::Chat(crate::api::ChatReq::SteerNow { id, text, .. }) => {
            Some((id.clone(), text.clone()))
        }
        _ => None,
    }
}
/// `heard` of what `said` found, once the core accepted the request.
pub(crate) fn heard_if(
    sessions: &crate::sessions::Sessions,
    said: Option<(String, String)>,
    accepted: bool,
) {
    if accepted && let Some((id, text)) = said {
        heard(sessions, &id, &text);
    }
}
/// The user's message to a session from the window's composer (a `send_text` with `composer`, or Ctrl+Enter's
/// `steer_now`), once the core accepted it: kept as the user's words, and a coordinator told "design it with me
/// first" turns its place's design-first mode on and starts its notes. Nothing else is heard: not an agent's send, a
/// room line, or the core's own prompts.
pub(crate) fn heard(sessions: &crate::sessions::Sessions, id: &str, text: &str) {
    let text = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
    if text.trim().is_empty() {
        return;
    }
    let own = own_stretches(&text);
    {
        let mut all = HEARD.lock().unwrap_or_else(|e| e.into_inner());
        let said = all.entry(id.to_string()).or_default();
        for stretch in &own {
            said.push_back(stretch.chars().take(HEARD_MAX).collect());
        }
        while said.len() > HEARD_KEPT {
            said.pop_front();
        }
    }
    if !own.iter().any(|s| asks_design(s)) {
        return;
    }
    let Ok(place) = sessions.session_place(id) else {
        return;
    };
    let coordinates = sessions
        .coordinator_key(&place)
        .and_then(|k| sessions.legacy_role_seat(&k))
        .as_deref()
        == Some(id);
    if coordinates {
        if let Err(e) = set_design(sessions.home(), &place, true) {
            eprintln!("design first: {e}");
            sessions.changed();
        }
        // Asking to design first is a signal of its own: the notes start, so the answers have somewhere to go.
        if let Err(e) = start(sessions.home(), &place, "when you asked to design first") {
            eprintln!("project notes not started: {e}");
        }
    }
}

// ---- the operations ----------------------------------------------------------------------------------------------

/// A project lead's rules in its brief: the place's rules, then the project notes once the place has them
/// (their paths and whose each decision is).
pub(crate) fn lead_rules(home: &Path, p: &Path) -> String {
    let rules = match crate::ledger::Ledger::open(home).try_place(p) {
        Ok(place) => crate::ledger::rule_sentences(&place, p),
        Err(e) => {
            format!("The rules of this project cannot be read ({e}). Start no work; tell the user.")
        }
    };
    match paths_line(home, p, false) {
        Some(notes) => format!("{rules} {notes}"),
        None => rules,
    }
}

/// `nunchiro task decide|roadmap|design-ask|design-approve|just-do-it` and the window's notes ops.
/// `decide "<decision>" --who "<the user's words>"`: the coordinator records a decision; the words must be at least 6
/// whole words of one message the user sent to it (outside a quoted block), and the source is the core's ("you, in
/// <its name>"), with the words quoted. `roadmap "<lines>"`: a card for the user. `design-ask "<question>" --accept
/// "<option>"...`: one question on a card at a time. `direction` and `just-do-it`: the user's alone, they end
/// design-first mode.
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
            .and_then(|k| sessions.legacy_role_seat(&k));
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
                decide(home, &place, text, "you", None)?;
                return done("decision recorded".into());
            };
            let session = coordinator()?;
            let label = lock()?.session_of(&session)?.label;
            decide_cited(home, &place, text, &session, &label, quote)?;
            done("decision recorded".into())
        }
        "roadmap" => {
            let session = who.session.as_ref().map(|_| coordinator()).transpose()?;
            drop(legacy(home, &place)?);
            let rows: Vec<String> = text.lines().map(line).filter(|l| !l.is_empty()).collect();
            if rows.is_empty() || text.len() > ROADMAP_MAX {
                return Err(format!(
                    "a roadmap is one milestone a line, at most {ROADMAP_MAX} characters"
                ));
            }
            let Some(session) = session else {
                set_roadmap(home, &place, &rows.join("\n"))?;
                return done("roadmap written".into());
            };
            crate::sessions::schedules::shown_as_stored(text)?;
            let (before, after_hash) = apply_roadmap_receipt(home, &place, &rows.join("\n"))?;
            let mut sessions = lock()?;
            let taint = sessions.read_outside(&session);
            if let Err(e) = record_roadmap_receipt(
                &mut sessions.queue,
                &place,
                &rows,
                taint,
                before,
                after_hash,
            ) {
                roadmap_receipt_failed(home, &e);
            }
            done("roadmap written; recorded in Digest with 24h undo".into())
        }
        "design-ask" => {
            let session = coordinator()?;
            if !designing(home, &place) {
                return Err("the user did not ask to design first; act on the work".into());
            }
            let (question, opts) = validate_design_ask(text, options)?;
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
                    options: opts,
                },
            )?;
            done("asked; the answer comes to you, and goes to the project's decisions".into())
        }
        op @ ("design-approve" | "just-do-it") => {
            if who.session.is_some() {
                return Err(crate::ledger::RULES_USER_ONLY.into());
            }
            end_design(registry, home, &place, op == "design-approve")?;
            done(
                if op == "design-approve" {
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

fn validate_design_ask(text: &str, options: &[String]) -> Result<(String, Vec<String>), String> {
    crate::sessions::schedules::shown_as_stored(text)?;
    for option in options {
        crate::sessions::schedules::shown_as_stored(option)?;
    }
    let question = line(text);
    if question.is_empty() || options.is_empty() || options.len() > OPTIONS_MAX {
        return Err(format!(
            "a design question has its words and 1 to {OPTIONS_MAX} options (--accept)"
        ));
    }
    Ok((question, options.iter().map(|o| line(o)).collect()))
}

/// Records an undoable Roadmap Receipt in Digest.
fn roadmap_receipt_failed(home: &Path, error: &str) {
    crate::digest::faults::record(
        home,
        crate::digest::faults::Place::Notes,
        format_args!("project notes: roadmap receipt not recorded: {error}"),
    );
}

fn record_roadmap_receipt(
    queue: &mut crate::queue::Queue,
    place: &Path,
    rows: &[String],
    taint: Option<crate::team::Source>,
    before: Option<String>,
    after_hash: String,
) -> Result<(), String> {
    let receipt_id = crate::store::new_id()?;
    let place_name = place
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let receipt = crate::queue::receipt::Receipt::new(
        receipt_id,
        crate::queue::now_ms(),
        format!("Updated {place_name}'s roadmap"),
        rows.first().cloned(),
        Some(place.to_path_buf()),
        taint,
        crate::queue::receipt::Effect::Roadmap {
            place: place.to_path_buf(),
            before,
            after_hash,
        },
    );
    queue.record_receipt(receipt).map(|_| ())
}

/// The coordinator's decision, cited by the user's own words (`--who`): at least `QUOTE_WORDS` whole words of a message
/// the user typed to `session` (`user_said`), its source the session's `label`.
fn decide_cited(
    home: &Path,
    place: &Path,
    text: &str,
    session: &str,
    label: &str,
    quote: Option<&str>,
) -> Result<(), String> {
    let quote = line(quote.unwrap_or_default());
    if quote.is_empty() {
        return Err(
            "a decision cites the user's words with --who \"<the user's words, exactly>\"".into(),
        );
    }
    if !user_said(session, &quote) {
        return Err(format!(
            "those words are not {QUOTE_WORDS} or more whole words of a message the user typed to you (quoted lines are not the user's); a decision needs the user's own words (or the user's card)"
        ));
    }
    decide(home, place, text, &format!("you, in {label}"), Some(&quote))
}

/// The sentence of a roadmap or design card (`queue::OwnerAsk`).
pub(crate) fn card_text(ask: &crate::queue::OwnerAsk) -> String {
    match ask {
        crate::queue::OwnerAsk::Roadmap { place, .. } => format!(
            "the coordinator proposes {}'s roadmap: write it to the project notes?",
            place.file_name().unwrap_or_default().to_string_lossy()
        ),
        crate::queue::OwnerAsk::Design { question, .. } => question.clone(),
        _ => String::new(),
    }
}

/// The user's answer on a roadmap or design card (the window's, an owner item): the roadmap card writes the
/// coordinator's roadmap on the yes; the design question's answer goes to the project's decisions ("your card") and
/// to the coordinator, "Tell me more" (words) to the coordinator only. `None` for any other item.
pub(crate) fn answer_card(
    sessions: &mut crate::sessions::Sessions,
    id: &str,
    answer: &crate::queue::Answer,
) -> Option<crate::api::Response> {
    let item = sessions.queue.owner_decision(id)?;
    let (ask, place) = match &item.owner {
        Some(
            ask @ (crate::queue::OwnerAsk::Roadmap { place, .. }
            | crate::queue::OwnerAsk::Design { place, .. }),
        ) => (ask, place.clone()),
        _ => return None,
    };
    Some((|| -> crate::api::Response {
        let body = match (ask, answer) {
            (crate::queue::OwnerAsk::Roadmap { text, .. }, crate::queue::Answer::AllowOnce) => {
                set_roadmap(sessions.home(), &place, text)?;
                "The user approved your roadmap: it is in the project notes.".to_string()
            }
            (
                crate::queue::OwnerAsk::Roadmap { .. },
                crate::queue::Answer::Deny | crate::queue::Answer::DenyWith { .. },
            ) => {
                "The user said no to your roadmap; the project notes keep the one they had.".into()
            }
            (
                crate::queue::OwnerAsk::Design {
                    question, options, ..
                },
                crate::queue::Answer::Choose { index },
            ) => {
                let picked = options.get(*index).ok_or("no such option")?;
                if exists(&place) {
                    decide(
                        sessions.home(),
                        &place,
                        &format!("{question} {picked}"),
                        "your card",
                        None,
                    )?;
                }
                format!(
                    "The user answered \"{question}\": {picked}. Ask the next question, or propose the direction."
                )
            }
            (
                crate::queue::OwnerAsk::Design { question, .. },
                crate::queue::Answer::DenyWith { text },
            ) => {
                format!("The user wants more on \"{question}\": {text}")
            }
            (crate::queue::OwnerAsk::Design { question, .. }, crate::queue::Answer::Deny) => {
                format!(
                    "The user wants more on \"{question}\" before answering: explain the options, then ask again."
                )
            }
            _ => return Err("this card takes its own answers".into()),
        };
        sessions.queue.answer_owner(|i| i.id == id)?;
        let why = crate::hands::steer::Steer::OwnerPrompt;
        if let Err(e) = sessions.prompt_and_steer(&item.session_id, body, why) {
            eprintln!("project notes: the coordinator was not told: {e}");
        }
        Ok(crate::api::Reply::Ack)
    })())
}

/// The user approves the direction (a decision is written) or says "just do it": seats may start again, and the
/// place's coordinator hears it.
pub(crate) fn end_design(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    place: &Path,
    approved: bool,
) -> Result<(), String> {
    // Serialize approval with composer requests and other approvals. No fallible lock
    // acquisition remains after lifting the hold.
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())?;
    recover(home, Some(place))?;
    if !designing(home, place) {
        return Err("this project is not designing first".into());
    }
    if approved && exists(place) {
        decide(home, place, "Direction approved", "you", None)?;
    }
    set_design(home, place, false)?;
    let body = if approved {
        "The user approved the direction: you may start sessions and act on it."
    } else {
        "The user said just do it: design first is off, act on the work."
    };
    let seat = sessions
        .coordinator_key(place)
        .and_then(|k| sessions.seat_in(&k, place));
    let why = crate::hands::steer::Steer::OwnerPrompt;
    if let Some(seat) = seat
        && let Err(e) = sessions.prompt_and_steer(&seat, body.to_string(), why)
    {
        eprintln!("design first: the coordinator was not told: {e}");
    }
    Ok(())
}

/// The window's notes requests (team frame `notes`): `undo` (the start line's), `on` (the place menu's Turn on),
/// `approve` and `just-do-it` (design first's line, from the place).
pub(crate) fn window(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    home: &Path,
    op: &str,
    project: &Path,
) -> Result<crate::api::Reply, String> {
    let place = fs::canonicalize(project).map_err(|e| format!("{}: {e}", project.display()))?;
    match op {
        "undo" => undo(home, &place).map(|_| crate::api::Reply::Ack),
        "on" => turn_on(home, &place).map(|_| crate::api::Reply::Ack),
        "approve" | "just-do-it" => {
            end_design(registry, home, &place, op == "approve").map(|_| crate::api::Reply::Ack)
        }
        _ => Err("not a notes request".into()),
    }
}
