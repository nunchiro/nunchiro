//! One ordered plan per registered project. Tasks never write this file.
use super::{Task, store};
pub(super) use crate::sessions::worktrees::road_project;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Extra = BTreeMap<String, Value>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Road {
    v: u32,
    stages: Vec<Stage>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stage {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    goal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    cards: Vec<Card>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Card {
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    not_now: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(flatten)]
    extra: Extra,
}

fn key(t: &Task) -> String {
    format!("{}@{}", t.id, t.created)
}

fn task_key(id: &str) -> bool {
    let number = |s: &str| s.parse::<u64>().is_ok_and(|n| n.to_string() == s);
    id.strip_prefix('t')
        .and_then(|s| s.split_once('@'))
        .is_some_and(|(n, at)| number(n) && number(at))
}

fn idea_key(id: &str) -> bool {
    id.starts_with('i')
        && (2..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn text(s: &str, max: usize, required: bool) -> bool {
    (!required || !s.trim().is_empty())
        && s.chars().count() <= max
        && !s.chars().any(char::is_control)
}

impl Road {
    fn cards(&self) -> impl Iterator<Item = &Card> {
        self.stages.iter().flat_map(|s| &s.cards)
    }

    fn validate(&self) -> Result<(), String> {
        self.validate_for(false)
    }

    fn validate_for(&self, history: bool) -> Result<(), String> {
        if self.v != 1 {
            return Err(format!("unsupported road version {}", self.v));
        }
        let mut names = BTreeSet::new();
        let mut kinds = BTreeSet::new();
        if self.stages.len() > 20 {
            return Err("a road holds at most 20 stages".into());
        }
        for (i, stage) in self.stages.iter().enumerate() {
            if !names.insert(&stage.name)
                || !text(&stage.name, 64, true)
                || stage.goal.as_ref().is_some_and(|g| !text(g, 200, false))
                || stage.kind.as_deref().is_some_and(|k| {
                    !kinds.insert(k)
                        || !(k == "safety" || k == "later" && i + 1 == self.stages.len())
                })
            {
                return Err("invalid stage name, goal, kind or position".into());
            }
        }
        let mut ids = BTreeSet::new();
        for c in self.cards() {
            let idea = idea_key(&c.id);
            if !ids.insert(&c.id)
                || c.id.len() > 64
                || !(idea || task_key(&c.id))
                || !text(&c.title, 200, true)
                || c.by.as_ref().is_some_and(|s| !text(s, 128, false))
                || c.not_now.as_ref().is_some_and(|s| !text(s, 400, true))
                || c.note.as_ref().is_some_and(|s| {
                    !idea
                        || s.chars().count() > 200
                        || s.split('\n').count() > 2
                        || s.split('\n').any(|l| !text(l, 200, false))
                })
            {
                return Err("invalid road card or repeated ID".into());
            }
        }
        if ids.len() > 100 {
            return Err("Road full (100 cards). Remove a card to make room.".into());
        }
        for c in self.cards() {
            let mut seen = BTreeSet::new();
            let endpoint = |k: &String| ids.contains(k) || history && (idea_key(k) || task_key(k));
            if c.needs.len() > 8 || c.needs.iter().any(|k| !endpoint(k) || !seen.insert(k)) {
                return Err("needs must name up to eight distinct cards on this road".into());
            }
        }
        self.order(&[])
    }

    // Include unplaced intermediates. Missing short IDs never resolve to a historical card.
    fn graph(&self, tasks: &[&Task]) -> BTreeMap<String, BTreeSet<String>> {
        let mut graph = BTreeMap::<_, BTreeSet<_>>::new();
        for c in self.cards() {
            graph
                .entry(c.id.clone())
                .or_default()
                .extend(c.needs.iter().cloned());
        }
        for t in tasks {
            for id in &t.after {
                if let Some(b) = tasks.iter().find(|b| b.id == *id) {
                    graph.entry(key(t)).or_default().insert(key(b));
                }
            }
        }
        graph
    }

    fn order(&self, tasks: &[&Task]) -> Result<(), String> {
        let mut graph = self.graph(tasks);
        while !graph.is_empty() {
            let n = graph.len();
            let keys = graph.keys().cloned().collect::<BTreeSet<_>>();
            graph.retain(|_, edges| edges.iter().any(|e| keys.contains(e)));
            if graph.len() == n {
                return Err("road order conflicts with a wait or contains a cycle".into());
            }
        }
        Ok(())
    }

    /// Refuses only a conflict or cycle involving `start` (an unrelated older conflict stays allowed).
    fn cycle_through(&self, start: &str, tasks: &[&Task]) -> Result<(), String> {
        let graph = self.graph(tasks);
        let mut stack: Vec<&str> = graph
            .get(start)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if id == start {
                return Err("road order conflicts with a wait or contains a cycle".into());
            }
            if seen.insert(id) {
                stack.extend(graph.get(id).into_iter().flatten().map(String::as_str));
            }
        }
        Ok(())
    }
}

fn file(home: &Path, place: &Path) -> PathBuf {
    use sha2::Digest;
    use std::os::unix::ffi::OsStrExt;
    let digest = sha2::Sha256::digest(place.as_os_str().as_bytes());
    let hash: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    home.join("roads").join(format!("{hash}.json"))
}

fn decode(bytes: &[u8]) -> Result<Road, String> {
    decode_for(bytes, false)
}

fn decode_for(bytes: &[u8], history: bool) -> Result<Road, String> {
    if bytes.len() as u64 > store::READ_MAX {
        return Err("road exceeds 1 MiB".into());
    }
    let mut road: Road = serde_json::from_slice(bytes).map_err(|e| format!("road: {e}"))?;
    for card in road.stages.iter_mut().flat_map(|s| &mut s.cards) {
        card.extra.remove("end");
        card.extra.remove("ended_at");
        card.extra.remove("parent");
    }
    road.validate_for(history)?;
    Ok(road)
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match path.parent().unwrap().symlink_metadata() {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err("invalid roads directory".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    match store::read_regular(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("road: {e}")),
    }
}

fn load(path: &Path) -> Result<Option<(Vec<u8>, Road)>, String> {
    let active = read(path)?;
    if let Some(previous) = read(&path.with_extension("previous.json"))? {
        if active.is_none() {
            return Err("road missing, retry for automatic recovery".into());
        }
        decode(&previous)?;
    }
    active.map(|b| decode(&b).map(|r| (b, r))).transpose()
}

fn encode(road: &Road) -> Result<Vec<u8>, String> {
    road.validate()?;
    let bytes = serde_json::to_vec(road).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > store::READ_MAX {
        return Err("road exceeds 1 MiB".into());
    }
    Ok(bytes)
}

fn save(path: &Path, old: Option<&[u8]>, road: &Road) -> Result<(), String> {
    let bytes = encode(road)?;
    store::private_dir(path.parent().unwrap())?;
    if load(path)?.as_ref().map(|(b, _)| b.as_slice()) != old {
        return Err("road changed, read it again".into());
    }
    let prev = path.with_extension("previous.json");
    if let Some(old) = old {
        store::atomic_write(&prev, old)?;
        if read(path)?.as_deref() != Some(old) {
            return Err("road changed while saving".into());
        }
    }
    let saved = store::atomic_write(path, &bytes);
    crate::machines::roads::touch(); // also after an error: it can come after the rename
    saved?;
    if old.is_none()
        && let Err(e) = store::write_new(&prev, &bytes, Some(&mut false))
    {
        eprintln!("road copy: {e}");
    }
    Ok(())
}

impl Road {
    fn stage(&self, name: &str) -> Result<usize, String> {
        self.stages
            .iter()
            .position(|s| s.name == name)
            .ok_or_else(|| format!("stage not found: {name}"))
    }

    fn later(&self) -> Option<usize> {
        self.stages
            .iter()
            .position(|s| s.kind.as_deref() == Some("later"))
    }

    fn unplaced(&mut self) -> &mut Vec<Card> {
        let i = self.later().unwrap_or_else(|| {
            let mut name = "Later".to_string();
            for n in 2.. {
                if self.stage(&name).is_err() {
                    break;
                }
                name = format!("Later {n}");
            }
            self.stages.push(Stage {
                name,
                kind: Some("later".into()),
                ..Stage::default()
            });
            self.stages.len() - 1
        });
        &mut self.stages[i].cards
    }

    // Edits are applied to an unpublished read. Discard the whole read on any error.
    fn edit(&mut self, words: &[&str], tasks: &[&Task]) -> Result<Option<String>, String> {
        let words = self.expected(words)?;
        let created = match words {
            ["stage", "add", name, tail @ ..] => {
                let kind = match tail {
                    [] => None,
                    ["--kind", k] => Some((*k).to_owned()),
                    _ => return Err("use --kind later or --kind safety".into()),
                };
                let i = self.later().unwrap_or(self.stages.len());
                self.stages.insert(
                    i,
                    Stage {
                        name: (*name).into(),
                        kind,
                        ..Stage::default()
                    },
                );
                None
            }
            ["stage", "rename", name, new] => {
                let i = self.stage(name)?;
                self.stages[i].name = (*new).into();
                None
            }
            ["stage", "goal", name, goal] => {
                let i = self.stage(name)?;
                self.stages[i].goal = Some((*goal).into());
                None
            }
            ["stage", "move", name, tail @ ..] => {
                let from = self.stage(name)?;
                let to = match tail {
                    ["--before", target] if name != target => self.stage(target)?,
                    ["--end"] if self.later() == Some(from) => return Ok(None),
                    ["--end"] => self.later().unwrap_or(self.stages.len()),
                    _ => return Err("choose --end or --before another stage".into()),
                };
                if self.later() == Some(from) {
                    return Err("Later stays last".into());
                }
                let stage = self.stages.remove(from);
                self.stages.insert(to - usize::from(from < to), stage);
                None
            }
            ["stage", "delete", name] => {
                let i = self.stage(name)?;
                if self.later() == Some(i) && !self.stages[i].cards.is_empty() {
                    return Err("move the cards out of Later first".into());
                }
                let stage = self.stages.remove(i);
                if !stage.cards.is_empty() {
                    self.unplaced().extend(stage.cards);
                }
                None
            }
            _ => self.edit_card(words, tasks)?,
        };
        self.validate()?;
        Ok(created)
    }
}

impl Road {
    fn find(&self, id: &str) -> Result<(usize, usize), String> {
        let mut found = None;
        for (s, stage) in self.stages.iter().enumerate() {
            for (i, c) in stage.cards.iter().enumerate() {
                if (c.id == id || c.id.split_once('@').is_some_and(|(short, _)| short == id))
                    && found.replace((s, i)).is_some()
                {
                    return Err("ambiguous ID, use the dated key".into());
                }
            }
        }
        found.ok_or_else(|| format!("card not found: {id}"))
    }

    fn add(&mut self, mut card: Card, dest: &[&str]) -> Result<(), String> {
        match dest {
            [] => self.unplaced().push(card),
            [name] => {
                let s = self.stage(name)?;
                card.by = Some("user".into());
                self.stages[s].cards.push(card);
            }
            _ => return Err("choose one stage".into()),
        }
        Ok(())
    }

    fn move_card(&mut self, id: &str, name: &str, dest: &[&str], lead: bool) -> Result<(), String> {
        let (s, i) = self.find(id)?;
        let card = &self.stages[s].cards[i];
        if lead && (card.not_now.is_some() || !matches!(card.by.as_deref(), None | Some("lead"))) {
            return Err("only the user can move this card".into());
        }
        let to = self.stage(name)?;
        let at = match dest {
            ["--before", target] => {
                let anchor = self.find(target)?;
                if anchor.0 != to || anchor == (s, i) {
                    return Err("choose another card in the destination stage".into());
                }
                anchor.1
            }
            ["--end"] => self.stages[to].cards.len(),
            _ => return Err("choose --before ID or --end".into()),
        };
        let mut c = self.stages[s].cards.remove(i);
        c.by = Some(if lead { "lead" } else { "user" }.into());
        self.stages[to]
            .cards
            .insert(at - usize::from(s == to && i < at), c);
        Ok(())
    }

    fn replace_idea(&mut self, idea_id: &str, task_key: &str) -> Result<(), String> {
        let (s, i) = self.find(idea_id)?;
        if !idea_key(&self.stages[s].cards[i].id) {
            return Err("only an idea can be converted to a task".into());
        }
        let rev = self.stages[s].revision(i);
        let card = &mut self.stages[s].cards[i];
        card.extra
            .insert("converted_rev".into(), Value::String(rev));
        card.id = task_key.into();
        card.note = None;
        for stage in &mut self.stages {
            for c in &mut stage.cards {
                for dep in &mut c.needs {
                    if dep == idea_id {
                        *dep = task_key.into();
                    }
                }
            }
        }
        self.validate()
    }

    fn edit_card(&mut self, words: &[&str], tasks: &[&Task]) -> Result<Option<String>, String> {
        match words {
            ["idea", "add", title, dest @ ..] => {
                let id = format!("i{}", store::new_id()?);
                self.add(
                    Card {
                        id: id.clone(),
                        title: (*title).into(),
                        ..Card::default()
                    },
                    dest,
                )?;
                return Ok(Some(id));
            }
            ["link", id, dest @ ..] => {
                let t = tasks
                    .iter()
                    .find(|t| t.id == *id || key(t) == *id)
                    .ok_or("no matching project task")?;
                let card = Card {
                    id: key(t),
                    title: t.title.clone(),
                    ..Card::default()
                };
                self.add(card, dest)?;
            }
            ["idea", op @ ("edit" | "note"), id, value] if id.starts_with('i') => {
                let (s, i) = self.find(id)?;
                let c = &mut self.stages[s].cards[i];
                if *op == "edit" {
                    c.title = (*value).into();
                } else {
                    c.note = Some((*value).into());
                }
            }
            ["idea", "delete", id] | ["unlink", id]
                if (words[0] == "idea") == id.starts_with('i') =>
            {
                let (s, i) = self.find(id)?;
                let key = &self.stages[s].cards[i].id;
                if self.cards().any(|c| c.needs.contains(key)) {
                    return Err("clear referring needs before removing this card".into());
                }
                self.stages[s].cards.remove(i);
            }
            ["move", id, name, dest @ ..] => self.move_card(id, name, dest, false)?,
            ["place", id, place] => self.place_card(id, place)?,
            ["resume", id] | ["defer", id, _] => {
                let (s, i) = self.find(id)?;
                self.stages[s].cards[i].not_now = words.get(2).map(|s| (*s).into());
            }
            ["needs", id, ids @ ..] if (1..=8).contains(&ids.len()) => {
                let (s, i) = self.find(id)?;
                let mut needs = Vec::new();
                if ids != ["--none"] {
                    for target in ids {
                        let (a, b) = self.find(target)?;
                        needs.push(self.stages[a].cards[b].id.clone());
                    }
                }
                // Only a new edge back to this card can introduce a cycle.
                let graph = self.graph(tasks);
                let card = &mut self.stages[s].cards[i];
                let prior = &graph[&card.id];
                let mut stack: Vec<_> = needs.iter().filter(|k| !prior.contains(*k)).collect();
                let mut seen = BTreeSet::new();
                while let Some(id) = stack.pop() {
                    if id == &card.id {
                        return Err("road order conflicts with a wait or contains a cycle".into());
                    }
                    if seen.insert(id) {
                        stack.extend(graph.get(id).into_iter().flatten());
                    }
                }
                card.needs = needs;
            }
            _ => return Err("unknown road edit".into()),
        }
        Ok(None)
    }
}

/// Leading space cannot come from any user `--request` (`trimmed_opt` trims it on every version).
pub(super) const IDEA_REQ_PREFIX: &str = " road-idea:";

mod convert;
mod lead;
pub(super) use lead::lead;
mod place;
mod storage;

mod view;
#[cfg(test)]
pub(super) use view::operate;
pub(super) use view::operate_with_lead;
pub(crate) use view::share;

// Serialize legacy writes with plan edits and Locate, before the ledger lock.
// Locate can succeed even with a read-only roads directory. Keep its errors for show.
static GATE: std::sync::Mutex<BTreeMap<PathBuf, String>> = std::sync::Mutex::new(BTreeMap::new());

mod transfer;
pub(super) use transfer::locate_error;
pub(crate) use transfer::{Moving, check_bundle, check_entry};

/// One place that answers whether `place`'s Board has a road (including its recovery copy).
/// Fails closed (`Err`) on a symlinked or unreadable `roads/` directory or road file.
fn present_locked(home: &Path, place: &Path) -> Result<bool, String> {
    if home
        .join("roads")
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok(false);
    }
    let root = road_project(home, place)?;
    let path = file(home, &root);
    Ok(read(&path)?.is_some() || read(&path.with_extension("previous.json"))?.is_some())
}

/// The projects that keep a file of a plan, a damaged one included, by the hash of their path.
pub(crate) fn kept(home: &Path) -> Result<BTreeSet<String>, String> {
    let dir = match std::fs::read_dir(home.join("roads")) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(e.to_string()),
    };
    dir.map(|entry| {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let name = name.to_string_lossy();
        let plan = name.strip_suffix(".json");
        Ok(plan.map(|p| p.strip_suffix(".previous").unwrap_or(p).to_owned()))
    })
    .filter_map(Result::transpose)
    .collect()
}

/// True when `place`'s Board has a road. Fails closed (`Err`) if the road cannot be read.
pub(crate) fn has_road(home: &Path, place: &Path) -> Result<bool, String> {
    let _gate = GATE.lock().map_err(|_| "road unavailable")?;
    present_locked(home, place)
}

/// Serializes legacy Undo against road edits and Locate without refusing when a road exists.
pub(crate) fn gate() -> Result<impl Drop, String> {
    GATE.lock().map_err(|_| "road unavailable".to_string())
}

/// Keep the check and the legacy write together, including when only the recovery copy exists.
pub(crate) fn legacy(home: &Path, place: &Path) -> Result<impl Drop, String> {
    let gate = GATE.lock().map_err(|_| "road unavailable")?;
    if present_locked(home, place)? {
        return Err("the old roadmap is history, use task road show".into());
    }
    Ok(gate)
}

#[cfg(test)]
pub(crate) fn operate_in_test(home: &Path, place: &Path, words: &[&str]) {
    operate(home, place, place, words).unwrap();
}

pub(super) struct NextRoad {
    pub order: Vec<String>,
    pub not_now: BTreeSet<String>,
}

pub(crate) fn card_key(t: &Task) -> String {
    key(t)
}

/// Read-only `Not now` keys on `place`'s road (`Err` when the road is damaged or unreadable).
pub(crate) fn not_now_keys(home: &Path, place: &Path) -> Result<BTreeSet<String>, String> {
    Ok(lock_for_next(home, place)?
        .0
        .map(|r| r.not_now)
        .unwrap_or_default())
}

/// Acquires `road::GATE` (after `registry`, before `CHANGE`) and inspects the road read-only.
pub(super) fn lock_for_next(
    home: &Path,
    place: &Path,
) -> Result<(Option<NextRoad>, impl Drop), String> {
    let gate = GATE.lock().map_err(|_| "road unavailable")?;
    let root = road_project(home, place)?;
    if gate.contains_key(&root) {
        return Err("project road needs repair after move; run task road show first".into());
    }
    if home
        .join("roads")
        .symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return Ok((None, gate));
    }
    let Some(road) = storage::inspect_read_only(&file(home, &root))? else {
        return Ok((None, gate));
    };
    let mut order = Vec::new();
    let mut not_now = BTreeSet::new();
    for card in road.cards() {
        if card.not_now.is_some() {
            not_now.insert(card.id.clone());
        } else {
            order.push(card.id.clone());
        }
    }
    Ok((Some(NextRoad { order, not_now }), gate))
}

#[cfg(test)]
pub(crate) fn test_stem(home: &Path, place: &Path) -> String {
    let root = road_project(home, place).unwrap();
    file(home, &root)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests;
