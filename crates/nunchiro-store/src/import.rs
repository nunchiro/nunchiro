//! From the old files of a home into a new database, and the comparison of both.
use crate::{
    form::{self, Files, Line, Owed, Project, Projects, Rows},
    save::short,
    schema,
    state::State,
};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

/// How many records of each kind, kept lines, and the bytes of the largest record.
pub type Counts = BTreeMap<String, u64>;

/// The old files of a home. They are only read. Nothing may write to them during the import.
pub struct OldFiles {
    pub home: PathBuf,
    /// The home folder of the user, which can be a place of work too.
    pub user: String,
    /// Paths of projects that no task and no rule names: a plan file says only the hash of its project.
    pub projects: Vec<String>,
}
impl OldFiles {
    /// Makes the database at the free path `to` and compares it with the files. An error leaves no database. A stop leaves an
    /// unfinished one, so it gets its final name only afterwards.
    pub fn import(&self, to: &Path, id: &str) -> Result<Counts, String> {
        short("the store id", id, 64)?;
        let files = self.read()?;
        let rows = form::split(&files, &self.user, &self.projects)?;
        let path = schema::real(to)?;
        let _owner = schema::own(&path)?;
        schema::create(&path, id)?;
        let done = fill(&path, &rows).and_then(|()| compare(files, &rows, &path));
        if done.is_err() {
            for end in ["", "-wal", "-shm"] {
                let _ = fs::remove_file(schema::beside(&path, end));
            }
        }
        done
    }
    /// Compares a database in which nothing was saved yet with the files.
    pub fn check(&self, db: &Path) -> Result<Counts, String> {
        let files = self.read()?;
        let rows = form::split(&files, &self.user, &self.projects)?;
        let path = schema::real(db)?;
        let _owner = schema::own(&path)?;
        schema::look(&path)?;
        compare(files, &rows, &path)
    }

    fn read(&self) -> Result<Files, String> {
        let mut files = Files::default();
        for (name, newest) in [("ledger.json", 2), ("board.json", 1)] {
            let Some(bytes) = plain(&self.home, name)? else {
                continue;
            };
            let doc: form::Document = serde_json::from_slice(&bytes).map_err(|e| {
                let (line, column) = (e.line(), e.column());
                format!("{name} cannot be read at line {line}, column {column}")
            })?;
            let version = doc.get("version").and_then(Value::as_u64);
            if !version.is_some_and(|v| (1..=newest).contains(&v)) {
                return Err(format!("{name} has an unknown version"));
            }
            files.docs.insert(name.into(), doc);
        }
        let mut names = vec!["task-archive.jsonl".to_string()];
        for folder in ["packages", "roads"] {
            let io = |e: std::io::Error| format!("{folder} cannot be read: {}", e.kind());
            let path = self.home.join(folder);
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Err(format!("{folder} is no folder")),
                Err(e) => return Err(io(e)),
            }
            for entry in fs::read_dir(path).map_err(io)? {
                let name = entry.map_err(io)?.file_name().into_string();
                let name = name.map_err(|_| format!("{folder} holds a name that is no text"))?;
                names.push(format!("{folder}/{name}"));
            }
        }
        for name in names {
            if let Some(bytes) = plain(&self.home, &name)? {
                files.other.insert(name, bytes);
            }
        }
        Ok(files)
    }
}
pub(crate) fn plain(home: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    let mut open = fs::OpenOptions::new();
    open.read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut bytes = vec![];
    let read = open.open(home.join(name)).and_then(|mut file| {
        if !file.metadata()?.is_file() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        file.read_to_end(&mut bytes)
    });
    match read {
        Ok(_) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{name} cannot be read: {}", e.kind())),
    }
}

