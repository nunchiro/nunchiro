//! The old files of a home as records, and back. Nothing is read or written here. It names the lists of the files and the
//! fields that hold a path of a project. It knows no type of the core, so a field that is new to this version stays.
use crate::{
    save::{BODY, Tx, short},
    state::{Kind, Line, Record, Send, State},
};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) type Document = Map<String, Value>;
pub(crate) const ARCHIVE: &str = "task-archive.jsonl";
/// A closed task that left the list, whole.
const OLD_TASK: &str = "old_task";

/// How the entries of a list or map become records.
#[derive(Clone, Copy)]
enum Way {
    Tasks,
    Cards,
    /// A deleted card can stand there twice, so its place is part of the key.
    Deleted,
    Map,
    /// The key is the path of a project.
    Places,
    /// A set of paths.
    Hosted,
    Owed,
}
impl Way {
    fn is_map(self) -> bool {
        matches!(self, Way::Map | Way::Places)
    }
}
type Lists = [(&'static str, &'static str, Way)];
/// File, kind of its other fields, and its lists with their kinds. The kinds are described for other readers too: a change
/// here is a change of the format.
const DOCS: [(&str, &str, &Lists); 2] = [
    (
        "ledger.json",
        "ledger",
        &[
            ("tasks", "task", Way::Tasks),
            ("places", "place", Way::Places),
            ("hosted", "hosted", Way::Hosted),
            ("take_state", "take", Way::Map),
            ("owed", "", Way::Owed),
        ],
    ),
    (
        "board.json",
        "board",
        &[
            ("manual", "card", Way::Cards),
            ("deleted", "deleted", Way::Deleted),
            ("seen", "seen", Way::Map),
            ("held", "held", Way::Map),
            ("resolved", "resolved", Way::Map),
            ("done_at", "done_at", Way::Map),
            ("item_meta", "item_meta", Way::Map),
        ],
    ),
];

