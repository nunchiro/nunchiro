//! Bot memory, layer 3: search over past conversations. The user's and the agents' words of every session the registry
//! lists are copied, secrets masked, into `memory-search/` in the Nunchiro home (one file per conversation, kept up to
//! date by each transcript's path, file and size), and a seat searches that copy with `nunchiro memory search`. Turning
//! it off deletes the folder; `forget` deletes the lines that hold a forgotten memory line and keeps them out after
//! (their hashes live in `memory-state/`, which off does not delete).
//! The agents' own transcripts stay theirs: this never changes or deletes them.
use super::{project, search};
use crate::{api::AgentKind, store};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader, Seek, SeekFrom},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};

/// The folder in the Nunchiro home; the seats' deny rules cover it (`sessions::memory::deny_memory`).
pub const DIR: &str = "memory-search";
pub(crate) const RULE: &str = "memory-search/**";
pub const OFF: &str =
    "search past conversations is off: the user turns it on in Bots, under Memory";
const MANIFEST: &str = "index.json";
/// Hashes of forgotten index lines, beside the core's other memory records: turning search off keeps them.
const FORGOTTEN_FILE: &str = "memory-state/search-forgotten.json";
/// A memory forget's reply starts so; the index's part runs once the registry's lock is dropped (`serve`).
pub(crate) const FORGOTTEN: &str = "Forgotten everywhere: ";
const TURNED_OFF: &str = "search past conversations was turned off";
/// `transcript::read_batch` reads 1 MiB from a line's start: a longer line is no chat event.
const LINE_MAX: usize = 1024 * 1024;
const HITS_MAX: usize = 20;
/// How much of a transcript's start `Entry::head` covers.
const HEAD: u64 = 4096;

/// One refresh at a time; `FILES` is held per conversation written and by `forget`, so a forget never waits a whole
/// first build.
static REFRESH: Mutex<()> = Mutex::new(());
static FILES: Mutex<()> = Mutex::new(());
/// Per home, bumped by `clear` (under the registry's lock, as the setting is stored): a refresh whose caller read "on"
/// before that writes nothing.
static GENERATIONS: Mutex<BTreeMap<PathBuf, u64>> = Mutex::new(BTreeMap::new());

pub fn generation(home: &Path) -> u64 {
    GENERATIONS
        .lock()
        .map_or(0, |g| g.get(home).copied().unwrap_or(0))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Manifest {
    updated_ms: u64,
    sessions: BTreeMap<String, Entry>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    /// The transcript read: its path and file, its bytes up to its last whole line, and its time then.
    #[serde(default)]
    path: PathBuf,
    #[serde(default)]
    inode: u64,
    /// The hash of the file's first bytes read (at most `HEAD`): a file rewritten in place, even a longer one, is read
    /// again. An entry from before has none and is read again once.
    #[serde(default)]
    head: String,
    read: u64,
    mtime_ms: u64,
    kind: AgentKind,
    label: String,
    lines: usize,
    bytes: u64,
}
/// One indexed line: the record's time, `user` or `assistant`, and the masked text on one line.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Line {
    at: String,
    role: String,
    text: String,
}

/// A conversation to index: a registry session and its checked transcript.
pub struct Source {
    pub id: String,
    pub kind: AgentKind,
    pub label: String,
    pub path: PathBuf,
    /// A confined seat's own transcript, read with no link in any part of the path (`transcript::in_seat`).
    pub seat: bool,
}