/// The start of the store: no number is given yet, so no record has a history.
fn fill(path: &Path, rows: &Rows) -> Result<(), String> {
    let said = |e: rusqlite::Error| schema::plain("the task database cannot be filled", &e);
    let mut db = schema::connect(path, false)?;
    (|| {
        let t = db.transaction()?;
        for (id, p) in &rows.projects.0 {
            let kind = if p.home { "home" } else { "folder" };
            let sql = "INSERT INTO project VALUES (?1, ?2, ?3, ?3)";
            t.execute(sql, params![id, kind, p.path])?;
        }
        let mut put = t.prepare("INSERT INTO record VALUES (?1, ?2, ?3, ?4, ?5, 0)")?;
        for (kind, all) in &rows.records {
            for (key, r) in all {
                put.execute(params![kind, key, r.place, r.project, &*r.body])?;
            }
        }
        let mut keep = t.prepare("INSERT INTO line VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for ((file, place), l) in &rows.lines {
            keep.execute(params![file, place, l.why, l.project, l.bytes])?;
        }
        let sql = "INSERT INTO to_send VALUES (?1, 'legacy', ?2, ?3, ?4, 'waiting', 0)";
        for (id, o) in &rows.owed {
            t.execute(sql, params![id, o.to, o.line, o.at])?;
        }
        drop((put, keep));
        t.commit()?;
        schema::empty_at_close(&db, true)
    })()
    .map_err(said)?;
    db.close().map_err(|(_, e)| said(e))
}
fn load(db: &Connection) -> rusqlite::Result<Rows> {
    let mut rows = Rows {
        records: State::records(db)?,
        ..Rows::default()
    };
    let mut sql = db.prepare("SELECT id, kind = 'home', path FROM project")?;
    let all = sql.query_map([], |r| {
        let (home, path) = (r.get(1)?, r.get(2)?);
        Ok((r.get(0)?, Project { home, path }))
    })?;
    rows.projects = Projects(all.collect::<Result<_, _>>()?);
    let mut sql = db.prepare("SELECT source, place, why, project, bytes FROM line")?;
    let all = sql.query_map([], |r| {
        let (why, project, bytes) = (r.get(2)?, r.get(3)?, r.get(4)?);
        let line = Line {
            why,
            project,
            bytes,
        };
        Ok(((r.get(0)?, r.get(1)?), line))
    })?;
    rows.lines = all.collect::<Result<_, _>>()?;
    let mut sql = db.prepare("SELECT id, dest, body, due FROM to_send")?;
    let all = sql.query_map([], |r| {
        let (to, line, at) = (r.get(1)?, r.get(2)?, r.get(3)?);
        Ok((r.get(0)?, Owed { to, line, at }))
    })?;
    rows.owed = all.collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Twice: the files that the records give are the old ones, and the database holds nothing else. The names of what differs
/// are names of files and lists, never of a record.
fn compare(files: Files, want: &Rows, path: &Path) -> Result<Counts, String> {
    let db = schema::connect(path, false)?;
    schema::healthy(&db)?;
    let said = |e| schema::plain("the task database cannot be read", &e);
    let rows = load(&db).map_err(said)?;
    // Without this the close leaves an empty log beside the file.
    schema::empty_at_close(&db, true).map_err(said)?;
    let (old, new) = (files.trimmed(), form::join(&rows)?.trimmed());
    let mut wrong: Vec<String> = vec![];
    for file in ["ledger.json", "board.json"] {
        let (a, b) = (old.docs.get(file), new.docs.get(file));
        let names = a.into_iter().chain(b).flat_map(|doc| doc.keys());
        let differ = names.filter(|n| a.and_then(|d| d.get(*n)) != b.and_then(|d| d.get(*n)));
        wrong.extend(differ.map(|name| format!("{file}: {name}")));
    }
    let names = old.other.keys().chain(new.other.keys());
    let differ = names.filter(|n| old.other.get(*n) != new.other.get(*n));
    wrong.extend(differ.cloned());
    if wrong.is_empty() && rows != *want {
        wrong.push("something that no file holds".into());
    }
    wrong.sort();
    wrong.dedup();
    if !wrong.is_empty() {
        let wrong = wrong.join(", ");
        return Err(format!("the database differs from the files: {wrong}"));
    }
    let mut counts = Counts::new();
    let mut add = |what: String, n: usize| *counts.entry(what).or_default() += n as u64;
    add("projects".into(), rows.projects.0.len());
    add("lines to send".into(), rows.owed.len());
    for (kind, all) in &rows.records {
        add(format!("records {kind}"), all.len());
    }
    for ((file, _), line) in &rows.lines {
        let folder = file.split('/').next().unwrap_or(file);
        add(format!("lines {folder} {}", line.why), 1);
    }
    let sizes = rows.records.values().flat_map(|all| all.values());
    add(
        "bytes of the largest record".into(),
        sizes.map(|r| r.body.len()).max().unwrap_or(0),
    );
    Ok(counts)
}