/// What the old files hold. All other files keep their bytes, by their path below the home.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Files {
    /// The documents as they stand on the disk.
    pub raw: BTreeMap<String, Vec<u8>>,
    pub docs: BTreeMap<String, Document>,
    pub other: BTreeMap<String, Vec<u8>>,
}
impl Files {
    /// The form to compare. An empty list and a missing one mean the same to the app.
    pub fn trimmed(mut self) -> Self {
        for (file, _, lists) in DOCS {
            let Some(doc) = self.docs.get_mut(file) else {
                continue;
            };
            for (name, ..) in lists {
                if doc.get(*name).is_some_and(empty) {
                    doc.remove(*name);
                }
            }
        }
        self.docs.retain(|_, doc| !doc.is_empty());
        self.other.retain(|n, b| n != ARCHIVE || !b.is_empty());
        self
    }
}
fn empty(v: &Value) -> bool {
    v.as_array().is_some_and(Vec::is_empty) || v.as_object().is_some_and(Map::is_empty)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Project {
    pub home: bool,
    pub path: String,
}
/// By their id. A path inside a project is stored as `project:<id>/<rest>`, so a moved project changes one row.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Projects(pub BTreeMap<String, Project>);
impl Projects {
    pub fn load(db: &Connection) -> rusqlite::Result<Self> {
        let sql = "SELECT id, kind = 'home', coalesce(path, last_path) FROM project";
        let mut sql = db.prepare(sql)?;
        let all = sql.query_map([], |r| {
            let (home, path) = (r.get(1)?, r.get(2)?);
            Ok((r.get(0)?, Project { home, path }))
        })?;
        Ok(Self(all.collect::<Result<_, _>>()?))
    }
    pub fn write(&self, t: &Connection, old: &Self) -> rusqlite::Result<()> {
        let sql = "INSERT INTO project VALUES (?1, ?2, ?3, ?3)
                   ON CONFLICT (id) DO UPDATE SET path = excluded.path, last_path = excluded.path";
        for (id, p) in &self.0 {
            if old.0.get(id) != Some(p) {
                let kind = if p.home { "home" } else { "folder" };
                t.execute(sql, params![id, kind, p.path])?;
            }
        }
        Ok(())
    }
    /// An id is never given twice, because no project is ever removed.
    fn know(&mut self, paths: BTreeSet<String>, home: &str) {
        let number = |id: &String| id.strip_prefix('p')?.parse::<u64>().ok();
        let mut last = self.0.keys().filter_map(number).max().unwrap_or(0);
        for path in paths {
            if !path.is_empty() && self.find(|p| p == path).is_none() {
                last += 1;
                let home = path == home;
                self.0.insert(format!("p{last}"), Project { home, path });
            }
        }
    }
    fn find(&self, fits: impl Fn(&str) -> bool) -> Option<String> {
        let found = self.0.iter().find(|(_, p)| fits(&p.path));
        found.map(|(id, _)| id.clone())
    }
    fn id(&self, path: &str) -> Option<String> {
        self.find(|p| p == path)
    }
    fn path(&self, id: &str) -> Result<&str, String> {
        let known = self.0.get(id).map(|p| p.path.as_str());
        known.ok_or_else(|| "a record names an unknown project".into())
    }
    fn hide(&self, path: &str) -> Result<String, String> {
        if path.starts_with("project:") {
            return Err("a path looks like a stored one".into());
        }
        // A project can stand inside another one: the inner one counts.
        let all = self.0.iter();
        let all = all.filter_map(|(id, p)| Some((id, below(path, &p.path)?)));
        let inner = all.min_by_key(|(_, rest)| rest.len());
        Ok(inner.map_or_else(|| path.into(), |(id, rest)| format!("project:{id}{rest}")))
    }
    fn show(&self, stored: &str) -> Result<String, String> {
        let Some(stored) = stored.strip_prefix("project:") else {
            return Ok(stored.into());
        };
        let (id, rest) = stored.split_at(stored.find('/').unwrap_or(stored.len()));
        Ok(format!("{}{rest}", self.path(id)?))
    }
}
/// The rest of a path after a folder that holds it, or that it is.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}
/// The name of a plan file is the hash of its project's path.
fn hash(path: &str) -> String {
    let digest = Sha256::digest(path.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
/// The fields of a task that follow a moved project.
fn paths(task: &mut Value, f: &dyn Fn(&str) -> Result<String, String>) -> Result<(), String> {
    let go = |v: Option<&mut Value>| {
        if let Some(Value::String(s)) = v {
            *s = f(s)?;
        }
        Ok::<(), String>(())
    };
    go(task.get_mut("place"))?;
    go(task.pointer_mut("/ready/worktree"))?;
    let trees = task.get_mut("worktrees").and_then(Value::as_array_mut);
    for tree in trees.into_iter().flatten() {
        go(Some(tree))?;
    }
    let seats = task.get_mut("seats").and_then(Value::as_array_mut);
    for seat in seats.into_iter().flatten() {
        go(seat.get_mut("worktree"))?;
    }
    Ok(())
}

impl Line {
    fn of(bytes: &[u8], why: &str) -> Self {
        let end = bytes.strip_suffix(b"\n");
        Self {
            why: why.into(),
            ends: end.is_some(),
            project: None,
            bytes: end.unwrap_or(bytes).into(),
        }
    }
}

fn text(v: &Value, field: &str) -> Result<String, String> {
    let text = v[field].as_str().map(Into::into);
    text.ok_or_else(|| format!("it has no {field}"))
}
/// The lines of the archive, each with its line end, and what they say.
pub(crate) fn archived(bytes: &[u8]) -> impl Iterator<Item = (&[u8], Option<Document>)> {
    let all = bytes.split_inclusive(|b| *b == b'\n');
    all.map(|l| (l, serde_json::from_slice(l).ok()))
}
/// Every path of a project that the ledger names.
fn named(ledger: &Document) -> BTreeSet<String> {
    let list = |name| ledger.get(name).and_then(Value::as_array);
    let tasks = list("tasks").into_iter().flatten();
    let hosted = list("hosted").into_iter().flatten();
    let all = tasks.map(|t| &t["place"]).chain(hosted);
    let all = all.filter_map(Value::as_str).map(String::from);
    let places = ledger.get("places").and_then(Value::as_object);
    all.chain(places.into_iter().flatten().map(|(path, _)| path.clone()))
        .collect()
}

/// The records of one document.
struct Parts<'a> {
    projects: &'a Projects,
    records: BTreeMap<String, Kind>,
    sends: BTreeMap<String, Send>,
}
impl<'a> Parts<'a> {
    fn of(file: &str, doc: &Document, projects: &'a Projects) -> Result<Self, String> {
        let mut parts = Self {
            projects,
            records: BTreeMap::new(),
            sends: BTreeMap::new(),
        };
        let (fields, lists) = shape(file)?;
        for (name, value) in doc {
            if let Some((_, kind, way)) = lists.iter().find(|l| l.0 == name) {
                parts
                    .list(kind, *way, value)
                    .map_err(|e| format!("{file}: {name}{e}"))?;
            } else {
                parts
                    .put(fields, name.clone(), 0, None, value.to_string())
                    .map_err(|e| format!("{file}: {e}"))?;
            }
        }
        Ok(parts)
    }
    fn put(
        &mut self,
        kind: &str,
        key: String,
        place: usize,
        project: Option<String>,
        body: String,
    ) -> Result<(), String> {
        let all = self.records.entry(kind.into()).or_default();
        let old = all.insert(key.clone(), record(&key, place, project, &body)?);
        old.map_or(Ok(()), |_| Err("its id stands there twice".into()))
    }
    fn list(&mut self, kind: &str, way: Way, value: &Value) -> Result<(), String> {
        let entries: Vec<(Option<&String>, &Value)> = match value {
            Value::Array(list) if !way.is_map() => list.iter().map(|v| (None, v)).collect(),
            Value::Object(map) if way.is_map() => map.iter().map(|(k, v)| (Some(k), v)).collect(),
            _ => return Err(" has an unexpected form".into()),
        };
        for (i, (key, v)) in entries.into_iter().enumerate() {
            self.entry(kind, way, i, key, v)
                .map_err(|e| format!(", entry {}: {e}", i + 1))?;
        }
        Ok(())
    }
    fn entry(
        &mut self,
        kind: &str,
        way: Way,
        i: usize,
        key: Option<&String>,
        v: &Value,
    ) -> Result<(), String> {
        let project = |path: Option<&str>| {
            let id = path.and_then(|path| self.projects.id(path));
            id.ok_or_else(|| "it names no project".to_string())
        };
        let (key, place, project, body) = match (way, key) {
            (Way::Map, Some(key)) => (key.clone(), 0, None, v.to_string()),
            (Way::Places, Some(path)) => {
                let id = project(Some(path))?;
                (id.clone(), 0, Some(id), v.to_string())
            }
            (Way::Hosted, None) => {
                let id = project(v.as_str())?;
                (id.clone(), i, Some(id), "true".into())
            }
            (Way::Cards, None) => (text(v, "id")?, i, None, v.to_string()),
            (Way::Deleted, None) => {
                let id = text(&v["card"], "id")?;
                (format!("{id}@{i}"), i, None, v.to_string())
            }
            (Way::Tasks, None) => {
                // A card of the Board alone has an empty path.
                let id = project(v["place"].as_str()).ok();
                let mut v = v.clone();
                paths(&mut v, &|path| self.projects.hide(path))?;
                (text(&v, "id")?, i, id, v.to_string())
            }
            (Way::Owed, None) => return self.owe(i, v),
            _ => return Err("it has an unexpected form".into()),
        };
        self.put(kind, key, place, project, body)
    }
    fn owe(&mut self, i: usize, v: &Value) -> Result<(), String> {
        let (id, dest, body) = (text(v, "id")?, text(v, "to")?, text(v, "line")?);
        let due = v["at"].as_i64().ok_or("it has no time")?;
        // The table has a column for each of these, and none for a field that is new.
        if v.as_object().is_none_or(|v| v.len() != 4) || id.is_empty() {
            return Err("it has an unknown field or no id".into());
        }
        let (kind, held) = (LEGACY.into(), false);
        let send = Send {
            place: i as i64,
            kind,
            dest,
            body,
            due,
            held,
        };
        let old = self.sends.insert(id, send);
        old.map_or(Ok(()), |_| Err("its id stands there twice".into()))
    }
}
const LEGACY: &str = "legacy";
fn shape(file: &str) -> Result<(&'static str, &'static Lists), String> {
    let found = DOCS.iter().find(|d| d.0 == file);
    let found = found.map(|(_, fields, lists)| (*fields, *lists));
    found.ok_or_else(|| "no such document".into())
}
fn record(key: &str, place: usize, project: Option<String>, body: &str) -> Result<Record, String> {
    short("a key", key, 1024)?;
    short("a record", body, BODY)?;
    Ok(Record {
        place: place as i64,
        project,
        body: body.into(),
        n: 0,
    })
}

/// `home` is the home folder of the user, `more` are paths of projects that no task or rule names. An error names the file
/// and the position, never a word from it.
pub(crate) fn split(files: &Files, home: &str, more: &[String]) -> Result<State, String> {
    let mut known: BTreeSet<String> = more.iter().cloned().collect();
    known.extend(files.docs.get("ledger.json").map(named).unwrap_or_default());
    let archive = files.other.get(ARCHIVE).map_or(&[][..], Vec::as_slice);
    let project = |l: &Document| Some(l.get("project")?.as_str()?.to_string());
    known.extend(archived(archive).filter_map(|(_, l)| project(&l?)));
    let mut projects = Projects::default();
    projects.know(known, home);
    let (mut records, mut sends) = (BTreeMap::<String, Kind>::new(), BTreeMap::new());
    for (file, doc) in &files.docs {
        let parts = Parts::of(file, doc, &projects)?;
        records.extend(parts.records);
        sends.extend(parts.sends);
    }
    let mut lines = BTreeMap::new();
    for (name, bytes) in files.other.iter().filter(|(name, _)| *name != ARCHIVE) {
        match one_file(&projects, name, bytes) {
            Ok((kind, key, project, text)) => {
                let record = record(&key, 0, project, text).map_err(|e| format!("{name}: {e}"))?;
                records.entry(kind.into()).or_default().insert(key, record);
            }
            Err(line) => drop(lines.insert((name.clone(), 0), line)),
        }
    }
    for (i, (line, read)) in archived(archive).enumerate() {
        let line = Line::of(line, if read.is_some() { "ok" } else { "damaged" });
        let project = read.as_ref().and_then(project);
        let project = project.and_then(|path| projects.id(&path));
        lines.insert((ARCHIVE.into(), i as i64), Line { project, ..line });
    }
    let records = records.into_iter().filter(|(_, all)| !all.is_empty());
    Ok(State {
        records: records.map(|(kind, all)| (kind, all.into())).collect(),
        projects: projects.into(),
        sends: sends.into(),
        lines: lines.into(),
        ..State::default()
    })
}
type OneFile<'a> = (&'static str, String, Option<String>, &'a str);
/// A plan or a package. One that cannot be read, or whose project is not known, is kept as it is and stops nothing.
fn one_file<'a>(projects: &Projects, name: &str, bytes: &'a [u8]) -> Result<OneFile<'a>, Line> {
    let read = std::str::from_utf8(bytes).ok();
    let read = read.filter(|t| serde_json::from_str::<Document>(t).is_ok());
    let plan = |file: &str, end: &str| {
        let found = file.strip_suffix(end)?;
        projects.find(|path| hash(path) == found)
    };
    let record = match name.split_once('/') {
        Some(("packages", file)) => {
            let id = file.strip_suffix(".json").filter(|id| !id.is_empty());
            id.map(|id| ("package", id.to_string(), None))
        }
        Some(("roads", file)) => {
            let now = plan(file, ".json").map(|id| (road(false), id));
            let old = || plan(file, ".previous.json").map(|id| (road(true), id));
            let found = now.or_else(old);
            found.map(|(kind, id)| (kind, id.clone(), Some(id)))
        }
        _ => None,
    };
    match (record, read) {
        (Some((kind, key, project)), Some(text)) => Ok((kind, key, project, text)),
        (_, Some(_)) => Err(Line::of(bytes, "unknown")),
        (_, None) => Err(Line::of(bytes, "damaged")),
    }
}
fn road(previous: bool) -> &'static str {
    if previous { "road_previous" } else { "road" }
}