/// What the registry's lock is held for: the setting, the generation it was read in, and the listed sessions.
pub(crate) struct Plan {
    pub on: bool,
    generation: u64,
    rows: Vec<crate::api::Session>,
}
impl Plan {
    pub(crate) fn of(
        sessions: &mut crate::sessions::Sessions,
        home: &Path,
    ) -> Result<Plan, String> {
        let on = on(sessions.feature(crate::team::MEMORY_KEY).as_ref());
        let crate::api::Reply::Snapshot { sessions: rows, .. } =
            sessions.handle(crate::api::Request::Session(crate::api::SessionReq::List))?
        else {
            return Err("session list unavailable".into());
        };
        Ok(Plan {
            on,
            generation: generation(home),
            rows,
        })
    }
    /// Off the lock: the conversations whose transcript the chat view would read (its path checks, ADR 0001).
    pub(crate) fn sources(self) -> Vec<Source> {
        self.rows
            .into_iter()
            .filter_map(|s| match search::transcript_of(&s, None) {
                Some(Ok(path)) => Some(Source {
                    seat: crate::waiting::transcript::in_seat(&s),
                    id: s.id,
                    kind: s.kind,
                    label: s.label,
                    path,
                }),
                _ => None,
            })
            .collect()
    }
    /// The index brought up to date, while on.
    pub(crate) fn refresh(self, home: &Path) -> Result<(), String> {
        let (on, generation) = (self.on, self.generation);
        match on {
            true => refresh(home, &self.sources(), generation, crate::queue::now_ms()),
            false => Ok(()),
        }
    }
    /// A forgotten memory line, out of the index and kept out (`forget`).
    pub(crate) fn forget(self, home: &Path, text: &str) -> Result<(), String> {
        let (on, generation) = (self.on, self.generation);
        forget(home, &self.sources(), on, generation, text)
    }
}

/// `nunchiro memory search` and `forget`, which `serve` answers.
pub(crate) fn asked(request: &crate::api::Request) -> bool {
    matches!(request, crate::api::Request::BotMemory { operation, .. } if operation == "search" || operation == "forget")
}

/// `nunchiro memory search` from a seat (its token), or the owner's own shell: the index brought up to date and
/// searched off the registry's lock; a hit from a conversation that read outside content marks the reader, as reading
/// that conversation would.
pub(crate) fn serve(
    registry: &Mutex<crate::sessions::Sessions>,
    mut sessions: std::sync::MutexGuard<'_, crate::sessions::Sessions>,
    owner: bool,
    token: &str,
    request: &crate::api::Request,
    home: &Path,
) -> crate::api::Response {
    let crate::api::Request::BotMemory {
        operation,
        text: words,
        ..
    } = request
    else {
        return Err("not a memory request".into());
    };
    if operation == "forget" {
        // The line resolved under the lock; the index (a whole scan) after it is dropped, then the memory files: a
        // failure on the way leaves the line, and the same forget runs again.
        if owner {
            return sessions.handle(request.clone());
        }
        let caller = sessions.agent_caller(token)?;
        sessions.check_agent(&caller, request)?;
        let (memory, line) = sessions.memory_to_forget(&caller, request)?;
        let plan = Plan::of(&mut sessions, home)?;
        drop(sessions);
        plan.forget(home, &line)
            .map_err(|e| format!("not forgotten: the search index of past conversations failed ({e}); forget it again"))?;
        let text = memory.forget(&line)?;
        return Ok(crate::api::Reply::Text {
            text: format!("{FORGOTTEN}{text}"),
        });
    }
    let reader = match owner {
        true => None,
        false => {
            let caller = sessions.agent_caller(token)?;
            sessions.check_agent(&caller, request)?;
            Some(caller.id)
        }
    };
    let plan = Plan::of(&mut sessions, home)?;
    if !plan.on {
        return Err(OFF.into());
    }
    drop(sessions);
    plan.refresh(home)?;
    let (hits, total) = find(home, words)?;
    let sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    if let Some(reader) = reader
        && let Some(source) = hits
            .iter()
            .filter_map(|h| sessions.read_outside(&h.session))
            .max()
    {
        crate::team::mark_outside(home, &reader, source)?;
    }
    Ok(crate::api::Reply::MemoryHits { hits, total })
}

