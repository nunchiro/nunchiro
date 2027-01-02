//! The old files of a home as records, and back. Pure: nothing is read or written here. It names the lists of the files and
//! the fields that hold a path of a project. It knows no type of the core, so a field that is new to this version stays.
use crate::{
    save::{BODY, short},
    state::Record,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Records = BTreeMap<String, BTreeMap<String, Record>>;
pub(crate) type Document = Map<String, Value>;
const ARCHIVE: &str = "task-archive.jsonl";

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
    pub docs: BTreeMap<String, Document>,
    pub other: BTreeMap<String, Vec<u8>>,
}
impl Files {
    /// The form to compare. An empty list and a missing one mean the same to the app, and lines to send have no order.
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
            if let Some(Value::Array(owed)) = doc.get_mut("owed") {
                owed.sort_by_key(|o| o["id"].to_string());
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
    fn of(paths: BTreeSet<String>, home: &str) -> Self {
        let row = |(i, path): (usize, String)| {
            let home = path == home;
            (format!("p{}", i + 1), Project { home, path })
        };
        Self(paths.into_iter().enumerate().map(row).collect())
    }
    fn find(&self, fits: impl Fn(&str) -> bool) -> Option<String> {
        let found = self.0.iter().find(|(_, p)| fits(&p.path));
        found.map(|(id, _)| id.clone())
    }
    fn path(&self, id: &str) -> Result<&str, String> {
        let known = self.0.get(id).map(|p| p.path.as_str());
        known.ok_or_else(|| "a record names an unknown project".into())
    }
    fn hide(&self, path: &str) -> Result<String, String> {
        if path.starts_with("project:") {
            return Err("a path looks like a stored one".into());
        }
        let rest = |p: &Project| {
            let rest = path.strip_prefix(p.path.as_str())?;
            (rest.is_empty() || rest.starts_with('/')).then_some(rest)
        };
        // A project can stand inside another one: the inner one counts.
        let all = self.0.iter().filter_map(|(id, p)| Some((id, rest(p)?)));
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

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub why: String,
    pub project: Option<String>,
    pub bytes: Vec<u8>,
}
impl Line {
    fn of(bytes: &[u8], why: &str) -> Self {
        let (bytes, why) = match bytes.strip_suffix(b"\n") {
            Some(bytes) => (bytes, why),
            None => (bytes, "tail"),
        };
        Self {
            why: why.into(),
            project: None,
            bytes: bytes.into(),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Owed {
    pub to: String,
    pub line: String,
    pub at: i64,
}
/// Everything that the old files become.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rows {
    pub projects: Projects,
    pub records: Records,
    /// By file and place.
    pub lines: BTreeMap<(String, i64), Line>,
    pub owed: BTreeMap<String, Owed>,
}

fn text(v: &Value, field: &str) -> Result<String, String> {
    let text = v[field].as_str().map(Into::into);
    text.ok_or_else(|| format!("it has no {field}"))
}
fn archived(bytes: &[u8]) -> impl Iterator<Item = (&[u8], Option<Document>)> {
    let all = bytes.split_inclusive(|b| *b == b'\n');
    all.map(|l| (l, serde_json::from_slice(l).ok()))
}
fn known(files: &Files, more: &[String]) -> BTreeSet<String> {
    let mut all: BTreeSet<String> = more.iter().cloned().collect();
    let field = |name| files.docs.get("ledger.json").and_then(|l| l.get(name));
    let list = |name| field(name).and_then(Value::as_array).into_iter().flatten();
    let own = |s: &str| s.to_string();
    all.extend(list("tasks").filter_map(|t| t["place"].as_str()).map(own));
    all.extend(list("hosted").filter_map(Value::as_str).map(own));
    let places = field("places").and_then(Value::as_object);
    all.extend(places.into_iter().flatten().map(|(path, _)| path.clone()));
    let archive = files.other.get(ARCHIVE).map_or(&[][..], Vec::as_slice);
    let lines =
        archived(archive).filter_map(|(_, l)| Some(l?.get("project")?.as_str()?.to_string()));
    all.extend(lines);
    all.remove("");
    all
}

/// `home` is the home folder of the user, `more` are paths of projects that no task or rule names. An error names the file
/// and the position, never a word from it.
pub(crate) fn split(files: &Files, home: &str, more: &[String]) -> Result<Rows, String> {
    let mut rows = Rows {
        projects: Projects::of(known(files, more), home),
        ..Rows::default()
    };
    for (file, fields, lists) in DOCS {
        for (name, value) in files.docs.get(file).into_iter().flatten() {
            if let Some((_, kind, way)) = lists.iter().find(|l| l.0 == name) {
                rows.list(kind, *way, value)
                    .map_err(|e| format!("{file}: {name}{e}"))?;
            } else {
                rows.put(fields, name.clone(), 0, None, value.to_string())
                    .map_err(|e| format!("{file}: {e}"))?;
            }
        }
    }
    for (name, bytes) in &files.other {
        if name != ARCHIVE {
            rows.file(name, bytes)?;
            continue;
        }
        for (i, (line, read)) in archived(bytes).enumerate() {
            let why = if read.is_some() { "ok" } else { "damaged" };
            let path = read.as_ref().and_then(|l| l.get("project")?.as_str());
            let project = path.and_then(|path| rows.projects.find(|p| p == path));
            let line = Line::of(line, why);
            let line = Line { project, ..line };
            rows.lines.insert((name.clone(), i as i64), line);
        }
    }
    Ok(rows)
}
impl Rows {
    fn put(
        &mut self,
        kind: &str,
        key: String,
        place: usize,
        project: Option<String>,
        body: String,
    ) -> Result<(), String> {
        short("a key", &key, 1024)?;
        short("a record", &body, BODY)?;
        let record = Record {
            place: place as i64,
            project,
            body: body.into(),
            n: 0,
        };
        let all = self.records.entry(kind.into()).or_default();
        let old = all.insert(key, record);
        old.map_or(Ok(()), |_| Err("its id stands there twice".into()))
    }
    fn list(&mut self, kind: &str, way: Way, value: &Value) -> Result<(), String> {
        let entries: Vec<(Option<&String>, &Value)> = match value {
            Value::Array(list) => list.iter().map(|v| (None, v)).collect(),
            Value::Object(map) => map.iter().map(|(k, v)| (Some(k), v)).collect(),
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
            let id = path.and_then(|path| self.projects.find(|p| p == path));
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
            (Way::Owed, None) => return self.owe(v),
            _ => return Err("it has an unexpected form".into()),
        };
        self.put(kind, key, place, project, body)
    }
    fn owe(&mut self, v: &Value) -> Result<(), String> {
        let (id, to, line) = (text(v, "id")?, text(v, "to")?, text(v, "line")?);
        let at = v["at"].as_i64().ok_or("it has no time")?;
        // The table has a column for each of these, and none for a field that is new.
        if v.as_object().is_none_or(|v| v.len() != 4) || id.is_empty() {
            return Err("it has an unknown field or no id".into());
        }
        let old = self.owed.insert(id, Owed { to, line, at });
        old.map_or(Ok(()), |_| Err("its id stands there twice".into()))
    }
    /// A plan or a package. One that cannot be read, or whose project is not known, is kept as it is and stops nothing.
    fn file(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let read = std::str::from_utf8(bytes).ok();
        let read = read.filter(|t| serde_json::from_str::<Document>(t).is_ok());
        let plan = |file: &str, end: &str| {
            let found = file.strip_suffix(end)?;
            self.projects.find(|path| hash(path) == found)
        };
        let record = match name.split_once('/') {
            Some(("packages", file)) => {
                let id = file.strip_suffix(".json").filter(|id| !id.is_empty());
                id.map(|id| ("package", id.to_string(), None))
            }
            Some(("roads", file)) => {
                let now = plan(file, ".json").map(|id| ("road", id));
                let old = || plan(file, ".previous.json").map(|id| ("road_previous", id));
                let found = now.or_else(old);
                found.map(|(kind, id)| (kind, id.clone(), Some(id)))
            }
            _ => None,
        };
        if let (Some((kind, key, project)), Some(text)) = (record, read) {
            return self
                .put(kind, key, 0, project, text.into())
                .map_err(|e| format!("{name}: {e}"));
        }
        let why = if read.is_some() { "ok" } else { "damaged" };
        self.lines.insert((name.into(), 0), Line::of(bytes, why));
        Ok(())
    }
}

/// The files that these records were.
pub(crate) fn join(rows: &Rows) -> Result<Files, String> {
    let mut files = Files::default();
    let of = |kind: &str| {
        let all = rows.records.get(kind).into_iter().flatten();
        let mut all: Vec<(&String, &Record)> = all.collect();
        all.sort_by_key(|(_, r)| r.place);
        all
    };
    let read = |r: &Record| {
        serde_json::from_str::<Value>(&r.body).map_err(|_| "a record is no JSON".to_string())
    };
    for (file, fields, lists) in DOCS {
        let mut doc = Document::new();
        for (key, r) in of(fields) {
            doc.insert(key.clone(), read(r)?);
        }
        for (name, kind, way) in lists {
            let (mut map, mut list) = (Document::new(), vec![]);
            for (key, r) in of(kind) {
                let mut v = read(r)?;
                match way {
                    Way::Map => drop(map.insert(key.clone(), v)),
                    Way::Places => drop(map.insert(rows.projects.path(key)?.into(), v)),
                    Way::Hosted => list.push(rows.projects.path(key)?.into()),
                    Way::Tasks => {
                        paths(&mut v, &|path| rows.projects.show(path))?;
                        list.push(v);
                    }
                    Way::Cards | Way::Deleted | Way::Owed => list.push(v),
                }
            }
            if matches!(way, Way::Owed) {
                let owed = rows.owed.iter();
                let owed =
                    owed.map(|(id, o)| json!({"id": id, "to": o.to, "line": o.line, "at": o.at}));
                list.extend(owed);
            }
            if !map.is_empty() {
                doc.insert((*name).into(), map.into());
            } else if !list.is_empty() {
                doc.insert((*name).into(), list.into());
            }
        }
        files.docs.insert(file.into(), doc);
    }
    for (kind, folder, end) in [
        ("package", "packages", ".json"),
        ("road", "roads", ".json"),
        ("road_previous", "roads", ".previous.json"),
    ] {
        for (key, r) in of(kind) {
            let name = match folder {
                "roads" => hash(rows.projects.path(key)?),
                _ => key.clone(),
            };
            let name = format!("{folder}/{name}{end}");
            files.other.insert(name, r.body.as_bytes().into());
        }
    }
    for ((file, _), line) in &rows.lines {
        let all = files.other.entry(file.clone()).or_default();
        all.extend(&line.bytes);
        if line.why != "tail" {
            all.push(b'\n');
        }
    }
    Ok(files)
}
