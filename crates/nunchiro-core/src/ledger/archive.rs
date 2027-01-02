//! Closed cards leave the ledger only after their words stand in `task-archive.jsonl`, written under the ledger lock.
//!
//! One JSON line for each entry, only added at the end. The writer reads no more of the file than its last byte, so
//! its content, its version and its size can never stop a save. The rules for every reader:
//! - Skip unreadable lines. A newer format makes the identified result unknown.
//! - A null close marks a reopen, so an earlier close cannot outlive an automatic task.
//! - The same task (`id` and `created`) can stand here more than once: after a crash between the two files, when its
//!   words left the ledger before it did, or when it was opened and closed again. Its newest line gives the title, the
//!   state, the project and the links. The notes of all its lines are joined, each one once. A line with empty card
//!   text (`lines`) takes the text of the line before.
use super::{CardLines, CardText, Closed, Link, Task, card};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "task-archive.jsonl";

pub(super) type Stream = io::Take<Box<dyn Read + Send>>;

/// Open under CHANGE. Later appends are outside this view.
pub(super) fn snapshot(home: &Path) -> io::Result<Stream> {
    if let Some(db) = crate::database::of(home).map_err(io::Error::other)? {
        let bytes = stored(&db.read()).map_err(io::Error::other)?;
        let n = bytes.len() as u64;
        let all: Box<dyn Read + Send> = Box::new(io::Cursor::new(bytes));
        return Ok(all.take(n));
    }
    let f = crate::store::open_regular(&home.join(FILE))?;
    let n = f.metadata()?.len();
    let f: Box<dyn Read + Send> = Box::new(f);
    Ok(f.take(n))
}

/// The newest closed task that left the list, whole. The file holds only its words.
pub(super) fn whole(home: &Path, wanted: impl Fn(&Task) -> bool) -> Option<Task> {
    let db = crate::database::of(home).ok()??;
    let all = db.read().old_tasks().ok()?.into_iter().rev();
    all.filter_map(|task| serde_json::from_value(task).ok())
        .find(wanted)
}

/// The same lines from the database: first the old file as it came, then each task that left the list since.
pub(crate) fn stored(state: &nunchiro_store::State) -> Result<Vec<u8>, String> {
    let mut all = vec![];
    for line in state.lines(FILE) {
        all.extend_from_slice(&line.bytes);
        all.push(b'\n');
    }
    for mut task in state.old_tasks()? {
        task["v"] = 1.into();
        all.extend(task.to_string().into_bytes());
        all.push(b'\n');
    }
    Ok(all)
}

#[derive(serde::Deserialize)]
struct Key {
    v: u64,
    id: String,
    created: u64,
}

#[derive(serde::Deserialize)]
pub(super) struct ResultRow {
    pub title: String,
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    pub closed: Option<Closed>,
}

/// The rows of `wanted`, and how many lines cannot be read.
/// Read once after releasing all locks. A newer row invalidates only its own key.
pub(super) fn lookup(
    stream: Stream,
    wanted: &std::collections::BTreeSet<&str>,
) -> io::Result<(HashMap<String, ResultRow>, usize)> {
    let mut reader = io::BufReader::new(stream);
    let (mut rows, mut bad) = (HashMap::new(), 0);
    let mut line = Vec::new();
    loop {
        line.clear();
        let mut chunk = reader.by_ref().take(super::FILE_MAX);
        if chunk.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            // Exactly 4 MiB may still be followed by its delimiter.
            if reader.fill_buf()?.first() != Some(&b'\n') {
                reader.skip_until(b'\n')?;
                bad += 1;
                continue;
            }
            reader.consume(1);
        }
        let Ok(k) = serde_json::from_slice::<Key>(&line) else {
            bad += usize::from(!line.trim_ascii().is_empty());
            continue;
        };
        let id = format!("{}@{}", k.id, k.created);
        if !wanted.contains(id.as_str()) {
            continue;
        }
        if k.v > 1 {
            rows.remove(&id);
        } else if k.v == 1 {
            match serde_json::from_slice(&line) {
                Ok(row) => drop(rows.insert(id, row)),
                Err(_) => bad += 1,
            }
        }
    }
    if reader.get_ref().limit() > 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((rows, bad))
}

/// The last failure that the log holds, so that it is not said again at each save.
static SAID: Mutex<Option<String>> = Mutex::new(None);

#[derive(Serialize)]
struct Entry<'a> {
    v: u32,
    id: &'a str,
    created: u64,
    updated: u64,
    title: &'a str,
    closed: &'a Option<Closed>,
    project: &'a Path,
    links: Vec<&'a Link>,
    lines: &'a CardLines,
    notes: &'a [CardText],
}

pub(super) fn untrimmed(stored: &super::Stored, why: String) -> Result<Vec<u8>, String> {
    let bytes = serde_json::to_vec_pretty(stored).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > super::FILE_MAX {
        return Err(format!(
            "the ledger is full, and closed tasks cannot be moved to task-archive.jsonl: {why}"
        ));
    }
    Ok(bytes)
}

/// Both snapshots follow the user's edit. An error says why the untrimmed ledger must stay.
pub(super) fn save(
    home: &Path,
    before: &mut Vec<Task>,
    after: &mut super::Stored,
    reopened: impl Fn(&Task) -> bool,
) -> Result<(), String> {
    // Include a drop pruned by the close itself in both the append and its rollback.
    before.extend(after.pruned.take());
    let kept: HashMap<_, _> = after
        .tasks
        .iter()
        .map(|t| (&t.id, card::blank(t)))
        .collect();
    let lost = |t: &&Task| {
        let cleared = |blank: &bool| *blank && !card::blank(t);
        reopened(t) || t.closed.is_some() && kept.get(&t.id).is_none_or(cleared)
    };
    let mut lines = Vec::new();
    for t in before.iter().filter(lost) {
        let prs = t.links.iter().filter(|l| matches!(l, Link::Pr { .. }));
        let entry = Entry {
            v: 1,
            id: &t.id,
            created: t.created,
            updated: t.updated,
            title: &t.title,
            closed: &t.closed,
            project: &t.place,
            links: prs.collect(),
            lines: &t.lines,
            notes: &t.notes,
        };
        serde_json::to_writer(&mut lines, &entry).map_err(|e| e.to_string())?;
        lines.push(b'\n');
    }
    if lines.is_empty() {
        return Ok(());
    }
    let saved = append(home, lines).map_err(|e| e.to_string());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(why) = &saved
        && said.as_ref() != Some(why)
    {
        eprintln!("{FILE} not written, closed tasks stay in the ledger: {why}");
    }
    *said = saved.as_ref().err().cloned();
    saved
}

fn append(home: &Path, mut lines: Vec<u8>) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(home.join(FILE))?;
    let now = file.metadata()?;
    if !now.is_file() {
        return Err(io::Error::other("not a plain file"));
    }
    let mut last = *b"\n";
    if now.len() > 0 {
        file.read_exact_at(&mut last, now.len() - 1)?;
    }
    // A write that was cut ends without a line feed: this one must not join its line.
    if last != *b"\n" {
        lines.insert(0, b'\n');
    }
    file.write_all(&lines)?;
    file.sync_all()?;
    File::open(home)?.sync_all()
}