/// The Memory group's line: on, how many conversations, how big, when.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Status {
    pub on: bool,
    pub conversations: usize,
    pub bytes: u64,
    /// 0: not built yet.
    pub updated_ms: u64,
}

/// A line that holds the search words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "MemoryHit"))]
pub struct Hit {
    pub session: String,
    pub label: String,
    pub kind: AgentKind,
    /// The transcript record's time, as the agent wrote it.
    pub at: String,
    pub role: String,
    /// The masked text around the first match, on one line.
    pub text: String,
}

fn dir(home: &Path) -> PathBuf {
    home.join(DIR)
}
fn file_of(home: &Path, id: &str) -> PathBuf {
    dir(home).join(format!("{id}.jsonl"))
}
fn read_json<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn lines_of(path: &Path) -> Vec<Line> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}
fn hash(line: &Line) -> String {
    store::token_sha256(&line.text)
}
/// The hash of the file's first `n` bytes, at most `HEAD`.
fn head_of(path: &Path, seat: bool, n: u64) -> String {
    use std::io::Read;
    let mut bytes = vec![];
    let _ = crate::waiting::transcript::open_transcript(path, seat)
        .and_then(|f| f.take(n.min(HEAD)).read_to_end(&mut bytes));
    store::token_sha256(&String::from_utf8_lossy(&bytes))
}

/// Search is on unless the Bots view's Memory group turned it off (`team.memory.search`).
pub fn on(settings: Option<&crate::team::MemorySettings>) -> bool {
    settings.is_none_or(|s| s.search)
}

/// Turned off: the index goes, whole; what was forgotten stays recorded. A refresh running now stops writing.
pub fn clear(home: &Path) -> Result<(), String> {
    if let Ok(mut g) = GENERATIONS.lock() {
        *g.entry(home.to_path_buf()).or_default() += 1;
    }
    let _files = FILES.lock().map_err(|_| "memory search unavailable")?;
    match fs::remove_dir_all(dir(home)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub fn status(home: &Path, on: bool) -> Status {
    let m: Manifest = read_json(&dir(home).join(MANIFEST));
    Status {
        on,
        conversations: m.sessions.len(),
        bytes: m.sessions.values().map(|e| e.bytes).sum(),
        updated_ms: m.updated_ms,
    }
}

/// Brings the index up to `sources`: a transcript that grew is read from where the last refresh stopped; one at
/// another path or file, or that shrank or changed time without growing, is read again; a conversation no longer
/// listed leaves the index. `generation`: read with the setting "on"; a `clear` since then stops every write.
pub fn refresh(
    home: &Path,
    sources: &[Source],
    generation: u64,
    now_ms: u64,
) -> Result<(), String> {
    let _one = REFRESH.lock().map_err(|_| "memory search unavailable")?;
    let live = || match self::generation(home) == generation {
        true => Ok(()),
        false => Err(TURNED_OFF.to_string()),
    };
    {
        let _files = FILES.lock().map_err(|_| "memory search unavailable")?;
        live()?;
        store::private_dir(&dir(home))?;
    }
    let mut manifest: Manifest = read_json(&dir(home).join(MANIFEST));
    for source in sources {
        if !store::valid_id(&source.id) {
            continue;
        }
        let Ok(meta) = fs::metadata(&source.path) else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);
        let same = manifest
            .sessions
            .get(&source.id)
            .filter(|e| e.path == source.path && e.inode == meta.ino())
            .filter(|e| e.head == head_of(&source.path, source.seat, e.read));
        if same.is_some_and(|e| e.mtime_ms == mtime_ms && e.read == meta.len()) {
            continue;
        }
        // Only a file that grew goes on from where it stopped.
        let from = same.filter(|e| e.read < meta.len()).map_or(0, |e| e.read);
        let (new, read) = match extract(source.kind, &source.path, source.seat, from) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("memory search: session {} not indexed: {e}", source.id);
                continue;
            }
        };
        let _files = FILES.lock().map_err(|_| "memory search unavailable")?;
        live()?;
        let forgotten: BTreeSet<String> = read_json(&home.join(FORGOTTEN_FILE));
        let path = file_of(home, &source.id);
        let mut lines = if from == 0 { vec![] } else { lines_of(&path) };
        lines.extend(new.into_iter().filter(|l| !forgotten.contains(&hash(l))));
        let body: String = lines
            .iter()
            .filter_map(|l| serde_json::to_string(l).ok())
            .map(|l| l + "\n")
            .collect();
        store::atomic_write(&path, body.as_bytes())?;
        manifest.sessions.insert(
            source.id.clone(),
            Entry {
                path: source.path.clone(),
                inode: meta.ino(),
                head: head_of(&source.path, source.seat, from + read),
                read: from + read,
                mtime_ms,
                kind: source.kind,
                label: source.label.clone(),
                lines: lines.len(),
                bytes: body.len() as u64,
            },
        );
    }
    let _files = FILES.lock().map_err(|_| "memory search unavailable")?;
    live()?;
    let listed: BTreeSet<&str> = sources.iter().map(|s| s.id.as_str()).collect();
    manifest.sessions.retain(|id, _| {
        let keep = listed.contains(id.as_str());
        if !keep {
            let _ = fs::remove_file(file_of(home, id));
        }
        keep
    });
    manifest.updated_ms = now_ms;
    let bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
    store::atomic_write(&dir(home).join(MANIFEST), &bytes)
}