/// The files that these records were.
pub(crate) fn join(state: &State) -> Result<Files, String> {
    let mut files = Files::default();
    for (file, ..) in DOCS {
        let doc = state.fields(file)?;
        files.docs.insert(file.into(), doc);
    }
    for (kind, folder, end) in [
        ("package", "packages", ".json"),
        ("road", "roads", ".json"),
        ("road_previous", "roads", ".previous.json"),
    ] {
        for (key, r) in state.list(kind) {
            let name = match folder {
                "roads" => hash(state.projects.path(key)?),
                _ => key.into(),
            };
            let name = format!("{folder}/{name}{end}");
            files.other.insert(name, r.body.as_bytes().into());
        }
    }
    for ((file, _), line) in state.lines.iter() {
        let all = files.other.entry(file.clone()).or_default();
        all.extend(&line.bytes);
        if line.ends {
            all.push(b'\n');
        }
    }
    Ok(files)
}
fn read(r: &Record) -> Result<Value, String> {
    serde_json::from_str(&r.body).map_err(|_| "a record is no JSON".to_string())
}

/// The old files as the code of the core knows them, with normal paths.
impl State {
    fn fields(&self, file: &str) -> Result<Document, String> {
        let (fields, lists) = shape(file)?;
        let mut doc = Document::new();
        for (key, r) in self.list(fields) {
            doc.insert(key.into(), read(r)?);
        }
        for (name, kind, way) in lists {
            let (mut map, mut list) = (Document::new(), vec![]);
            for (key, r) in self.list(kind) {
                let mut v = read(r)?;
                match way {
                    Way::Map => drop(map.insert(key.into(), v)),
                    Way::Places => drop(map.insert(self.projects.path(key)?.into(), v)),
                    Way::Hosted => list.push(self.projects.path(key)?.into()),
                    Way::Tasks => {
                        paths(&mut v, &|path| self.projects.show(path))?;
                        list.push(v);
                    }
                    Way::Cards | Way::Deleted | Way::Owed => list.push(v),
                }
            }
            if matches!(way, Way::Owed) {
                let owed = self
                    .sends
                    .iter()
                    .filter(|(_, s)| s.kind == LEGACY && !s.held);
                let mut owed: Vec<_> = owed.collect();
                owed.sort_by_key(|(_, s)| s.place);
                let row = |(id, s): (&String, &Send)| json!({"id": id, "to": s.dest, "line": s.body, "at": s.due});
                list.extend(owed.into_iter().map(row));
            }
            let all: Value = if way.is_map() {
                map.into()
            } else {
                list.into()
            };
            if !doc.is_empty() || !empty(&all) {
                doc.insert((*name).into(), all);
            }
        }
        Ok(doc)
    }
    /// The whole `ledger.json` or `board.json`; none when nothing of it is stored. What a restored store holds back is not
    /// in `owed`.
    pub fn document(&self, file: &str) -> Result<Option<Value>, String> {
        let doc = self.fields(file)?;
        Ok((!doc.is_empty()).then_some(doc.into()))
    }
    /// The text of the plan of a project, or of the one before it. An error: the old file was damaged, its bytes are kept.
    pub fn plan(&self, project: &str, previous: bool) -> Result<Option<Arc<str>>, String> {
        let id = self.projects.id(project).unwrap_or_default();
        let end = if previous { ".previous.json" } else { ".json" };
        self.text(road(previous), &id, format!("roads/{}{end}", hash(project)))
    }
    /// All plans by the path of their old file. A damaged one has its bytes.
    pub fn plan_files(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut files = join(self)?.other;
        files.retain(|name, _| name.starts_with("roads/"));
        Ok(files)
    }
    /// An error: the old file was damaged, so it is not empty and must not be written over.
    pub fn package(&self, task: &str) -> Result<Option<Arc<str>>, String> {
        self.text("package", task, format!("packages/{task}.json"))
    }
    fn text(&self, kind: &str, key: &str, file: String) -> Result<Option<Arc<str>>, String> {
        let found = self.get(kind, key).map(|r| r.body.clone());
        let damaged = |l: &Line| l.why == "damaged";
        if found.is_none() && self.lines.get(&(file, 0)).is_some_and(damaged) {
            return Err("this file was damaged when the tasks moved to the database".into());
        }
        Ok(found)
    }
    /// The closed tasks that left the list, whole, in the order in which they left it.
    pub fn old_tasks(&self) -> Result<Vec<Value>, String> {
        let all = self.list(OLD_TASK).into_iter().map(|(_, r)| {
            let mut task = read(r)?;
            paths(&mut task, &|path| self.projects.show(path))?;
            Ok(task)
        });
        all.collect()
    }
}
impl Tx<'_> {
    fn know(&mut self, paths: BTreeSet<String>) {
        let known = |path: &String| path.is_empty() || self.projects.id(path).is_some();
        if !paths.iter().all(known) {
            let home = std::env::var("HOME").unwrap_or_default();
            Arc::make_mut(&mut self.next.projects).know(paths, &home);
        }
    }
    /// Stores the whole new document. Only what differs becomes a change.
    pub fn set_document(&mut self, file: &str, new: &Value) -> Result<(), String> {
        self.step(|t| {
            let doc = new.as_object().ok_or("the document is no object")?;
            if file == "ledger.json" {
                t.know(named(doc));
            }
            let projects = t.projects.clone();
            let mut parts = Parts::of(file, doc, &projects)?;
            let (fields, lists) = shape(file)?;
            let lists = lists.iter().map(|(_, kind, way)| (*kind, Some(*way)));
            for (kind, way) in lists.chain([(fields, None)]) {
                let new = parts.records.remove(kind).unwrap_or_default();
                t.set_kind(kind, way, new)?;
            }
            if file == "ledger.json" {
                t.set_owed(parts.sends)?;
            }
            Ok(())
        })
    }
    /// What is held after a restore and the promises of other kinds stay.
    fn set_owed(&mut self, new: BTreeMap<String, Send>) -> Result<(), String> {
        let old = self.sends.clone();
        let other = old.iter().filter(|(_, s)| s.kind != LEGACY || s.held);
        let mut all: BTreeMap<String, Send> = other.map(|(k, s)| (k.clone(), s.clone())).collect();
        let mut new: Vec<(String, Send)> = new.into_iter().collect();
        new.sort_by_key(|(_, s)| s.place);
        let was = new.iter().map(|(id, _)| old.get(id).map(|s| s.place));
        let places = places(was.collect(), old.values().map(|s| s.place).min());
        for ((id, send), place) in new.into_iter().zip(places) {
            // The app promises it anew, so one that was held with this id is sent after all.
            all.insert(id, Send { place, ..send });
        }
        if all != *old {
            self.next.sends = all.into();
        }
        Ok(())
    }
    fn set_kind(&mut self, kind: &str, way: Option<Way>, mut new: Kind) -> Result<(), String> {
        let old = self.records.get(kind).cloned().unwrap_or_default();
        if matches!(way, Some(Way::Tasks | Way::Cards | Way::Hosted)) {
            keep_places(&old, &mut new);
        }
        for key in old.keys().filter(|key| !new.contains_key(*key)) {
            self.edit(kind, key, None)?;
        }
        for (key, mut r) in new {
            if let Some(old) = old.get(&key) {
                // The order of the fields means nothing.
                if old.body != r.body && read(old)? == read(&r)? {
                    r.body = old.body.clone();
                }
                r.n = old.n;
                if *old == r {
                    continue;
                }
            }
            self.edit(kind, &key, Some(r))?;
        }
        Ok(())
    }
    fn set_text(
        &mut self,
        kind: &str,
        key: &str,
        project: Option<String>,
        text: Option<String>,
    ) -> Result<(), String> {
        let Some(text) = text else {
            return self.edit(kind, key, None);
        };
        serde_json::from_str::<Document>(&text).map_err(|_| "the text is no JSON object")?;
        let record = record(key, 0, project, &text)?;
        self.edit(kind, key, Some(record))
    }
    /// The plan of a project by its path; none removes it.
    pub fn set_plan(
        &mut self,
        project: &str,
        previous: bool,
        text: Option<String>,
    ) -> Result<(), String> {
        self.step(|t| {
            t.know([project.to_string()].into());
            let id = t.projects.id(project).ok_or("a plan needs a project")?;
            t.set_text(road(previous), &id, Some(id.clone()), text)
        })
    }
    pub fn set_package(&mut self, task: &str, text: Option<String>) -> Result<(), String> {
        self.step(|t| t.set_text("package", task, None, text))
    }
    /// A task that leaves the list, with its last content. It stays whole.
    pub fn keep_task(&mut self, task: &Value) -> Result<(), String> {
        self.step(|t| {
            let created = task["created"].as_u64().ok_or("it has no time")?;
            let key = format!("{}@{created}", text(task, "id")?);
            let place = task["place"].as_str().unwrap_or_default();
            t.know([place.to_string()].into());
            let project = t.projects.id(place);
            let mut task = task.clone();
            paths(&mut task, &|path| t.projects.hide(path))?;
            let last = t.list(OLD_TASK).last().map_or(0, |(_, r)| r.place + 1);
            let record = record(&key, last as usize, project, &task.to_string())?;
            t.edit(OLD_TASK, &key, Some(record))
        })
    }
    /// A project has a new path, with everything below it. False: it is not known, or something is known at the new path
    /// already, so the records must be joined by the caller.
    pub fn move_project(&mut self, from: &str, to: &str) -> Result<bool, String> {
        self.step(|t| {
            let all = t.projects.0.iter();
            let moved = all.filter_map(|(id, p)| {
                let rest = below(&p.path, from)?;
                Some((id.clone(), format!("{to}{rest}")))
            });
            let moved: Vec<(String, String)> = moved.collect();
            let taken = moved.iter().any(|(_, path)| t.projects.id(path).is_some());
            if t.projects.id(from).is_none() || taken || to.is_empty() {
                return Ok(false);
            }
            let projects = Arc::make_mut(&mut t.next.projects);
            for (id, path) in moved {
                if let Some(p) = projects.0.get_mut(&id) {
                    p.path = path;
                }
            }
            Ok(true)
        })
    }
}
fn keep_places(old: &Kind, new: &mut Kind) {
    let mut order: Vec<(&String, &mut Record)> = new.iter_mut().collect();
    order.sort_by_key(|(_, r)| r.place);
    let was = order.iter().map(|(key, _)| old.get(*key).map(|r| r.place));
    let places = places(was.collect(), old.values().map(|r| r.place).min());
    for ((_, r), place) in order.into_iter().zip(places) {
        r.place = place;
    }
}
/// The places of a new list in its order, from the old place of each entry and the lowest old one. As many as possible
/// stay, so that a removed entry changes no other one.
fn places(was: Vec<Option<i64>>, lowest: Option<i64>) -> Vec<i64> {
    let mut last: Option<i64> = None;
    let next = |was: Option<i64>| {
        let place = match (was, last) {
            (Some(was), None) => was,
            (Some(was), Some(last)) if was > last => was,
            (_, Some(last)) => last + 1,
            (None, None) => lowest.map_or(0, |l| l - 1),
        };
        last = Some(place);
        place
    };
    was.into_iter().map(next).collect()
}
