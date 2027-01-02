//! From the old files of a home into a new database, and the comparison of both.
use crate::{
    facts::{Fact, Mask},
    form::{self, Files, Projects},
    save::short,
    schema, start,
    state::State,
};
use rusqlite::params;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// How many records of each kind, kept lines, files that are absent, and the bytes of the largest record.
pub type Counts = BTreeMap<String, u64>;

/// The old files of a home. They are only read. A change of them during the import is an error.
pub struct OldFiles {
    pub home: PathBuf,
    /// The home folder of the user, which can be a place of work too.
    pub user: String,
    /// Paths of projects that no task and no rule names: a plan file says only the hash of its project.
    pub projects: Vec<String>,
    /// For each text that the start of the history takes from them. The records and the kept lines stay as they are.
    pub mask: Mask,
}
impl OldFiles {
    /// Makes the database at the free path `to` and compares it with the files. A home without `ledger.json` is refused: a
    /// wrong path or half a copy looks the same as a new home. An error leaves no database. A stop leaves an
    /// unfinished one, so it gets its final name only afterwards.
    pub fn import(&self, to: &Path, id: &str) -> Result<Counts, String> {
        short("the store id", id, 64)?;
        let files = self.read()?;
        let want = Want::of(files, self)?;
        let path = schema::real(to)?;
        let _owner = schema::own(&path)?;
        schema::create(&path, id)?;
        let done = fill(&path, &want)
            .and_then(|()| compare(&want, &path))
            .and_then(|counts| self.unchanged(&want.files).map(|()| counts));
        done.inspect_err(|_| schema::remove(&path))
    }
    /// Compares a database in which nothing was saved yet with the files.
    pub fn check(&self, db: &Path) -> Result<Counts, String> {
        let files = self.read()?;
        let want = Want::of(files, self)?;
        let path = schema::real(db)?;
        let _owner = schema::own(&path)?;
        schema::look(&path)?;
        let counts = compare(&want, &path)?;
        self.unchanged(&want.files).map(|()| counts)
    }
    fn unchanged(&self, before: &Files) -> Result<(), String> {
        let same = self.read()? == *before;
        same.then_some(())
            .ok_or_else(|| "the old files changed meanwhile".into())
    }