/// `extract`'s texts, for a test outside this module.
#[cfg(test)]
pub(crate) fn extracted_texts(
    kind: AgentKind,
    path: &Path,
    seat: bool,
) -> Result<Vec<String>, String> {
    Ok(extract(kind, path, seat, 0)?
        .0
        .into_iter()
        .map(|l| l.text)
        .collect())
}
/// The user's and the agent's words in the transcript's whole lines after byte `from`, masked, and how many bytes
/// those lines took (a half-written last line is the next refresh's).
fn extract(
    kind: AgentKind,
    path: &Path,
    seat: bool,
    from: u64,
) -> Result<(Vec<Line>, u64), String> {
    let mut file =
        crate::waiting::transcript::open_transcript(path, seat).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("transcript is not a regular file".into());
    }
    file.seek(SeekFrom::Start(from))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(file);
    let (mut out, mut read, mut buf) = (vec![], 0u64, vec![]);
    loop {
        buf.clear();
        let got = reader
            .read_until(b'\n', &mut buf)
            .map_err(|e| e.to_string())?;
        if got == 0 || buf.last() != Some(&b'\n') {
            return Ok((out, read));
        }
        read += got as u64;
        if got > LINE_MAX {
            continue;
        }
        let Ok(record) = serde_json::from_slice::<Value>(&buf) else {
            continue;
        };
        let at = record["timestamp"].as_str().unwrap_or_default().to_string();
        for event in project(kind, &record) {
            let role = match (event["kind"].as_str(), event["role"].as_str()) {
                (Some("message"), Some(r @ ("user" | "assistant"))) => r,
                (Some("task_result"), _) => "assistant",
                _ => continue,
            };
            let Some(text) = event["text"].as_str().filter(|t| !t.trim().is_empty()) else {
                continue;
            };
            // Masked with its line breaks (a private key block, `KEY=` and its value on the next line), then one line.
            let text: String = crate::team::mask_secrets(text)
                .0
                .chars()
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .collect();
            out.push(Line {
                at: at.clone(),
                role: role.into(),
                text,
            });
        }
    }
}

