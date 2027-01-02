//! The user's data out and back in (rubric DS5). `nunchiro export <file>` writes the home's own data to one JSON file:
//! the sessions and their names, the tree of projects, schedules, the rules in force (the ledger), accepted notes and
//! the lessons that wait (`notes.json`), the bots' souls and memory, and the decisions record. `nunchiro import <file>`
//! writes it into a fresh home. Only the files named here are carried; secrets never are (tokens, accounts and their
//! folders, keys, webhook secrets), and the file names each one it left out. Words shaped like a secret in the carried text are masked, and counted.
//! Past conversations themselves come in through the first-run import (`import`), from the agents' own folders.
use crate::store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};

const VERSION: u32 = 1;
/// The files carried, by their path in the home.
const FILES: [&str; 9] = [
    "sessions.json",
    "tree.toml",
    "layout.toml",
    "notes.json", // before the ledger, so its `next` is above every task that a waiting lesson names, also in a running home
    "ledger.json",
    ARCHIVE, // after the ledger: a task that left it meanwhile stands here
    "schedules.json",
    "project-notes.json",
    "import.json",
];
/// The closed tasks that the ledger let go (`ledger::archive`), one JSON line for each. It has no size limit.
const ARCHIVE: &str = "task-archive.jsonl";
/// In a home that an import made: its user had tasks before, so it is no new home for the default of the model table.
pub(crate) const IMPORTED_MARK: &str = "imported-home";
/// The folders whose text files are carried: the bots (`team/`) and the decisions record.
const DIRS: [&str; 3] = ["team", "project-notes", "roads"];
/// Portrait staging and chunked-upload cache folders under `team/` that stay home.
const TEAM_SKIP: [&str; 2] = ["team/.face-stage", "team/.face-upload"];
/// Skills that the user keeps in Nunchiro. They are folders with any kind of file, so this text file only names them.
const OWN_SKILLS: &str = "library/skills";
/// What stays home on purpose, and why; the rest of the home is runtime state, caches and logs.
const KEPT: [(&str, &str); 14] = [
    (
        "nunchiro.db",
        "the task database: its tasks and plans are carried, its Board cards, packages and history are not",
    ),
    ("task-answers.json", "private task answers"),
    ("tokens.json", "agent and API tokens"),
    ("core.token", "the core's own token"),
    ("accounts.toml", "account sign-ins: sign in again"),
    ("accounts", "account folders with sign-in secrets"),
    ("triggers.json", "webhook secrets: add the triggers again"),
    (
        "schedule.key",
        "this home's signing key: imported schedules are signed again and switched off",
    ),
    ("extensions.key", "this home's signing key"),
    ("approvals.json", "approvals of this home's sessions"),
    (
        "hands-authority.json",
        "which Mac apps bots may use: set them again on each Mac",
    ),
    ("queue.json", "open cards of running sessions"),
    (
        "settings.json",
        "settings name this Mac's folders and environment: set them again",
    ),
    (
        "memory-state",
        "which memory lines this core wrote: imported lines read as from: unknown",
    ),
];
/// Fields of a session row that stay home: its account folder and label, and what only a running session has.
const SESSION_KEPT: [&str; 13] = [
    "config_dir",
    "account",
    "pending",
    "send_queue",
    "send_log",
    "attention",
    // The mode a run had (a bypass one too) is chosen again at its next start, never carried.
    "ran_mode",
    "start_mode",
    "next_mode",
    "home_mode",
    "permission_mode",
    "account_tab",
    "no_history",
];
/// Carried as they are: names and paths only, and masking inside TOML quotes could break them.
const UNMASKED: [&str; 2] = ["tree.toml", "layout.toml"];
const FILE_MAX: u64 = 16 << 20;
const TOTAL_MAX: usize = 64 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    nunchiro_export: u32,
    files: BTreeMap<String, String>,
    left_out: Vec<Left>,
    masked: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Left {
    path: String,
    why: String,
}

/// `nunchiro export <file>` and `nunchiro import <file>`.
pub fn run(home: &Path, verb: &str, args: &[String]) -> Result<(), String> {
    let [file] = args else {
        return Err(format!("usage: nunchiro {verb} <file>"));
    };
    let said = match verb {
        "export" => export(home, Path::new(file))?,
        _ => import(home, Path::new(file))?,
    };
    println!("{said}");
    Ok(())
}