    fn read(&self) -> Result<Files, String> {
        let mut files = Files::default();
        for (name, newest) in [("ledger.json", 2), ("board.json", 1)] {
            let Some(bytes) = plain(&self.home, name)? else {
                if name == "ledger.json" {
                    return Err("there is no ledger.json".into());
                }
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
            // The app refuses such a file too.
            let takes = doc.get("take_state").and_then(Value::as_object);
            if version == Some(2) && takes.is_none_or(|t| t.is_empty()) {
                return Err(format!("{name} has version 2 without receipts"));
            }
            files.raw.insert(name.into(), bytes);
            files.docs.insert(name.into(), doc);
        }
        let mut names = vec![];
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
            let bytes = plain(&self.home, &name)?;
            let bytes = bytes.ok_or_else(|| format!("{name} went away"))?;
            files.other.insert(name, bytes);
        }
        if let Some(bytes) = plain(&self.home, form::ARCHIVE)? {
            files.other.insert(form::ARCHIVE.into(), bytes);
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

/// What the new database must hold.
struct Want {
    files: Files,
    state: State,
    facts: Vec<Fact>,
}
impl Want {
    fn of(files: Files, from: &OldFiles) -> Result<Self, String> {
        let state = form::split(&files, &from.user, &from.projects)?;
        let facts = start::history(&files, &state, from.mask)?;
        let (n, saves) = (facts.len() as i64, 1);
        let state = State { n, saves, ..state };
        Ok(Self {
            files,
            state,
            facts,
        })
    }
}

/// The import is the first save. Its numbers are those of the words and steps that it found, and no record has one.
fn fill(path: &Path, want: &Want) -> Result<(), String> {
    let said = |e: rusqlite::Error| schema::plain("the task database cannot be filled", &e);
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    let at = at.map_or(0, |d| d.as_millis() as i64);
    let (state, app) = (&want.state, env!("CARGO_PKG_VERSION"));
    let mut db = schema::connect(path, false)?;
    (|| {
        let t = db.transaction()?;
        let sql = "INSERT INTO save VALUES (1, ?1, 'core', 'import', NULL, ?2, random())";
        t.execute(sql, params![at, app])?;
        state.projects.write(&t, &Projects::default())?;
        let mut put = t.prepare("INSERT INTO record VALUES (?1, ?2, ?3, ?4, ?5, 0)")?;
        for (kind, all) in &state.records {
            for (key, r) in all.iter() {
                put.execute(params![kind, key, r.place, r.project, &*r.body])?;
            }
        }
        let mut keep = t.prepare("INSERT INTO line VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        for ((file, place), l) in state.lines.iter() {
            keep.execute(params![file, place, l.why, l.ends, l.project, l.bytes])?;
        }
        for (id, send) in state.sends.iter() {
            send.write(&t, id, 1)?;
        }
        for (i, fact) in want.facts.iter().enumerate() {
            fact.write(&t, i as i64 + 1, 1)?;
        }
        for (key, value) in [("head", state.n), ("save", 1)] {
            let sql = "UPDATE meta SET value = ?2 WHERE key = ?1";
            t.execute(sql, params![key, value.to_string()])?;
        }
        drop((put, keep));
        t.commit()
    })()
    .map_err(said)?;
    // The file alone goes to its final place.
    schema::emptied(&db)?;
    schema::empty_at_close(&db, true).map_err(said)?;
    db.close().map_err(|(_, e)| said(e))
}

/// What the state in memory does not show. Each part is 0 directly after an import.
const ELSE: &str = "SELECT
    (SELECT count(*) FROM project WHERE path IS NOT last_path)
    + (SELECT count(*) FROM to_send WHERE save <> 1)
    + abs((SELECT count(*) FROM meta WHERE key = 'complete_from' AND value = '1') - 1)
    + (SELECT count(*) FROM save WHERE id <> 1 OR who <> 'core' OR started <> 'import' OR why IS NOT NULL)
    + abs((SELECT count(*) FROM save) - 1)
    + (SELECT count(*) FROM change WHERE stays IS NOT 1 OR was IS NOT NULL)
    + (SELECT count(*) FROM pragma_foreign_key_check)";

/// Twice: the files that the records give are the old ones, and the database holds nothing else. The names of what differs
/// are names of files and lists, never of a record.
fn compare(want: &Want, path: &Path) -> Result<Counts, String> {
    let db = schema::connect(path, false)?;
    schema::healthy(&db)?;
    let said = |e| schema::plain("the task database cannot be read", &e);
    let state = State::load(&db).map_err(said)?;
    let facts = Fact::all(&db).map_err(said)?;
    let other: i64 = db.query_row(ELSE, [], |r| r.get(0)).map_err(said)?;
    // Without this the close leaves an empty log beside the file.
    schema::empty_at_close(&db, true).map_err(said)?;
    let (old, new) = (want.files.clone().trimmed(), form::join(&state)?.trimmed());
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
    // The token is random.
    let token = state.token;
    let whole = State {
        token,
        ..want.state.clone()
    };
    if wrong.is_empty() && (state != whole || other != 0) {
        wrong.push("something that no file holds".into());
    }
    let start = want.facts.iter().zip(1..).map(|(fact, n)| (n, 1, fact));
    if !start.eq(facts.iter().map(|(n, save, fact)| (*n, *save, fact))) {
        wrong.push("the start of the history".into());
    }
    wrong.sort();
    wrong.dedup();
    if !wrong.is_empty() {
        let wrong = wrong.join(", ");
        return Err(format!("the database differs from the files: {wrong}"));
    }
    let mut counts = Counts::new();
    let mut add = |what: String, n: usize| *counts.entry(what).or_default() += n as u64;
    add("projects".into(), state.projects.0.len());
    add("lines to send".into(), state.sends.len());
    for file in ["board.json", form::ARCHIVE] {
        if !want.files.raw.contains_key(file) && !want.files.other.contains_key(file) {
            add(format!("absent: {file}"), 1);
        }
    }
    for (.., fact) in &facts {
        add(
            match fact {
                Fact::Words(w) => format!("words {}", w.part),
                Fact::Event(kind, ..) => format!("steps {kind}"),
            },
            1,
        );
    }
    for (kind, all) in &state.records {
        add(format!("records {kind}"), all.len());
    }
    for ((file, _), line) in state.lines.iter() {
        let folder = file.split('/').next().unwrap_or(file);
        add(format!("lines {folder} {}", line.why), 1);
        if !line.ends {
            add(format!("lines {folder} without an end"), 1);
        }
    }
    let sizes = state.records.values().flat_map(|all| all.values());
    add(
        "bytes of the largest record".into(),
        sizes.map(|r| r.body.len()).max().unwrap_or(0),
    );
    Ok(counts)
}