/// The lines that hold `query` (ASCII case-insensitive), newest first, at most `HITS_MAX`, and how many matched.
pub fn find(home: &Path, query: &str) -> Result<(Vec<Hit>, usize), String> {
    let needle = search::check_query(query)?;
    let manifest: Manifest = read_json(&dir(home).join(MANIFEST));
    let mut hits = vec![];
    for (id, entry) in &manifest.sessions {
        for line in lines_of(&file_of(home, id)) {
            let lower = line.text.to_ascii_lowercase();
            let Some(at) = lower.find(&needle) else {
                continue;
            };
            hits.push(Hit {
                session: id.clone(),
                label: entry.label.clone(),
                kind: entry.kind,
                at: line.at,
                role: line.role,
                text: search::snippet(&line.text, at, needle.len()),
            });
        }
    }
    let total = hits.len();
    hits.sort_by(|a, b| b.at.cmp(&a.at));
    hits.truncate(HITS_MAX);
    Ok((hits, total))
}

fn forgotten_file(home: &Path) -> PathBuf {
    home.join(FORGOTTEN_FILE)
}

/// A forgotten memory line leaves the index too: every line that holds its text (any case) goes and stays out when its
/// transcript is read again; only the lines' hashes are kept, saved before any line is pruned, so a forget that fails
/// part way runs again. While on, the index is brought up to date first (the conversation that just said it); while off,
/// or turned off meanwhile, the listed transcripts themselves are read. A later line that repeats the text is a new
/// line: it is indexed again, and forgetting again removes it.
pub fn forget(
    home: &Path,
    sources: &[Source],
    on: bool,
    generation: u64,
    text: &str,
) -> Result<(), String> {
    let needle = text.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(());
    }
    if on {
        match refresh(home, sources, generation, crate::queue::now_ms()) {
            Err(e) if e != TURNED_OFF => return Err(e),
            _ => {}
        }
    }
    let holds = |l: &Line| l.text.to_lowercase().contains(&needle);
    // A cheap look first: a file whose bytes never hold the words is not parsed (JSON escapes only `"`, `\` and
    // control characters, which the longest plain run leaves out).
    let raw = search::raw_needle(&needle);
    let may_hold = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .to_lowercase()
            .contains(std::str::from_utf8(&raw).unwrap_or_default())
    };
    let _files = FILES.lock().map_err(|_| "memory search unavailable")?;
    let indexed = on && generation == self::generation(home);
    let mut forgotten: BTreeSet<String> = read_json(&forgotten_file(home));
    let before = forgotten.len();
    let mut manifest: Manifest = read_json(&dir(home).join(MANIFEST));
    let mut pruned = vec![];
    if indexed {
        for (id, entry) in manifest.sessions.iter_mut() {
            let path = file_of(home, id);
            if !fs::read(&path).is_ok_and(|b| may_hold(&b)) {
                continue;
            }
            let (gone, kept): (Vec<Line>, Vec<Line>) =
                lines_of(&path).into_iter().partition(&holds);
            if gone.is_empty() {
                continue;
            }
            forgotten.extend(gone.iter().map(hash));
            let body: String = kept
                .iter()
                .filter_map(|l| serde_json::to_string(l).ok())
                .map(|l| l + "\n")
                .collect();
            entry.lines = kept.len();
            entry.bytes = body.len() as u64;
            pruned.push((path, body));
        }
    } else {
        for source in sources {
            if let Ok((lines, _)) = extract(source.kind, &source.path, source.seat, 0) {
                forgotten.extend(lines.iter().filter(|l| holds(l)).map(hash));
            }
        }
    }
    if forgotten.len() == before && pruned.is_empty() {
        return Ok(());
    }
    // The hashes first: a crash or a failed write below leaves lines a rerun finds and prunes (its hashes already
    // kept, it only prunes).
    if forgotten.len() != before {
        store::private_dir(&home.join("memory-state"))?;
        let f = serde_json::to_vec(&forgotten).map_err(|e| e.to_string())?;
        store::atomic_write(&forgotten_file(home), &f)?;
    }
    for (path, body) in &pruned {
        store::atomic_write(path, body.as_bytes())?;
    }
    if indexed {
        let bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
        store::atomic_write(&dir(home).join(MANIFEST), &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