pub(crate) fn export(home: &Path, to: &Path) -> Result<String, String> {
    let moved = crate::database::moved(home)?;
    let on_disk = |rel: &str| !(moved && in_database(rel));
    let mut paths: Vec<String> = FILES.iter().map(|f| f.to_string()).collect();
    paths.retain(|rel| on_disk(rel));
    let mut left = Vec::new();
    for dir in DIRS.into_iter().filter(|dir| on_disk(dir)) {
        walk(home, dir, &mut paths, &mut left);
    }
    // The archive gets only the room that the rest leaves, and never makes an export fail.
    paths.sort_by_key(|p| p == ARCHIVE);
    let (mut files, mut masked, mut total) = (BTreeMap::new(), 0, 0);
    let on_disk = paths.into_iter().map(|rel| Ok((rel, None)));
    // Read only when its turn comes: as with the files, `notes.json` is before the tasks.
    let stored = std::iter::once_with(|| stored(home)).flat_map(|all| match all {
        Ok(all) => all.into_iter().map(|(rel, b)| Ok((rel, Some(b)))).collect(),
        Err(e) => vec![Err(e)],
    });
    for next in on_disk.chain(stored.filter(|_| moved)) {
        let (rel, bytes): (String, Option<Vec<u8>>) = next?;
        let road = rel.starts_with("roads/");
        if road && rel.ends_with(".tmp") {
            continue;
        }
        let row = read_entry(home, &rel, bytes, &files, &mut left);
        let (text, n) = match row {
            Err(why) if rel == ARCHIVE || road => {
                left.push(Left { path: rel, why });
                continue;
            }
            Ok(Some(row)) => row,
            Ok(None) => continue,
            Err(e) => return Err(format!("{rel}: {e}")),
        };
        if rel == ARCHIVE && text.len() > (FILE_MAX as usize).min(TOTAL_MAX - total) {
            let why = "over the size limit".into();
            left.push(Left { path: rel, why });
            continue;
        }
        total += text.len();
        if total > TOTAL_MAX {
            return Err(format!(
                "the data is over {} MiB: nothing written",
                TOTAL_MAX >> 20
            ));
        }
        masked += n;
        files.insert(rel, text);
    }
    left.extend(not_carried(home)?);
    let skills = own_skills(home);
    let own = match home.join(OWN_SKILLS).display() {
        _ if skills.is_empty() => String::new(),
        folder => format!("your skills in {folder} (copy this folder yourself), "),
    };
    left.extend(skills.into_iter().map(|path| Left {
        path,
        why: "a skill in Nunchiro's own folder: copy it yourself".into(),
    }));
    let count = files.len();
    let omissions = omissions(&left);
    let export = Export {
        nunchiro_export: VERSION,
        files,
        left_out: left,
        masked,
    };
    let bytes = serde_json::to_vec_pretty(&export).map_err(|e| e.to_string())?;
    let mut out = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                format!("{} already exists: choose a new file", to.display())
            }
            _ => format!("{}: {e}", to.display()),
        })?;
    out.write_all(&bytes)
        .and_then(|_| out.sync_all())
        .map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(format!(
        "wrote {}: {count} files, {masked} secret-looking words masked; left out (named in the file): {omissions}{own}tokens, accounts, keys and runtime state",
        to.display()
    ))
}

/// Everything else of the home, each with why it stays.
fn not_carried(home: &Path) -> Result<Vec<Left>, String> {
    let mut names: Vec<String> = fs::read_dir(home)
        .map_err(|e| format!("{}: {e}", home.display()))?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !FILES.contains(&n.as_str()) && !DIRS.contains(&n.as_str()))
        .collect();
    names.sort();
    let why = |name: &str| {
        let kept = KEPT.iter().find(|(k, _)| *k == name);
        kept.map_or("runtime state, caches or logs", |(_, w)| w)
    };
    let left = names.into_iter().map(|path| Left {
        why: why(&path).into(),
        path,
    });
    Ok(left.collect())
}

