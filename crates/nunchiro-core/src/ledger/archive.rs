//! Closed cards leave the ledger only after their words stand in `task-archive.jsonl`, written under the ledger lock.
//!
//! One JSON line for each entry, only added at the end. The core reads no more of the file than its last byte, so
//! its content, its version and its size can never stop a save. The rules for every reader:
//! - A line that cannot be read is skipped.
//! - The same task (`id` and `created`) can stand here more than once: after a crash between the two files, when its
//!   words left the ledger before it did, or when it was opened and closed again. Its newest line gives the title, the
//!   state, the project and the links. The notes of all its lines are joined, each one once. A line with empty card
//!   text (`lines`) takes the text of the line before.
use super::{CardLines, CardText, Closed, Link, Task, card};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "task-archive.jsonl";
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

/// Both snapshots follow the user's edit. An error says why the untrimmed ledger must stay.
pub(super) fn save(home: &Path, before: &[Task], after: &[Task]) -> Result<(), String> {
    let kept: HashMap<_, _> = after.iter().map(|t| (&t.id, card::blank(t))).collect();
    let lost = |t: &&Task| {
        let cleared = |blank: &bool| *blank && !card::blank(t);
        t.closed.is_some() && kept.get(&t.id).is_none_or(cleared)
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