/// What a home with the task database keeps there. Its old files stay on the disk as they were at the move.
fn in_database(rel: &str) -> bool {
    ["ledger.json", ARCHIVE, "roads"].contains(&rel)
}
/// The same files from the database, the archive last.
fn stored(home: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let state = nunchiro_store::home::look(home)?.ok_or("the task database went away")?;
    let ledger = state.document("ledger.json")?;
    let ledger = ledger.map(|all| ("ledger.json".into(), all.to_string().into_bytes()));
    let archive = crate::ledger::archive::stored(&state)?;
    let archive = (!archive.is_empty()).then(|| (ARCHIVE.into(), archive));
    let plans = state.plan_files()?;
    Ok(ledger.into_iter().chain(plans).chain(archive).collect())
}

/// Reads and cleans one carried file; a road entry is checked against its active road.
fn read_entry(
    home: &Path,
    rel: &str,
    stored: Option<Vec<u8>>,
    files: &BTreeMap<String, String>,
    left: &mut Vec<Left>,
) -> Result<Option<(String, usize)>, String> {
    let road = rel.starts_with("roads/");
    let text = match stored {
        Some(bytes) => as_text(bytes, rel, left),
        None => read_text(&home.join(rel), rel, left)?,
    };
    let Some(text) = text else {
        return Ok(None);
    };
    #[cfg(test)]
    tests::after_read(rel);
    let row = clean(rel, text)?;
    if road {
        crate::ledger::road::check_entry(rel, row.0.as_bytes())?;
        let active = format!("{}.json", rel.split('.').next().unwrap());
        if active != rel && !files.contains_key(&active) {
            return Err("missing active road".into());
        }
    }
    Ok(Some(row))
}

/// The skills in Nunchiro's own folder, by their path in the home. The folder itself when it cannot be read.
fn own_skills(home: &Path) -> Vec<String> {
    let entries = match fs::read_dir(home.join(OWN_SKILLS)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return vec![],
        Err(_) => return vec![OWN_SKILLS.into()],
        Ok(entries) => entries.flatten().map(|e| e.file_name()),
    };
    let mut paths: Vec<String> = entries
        .filter(|name| name != ".DS_Store")
        .map(|name| format!("{OWN_SKILLS}/{}", name.to_string_lossy()))
        .collect();
    paths.sort();
    paths
}

fn omissions(left: &[Left]) -> String {
    let archive = left.iter().find(|l| l.path == ARCHIVE);
    let mut names = archive.map_or(String::new(), |l| format!("{} ({}), ", l.path, l.why));
    if left.iter().any(|l| {
        l.path.starts_with("roads/")
            && matches!(l.why.as_str(), "missing plan file" | "missing active road")
    }) {
        names.push_str("missing plan files, ");
    }
    names
}

/// Returns true when `path` parses as an image portrait sidecar (whose binary `face.png` is skipped).
fn is_image_face_sidecar(path: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<crate::team::face::FaceSidecar>(&b).ok())
        .is_some_and(|s| matches!(s, crate::team::face::FaceSidecar::Image { .. }))
}

/// Every regular file under `dir` (links and others are named as left out), as paths in the home.
fn walk(home: &Path, dir: &str, paths: &mut Vec<String>, left: &mut Vec<Left>) {
    if dir == "roads" && home.join(dir).symlink_metadata().is_ok_and(|m| !m.is_dir()) {
        left.push(Left {
            path: dir.into(),
            why: "invalid roads directory".into(),
        });
        return;
    }
    let Ok(entries) = fs::read_dir(home.join(dir)) else {
        if dir == "roads" && home.join(dir).try_exists().unwrap_or(true) {
            left.push(Left {
                path: dir.into(),
                why: "unreadable folder".into(),
            });
        }
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let rel = format!("{dir}/{}", e.file_name().to_string_lossy());
        if TEAM_SKIP.contains(&rel.as_str()) {
            left.push(Left {
                path: rel,
                why: "portrait staging and upload cache".into(),
            });
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() && dir != "roads" => walk(home, &rel, paths, left),
            Ok(t) if t.is_file() => {
                if rel.starts_with("team/")
                    && rel.ends_with("/face.json")
                    && is_image_face_sidecar(&home.join(&rel))
                {
                    left.push(Left {
                        path: rel,
                        why: "portrait image sidecar (upload portrait again after import)".into(),
                    });
                } else {
                    paths.push(rel);
                }
            }
            _ => left.push(Left {
                path: rel,
                why: "not a plain file".into(),
            }),
        }
    }
}

/// The file's text; `None` when it is missing, and named as left out when it is a link, too large or not text.
fn read_text(path: &Path, rel: &str, left: &mut Vec<Left>) -> Result<Option<String>, String> {
    let mut skip = |why: &str| {
        left.push(Left {
            path: rel.into(),
            why: why.into(),
        });
        Ok(None)
    };
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && rel.starts_with("roads/") => {
            return skip("missing plan file");
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{rel}: {e}")),
        Ok(m) if !m.is_file() => return skip("not a plain file"),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    if let Err(e) =
        store::open_regular(path).and_then(|f| f.take(limit(rel) + 1).read_to_end(&mut bytes))
    {
        if e.kind() == std::io::ErrorKind::NotFound && rel.starts_with("roads/") {
            return skip("missing plan file");
        }
        return Err(format!("{rel}: {e}"));
    }
    Ok(as_text(bytes, rel, left))
}
fn limit(rel: &str) -> u64 {
    if rel.starts_with("roads/") {
        store::READ_MAX
    } else {
        FILE_MAX
    }
}
fn as_text(bytes: Vec<u8>, rel: &str, left: &mut Vec<Left>) -> Option<String> {
    let why = if bytes.len() as u64 > limit(rel) {
        "over the size limit"
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => return Some(text),
            // A write that was cut can end inside a letter: only that line is damaged.
            Err(e) if rel == ARCHIVE => {
                return Some(String::from_utf8_lossy(e.as_bytes()).into_owned());
            }
            Err(_) => "not text",
        }
    };
    left.push(Left {
        path: rel.into(),
        why: why.into(),
    });
    None
}

/// The text as carried and how many words were masked: JSON string by string (a session row also loses what stays
/// home), the task archive line by line, every other file as text, the tree and layout as they are. Export and import
/// both run it.
fn clean(rel: &str, text: String) -> Result<(String, usize), String> {
    if rel.starts_with("team/")
        && rel
            .rsplit_once('/')
            .is_some_and(|(_, name)| name.eq_ignore_ascii_case("delegation.json"))
    {
        return Ok((r#"{"enabled":false}"#.into(), 0));
    }
    if UNMASKED.contains(&rel) {
        return Ok((text, 0));
    }
    if rel == ARCHIVE {
        let (mut out, mut masked) = (String::with_capacity(text.len()), 0);
        for line in text.lines() {
            let (line, n) = match serde_json::from_str::<Value>(line) {
                Ok(mut value) => {
                    let n = mask(&mut value, &mut None, "");
                    (value.to_string(), n)
                }
                Err(_) => crate::team::mask_secrets(line),
            };
            masked += n;
            out.push_str(&line);
            out.push('\n');
        }
        return Ok((out, masked));
    }
    let value = rel
        .ends_with(".json")
        .then(|| serde_json::from_str::<Value>(&text));
    let mut value = match value {
        Some(Ok(value)) => value,
        Some(Err(e)) if rel == "sessions.json" => return Err(e.to_string()),
        _ => return Ok(crate::team::mask_secrets(&text)),
    };
    if rel == "sessions.json" {
        sessions_out(&mut value);
    }
    let room = (store::READ_MAX as usize).saturating_sub(text.len());
    let mut room = rel.starts_with("roads/").then_some(room);
    let mut originals = vec![];
    if let Some(stages) = value["stages"].as_array().filter(|_| room.is_some()) {
        originals.extend(stages.iter().map(|s| s["name"].clone()));
    }
    let left_out = crate::team::groups::leave_out_secrets(rel, &mut value);
    let masked = left_out + mask(&mut value, &mut room, "");
    if rel.starts_with("roads/") {
        crate::ledger::road::check_entry(rel, text.as_bytes())?;
        // Reserve even the later unmasked names before assigning replacements.
        let mut names = std::collections::BTreeSet::new();
        let mut suffix = 0;
        let stages = value.get_mut("stages").and_then(Value::as_array_mut);
        for (stage, original) in stages.into_iter().flatten().zip(&originals) {
            if stage["name"] == *original {
                continue;
            }
            while originals.contains(&stage["name"]) || !names.insert(stage["name"].to_string()) {
                suffix += 1;
                stage["name"] = json!(format!("#{suffix}"));
            }
        }
        return Ok((value.to_string(), masked));
    }
    Ok((
        serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?,
        masked,
    ))
}

/// No live record (session token hashes, holders), no account, and no row still running: one with a conversation
/// comes back to resume, others as exited.
fn sessions_out(store: &mut Value) {
    if let Some(o) = store.as_object_mut() {
        o.remove("live");
    }
    for row in store
        .get_mut("sessions")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let Some(row) = row.as_object_mut() else {
            continue;
        };
        for key in SESSION_KEPT {
            row.remove(key);
        }
        if row.get("state") == Some(&json!("running")) {
            let resume = row.get("agent_session_id").is_some_and(|id| !id.is_null());
            row.insert(
                "state".into(),
                json!(if resume { "resumable" } else { "exited" }),
            );
        }
        row.insert("pid".into(), Value::Null);
    }
}

fn mask(value: &mut Value, room: &mut Option<usize>, field: &str) -> usize {
    match value {
        Value::String(s) => {
            let (mut masked, n) = crate::team::mask_secrets(s);
            if let Some(left) = room.as_mut().filter(|_| masked != *s) {
                let limit = match field {
                    "name" => 64,
                    "goal" | "title" | "note" => 200,
                    "by" => 128,
                    "not_now" => 400,
                    _ => usize::MAX,
                };
                masked = masked.chars().take(limit).collect();
                // Even a full plan must have room for the replacement.
                masked.truncate(masked.floor_char_boundary(s.len() + *left));
                *left -= masked.len().saturating_sub(s.len());
            }
            *s = masked;
            n
        }
        Value::Array(a) => a.iter_mut().map(|v| mask(v, room, "")).sum(),
        Value::Object(o) => o.iter_mut().map(|(key, v)| mask(v, room, key)).sum(),
        _ => 0,
    }
}

/// Only a fresh home: nothing it would write is there yet, and no core runs on it while the files land. Every file is
/// cleaned again as an export would (a hand-made file is never trusted), and a failed import removes what it wrote.
pub(crate) fn import(home: &Path, from: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    fs::File::open(from)
        .and_then(|f| f.take(2 * TOTAL_MAX as u64).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", from.display()))?;
    let export: Export = serde_json::from_slice(&bytes)
        .map_err(|e| format!("{} is not a Nunchiro export: {e}", from.display()))?;
    if export.nunchiro_export != VERSION {
        return Err(format!(
            "export version {} is not one this Nunchiro reads",
            export.nunchiro_export
        ));
    }
    let mut files = BTreeMap::new();
    for (rel, text) in export.files {
        if !carried(&rel) {
            return Err(format!("{rel:?} is not a file an export carries"));
        }
        if text.len() as u64 > FILE_MAX {
            return Err(format!("{rel} is over {} MiB", FILE_MAX >> 20));
        }
        let (text, _) = clean(&rel, text).map_err(|e| format!("{rel}: {e}"))?;
        files.insert(rel, text);
    }
    crate::ledger::road::check_bundle(&files)?;
    let mut made = Vec::new();
    let written = land(home, &files, &mut made);
    if written.is_err() {
        for path in made.iter().rev() {
            let _ = fs::remove_file(path).or_else(|_| fs::remove_dir(path));
        }
    }
    Ok(format!(
        "imported {} files into {}; {} schedules switched off until you turn them on; sign in to your accounts again",
        files.len(),
        home.display(),
        written?
    ))
}

/// Writes the files under the core's lock, each path it makes recorded in `made` (oldest first); the schedule count.
fn land(
    home: &Path,
    files: &BTreeMap<String, String>,
    made: &mut Vec<PathBuf>,
) -> Result<usize, String> {
    note(home.to_path_buf(), made);
    store::private_dir(home)?;
    let _lock = lock(home)?;
    if crate::database::moved(home)? {
        return Err("this home has a task database: import goes into a fresh home (set NUNCHIRO_HOME to a new folder)".into());
    }
    for name in FILES.iter().chain(DIRS.iter()) {
        if home.join(name).symlink_metadata().is_ok() {
            return Err(format!(
                "{} already holds {name}: import goes into a fresh home (set NUNCHIRO_HOME to a new folder)",
                home.display()
            ));
        }
    }
    note(home.join(IMPORTED_MARK), made);
    store::atomic_write(&home.join(IMPORTED_MARK), b"")?;
    // The checked files first, so a refused one stops the import before the rest.
    if let Some(text) = files.get("sessions.json") {
        note(home.join("sessions.json"), made);
        store::atomic_write(&home.join("sessions.json"), text.as_bytes())?;
        store::load_all(home).map_err(|e| format!("sessions.json did not load: {e}"))?;
    }
    let schedules = match files.get("schedules.json") {
        Some(text) => {
            note(home.join("schedule.key"), made);
            note(home.join("schedules.json"), made);
            crate::schedule::restore(home, text.as_bytes())?
        }
        None => 0,
    };
    for (rel, text) in files
        .iter()
        .filter(|(r, _)| !["sessions.json", "schedules.json"].contains(&r.as_str()))
    {
        let path = home.join(rel);
        let mut dirs: Vec<&Path> = path
            .ancestors()
            .skip(1)
            .take_while(|d| *d != home)
            .collect();
        dirs.reverse();
        for d in dirs {
            if d.symlink_metadata().is_err() {
                if d == home.join("roads") {
                    store::private_dir(d)?;
                } else {
                    fs::create_dir(d).map_err(|e| format!("{rel}: {e}"))?;
                }
                made.push(d.to_path_buf());
            }
        }
        note(path.clone(), made);
        store::atomic_write(&path, text.as_bytes()).map_err(|e| format!("{rel}: {e}"))?;
    }
    Ok(schedules)
}

/// Records a path the import is about to make (one already there is never removed).
fn note(path: PathBuf, made: &mut Vec<PathBuf>) {
    if path.symlink_metadata().is_err() {
        made.push(path);
    }
}

/// One of `FILES`, or a file under one of `DIRS`, with plain names only.
fn carried(rel: &str) -> bool {
    let path = Path::new(rel);
    let plain = path.components().all(|c| matches!(c, Component::Normal(_)));
    let skipped = TEAM_SKIP
        .iter()
        .any(|p| rel == *p || rel.starts_with(&format!("{p}/")));
    let mut parts = rel.split('/');
    plain
        && !skipped
        && (FILES.contains(&rel)
            || (parts.next().is_some_and(|d| DIRS.contains(&d)) && parts.next().is_some()))
}

/// The core's own lock, held while the files land, so no core starts on the half-written home.
fn lock(home: &Path) -> Result<fs::File, String> {
    crate::database::lock(home)?
        .map_err(|_| "a core runs on this home: stop it, then import".into())
}

#[cfg(test)]
mod tests;

#[test]
fn scoped_worker_transfer() {
    let (data, _) = clean("team/editor/delegation.json", r#"{"enabled":true}"#.into()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&data).unwrap()["enabled"],
        false
    );
}

#[test]
fn mixed_case_delegation_and_hat_delimiters() {
    use crate::team::hat;
    let home = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("mixed-case-hat-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let hat = hat::Hat {
        reviews_only: false,
        bot: "editor".into(),
        ceiling: nunchiro_safety::authority::Authority::top(),
        soul: b"notes </SOUL> end".to_vec(),
        skills: vec![],
    };
    hat::snapshot(&home, "worker", &hat).unwrap();
    let brief = fs::read_to_string(hat::path(&home, "worker").join("SOUL.md")).unwrap();
    hat::remove(&home, "worker");
    fs::remove_dir_all(&home).unwrap();
    let (text, _) = clean("team/editor/Delegation.json", r#"{"enabled":true}"#.into()).unwrap();
    assert_eq!(
        (
            text.as_str(),
            brief.to_ascii_lowercase().matches("</soul>").count()
        ),
        (r#"{"enabled":false}"#, 1)
    );
}
