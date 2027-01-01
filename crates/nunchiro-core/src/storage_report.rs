//! What uses the disk in the data folder: sizes by kind, by age and by the state of the session. Read only. It asks the
//! disk for names, sizes and times, opens no file, follows no link and removes nothing: a closed session is resumed from
//! these folders. The answer holds closed words and numbers, never a name or a path.
use crate::api::{Reply, Response, Session, SessionState};
use crate::{dirfd, store};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::{CStr, CString},
    fs::File,
    io::ErrorKind,
    os::fd::AsRawFd,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A caller on the socket waits 15 s (`server::wait::REPLY_WAIT`), so the look ends well before that.
const LIMITS: Limits = Limits {
    time: Duration::from_secs(10),
    entries: 2_000_000,
};
/// One folder stays open for each level on the way down.
const DEPTH_MAX: usize = 64;
const DAY: i64 = 24 * 60 * 60;

pub struct Limits {
    pub time: Duration,
    pub entries: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    CodexSessions,
    AntigravitySessions,
    /// What Claude keeps in the data folder (added accounts). Its own folder is outside and not measured.
    ClaudeSessions,
    /// Artifacts, pictures, skills and start files of one session, of any agent.
    SessionFiles,
    Providers,
    ChatEvents,
    BoardTasks,
    Backups,
    Logs,
    Worktrees,
    Other,
}

/// `Gone`: the folder carries a session id that has no record any more. `Unknown`: not the files of one session, or the
/// records cannot be read. Ordered: when two records share a folder, the first state wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Ended,
    Closed,
    Gone,
    Unknown,
}

/// Time since the last change: of the newest file for the folder of a session, else of the file itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Age {
    Day,
    Week,
    Month,
    Older,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct StoragePart {
    pub state: State,
    pub age: Age,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct StorageRow {
    pub kind: Kind,
    /// The sum of `parts`.
    pub bytes: u64,
    pub files: u64,
    /// False: this kind holds more than `bytes` says.
    pub complete: bool,
    pub parts: Vec<StoragePart>,
}

/// Which limit ended the look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Time,
    Entries,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Report {
    /// Space on the disk, as `du` counts it. Files that share their blocks (copies on APFS) count in full each.
    pub bytes: u64,
    pub files: u64,
    pub free_bytes: Option<u64>,
    /// False when a limit ended the look or a folder could not be read.
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<Stop>,
    /// Folders and files that could not be read.
    pub unreadable: u64,
    pub rows: Vec<StorageRow>,
}

/// The state of each local session by every name its folders can have.
pub fn states<'a>(rows: impl Iterator<Item = &'a Session>) -> BTreeMap<String, State> {
    let mut out = BTreeMap::new();
    for row in rows.filter(|row| row.machine.is_none()) {
        let state = match row.state {
            SessionState::Running => State::Running,
            SessionState::Failed | SessionState::Exited | SessionState::Resumable => State::Ended,
            SessionState::Closed => State::Closed,
        };
        let seat = row.skill_seat.as_ref().map(|seat| &seat.key);
        for key in [Some(&row.id), row.artifacts.as_ref(), seat]
            .into_iter()
            .flatten()
        {
            let known = out.entry(key.clone()).or_insert(state);
            *known = state.min(*known);
        }
    }
    out
}

/// Never under the registry lock: the look takes seconds.
pub fn reply(home: &Path, sessions: BTreeMap<String, State>) -> Response {
    // Records that were set aside still own their folders, and nobody can say which: no folder is called "gone" then.
    let known = (!store::kept_aside(home, "sessions.json")).then_some(&sessions);
    let now = (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |d| d.as_secs() as i64);
    let report = scan(home, known, &LIMITS, now)?;
    Ok(Reply::StorageReport { report })
}

/// How the entries under one name in the data folder are counted.
enum Group<'a> {
    /// Every file by itself; no session is known.
    Files(Kind),
    /// One file of the session with this id.
    Own(&'a str),
    /// Every entry belongs to the session in its name.
    Sessions(Kind),
    /// Every entry is named after an agent.
    Agents,
}

/// What `agent` can answer.
const AGENTS: [Kind; 4] = [
    Kind::ClaudeSessions,
    Kind::CodexSessions,
    Kind::AntigravitySessions,
    Kind::Other,
];

fn group(name: &str) -> Group<'_> {
    let own = (name.strip_prefix("hooks-"))
        .or_else(|| name.strip_prefix("mcp-"))
        .and_then(|rest| rest.strip_suffix(".json"))
        .or_else(|| name.strip_prefix("agent-ended-"));
    if let Some(id) = own {
        return Group::Own(id);
    }
    // `ledger.json.pre-m2`, `sessions.json.v1`, `tree.toml.bak-…`: a copy that the core set beside its file.
    if name.contains(".json.") || name.contains(".toml.") {
        return Group::Files(Kind::Backups);
    }
    match name {
        "codex-seats" => Group::Sessions(Kind::CodexSessions),
        // Named by an id of their own, not by the session's.
        "antigravity-seats" => Group::Files(Kind::AntigravitySessions),
        "accounts" | "daily-agent-state" => Group::Agents,
        "artifacts" | "images" | "scrollback" | "seat-skills" | "seat-hats"
        | "openrouter-seats" => Group::Sessions(Kind::SessionFiles),
        "providers" => Group::Files(Kind::Providers),
        "chat" => Group::Files(Kind::ChatEvents),
        "board.json" | "ledger.json" | "task-archive.jsonl" | "work-results.json" | "roads"
        | "packages" => Group::Files(Kind::BoardTasks),
        "logs" | "core.log" | "diagnose" => Group::Files(Kind::Logs),
        "worktrees" => Group::Files(Kind::Worktrees),
        _ => Group::Files(Kind::Other),
    }
}

fn agent(name: &str) -> Kind {
    match name {
        "claude" => Kind::ClaudeSessions,
        "codex" => Kind::CodexSessions,
        _ if name.starts_with("acp") || name.starts_with("antigravity") => {
            Kind::AntigravitySessions
        }
        _ => Kind::Other,
    }
}

fn state_of(name: &str, sessions: Option<&BTreeMap<String, State>>) -> State {
    // `<id>`, or `<id>.<ending>`: an id holds no dot.
    let id = name.split('.').next().unwrap_or_default();
    match sessions {
        Some(known) if store::valid_id(id) => known.get(id).copied().unwrap_or(State::Gone),
        _ => State::Unknown,
    }
}

fn age(now: i64, changed: i64) -> Age {
    match now.saturating_sub(changed) {
        past if past < DAY => Age::Day,
        past if past < 7 * DAY => Age::Week,
        past if past < 30 * DAY => Age::Month,
        _ => Age::Older,
    }
}

struct Look {
    until: Instant,
    left: usize,
    stopped: Option<Stop>,
    unreadable: u64,
    /// Files with more than one name, counted once.
    linked: HashSet<(libc::dev_t, libc::ino_t)>,
}

impl Look {
    /// False once a limit is reached: nothing more is read.
    fn goes_on(&mut self) -> bool {
        if self.stopped.is_none() {
            if self.left == 0 {
                self.stopped = Some(Stop::Entries);
            } else if Instant::now() >= self.until {
                self.stopped = Some(Stop::Time);
            }
        }
        self.stopped.is_none()
    }

    fn names(&mut self, dir: &File) -> Vec<CString> {
        // One more than may be read, so that a cut list runs into the limit and is not taken for a whole one.
        match dirfd::entries(dir, self.left + 1, |_| true) {
            Ok(names) => names.into_iter().map(|(name, _)| name).collect(),
            Err(_) => {
                self.unreadable += 1;
                vec![]
            }
        }
    }

    /// The entry itself, never what a link points to. None when it went away meanwhile.
    fn stat(&mut self, dir: &File, name: &CStr) -> Option<libc::stat> {
        if !self.goes_on() {
            return None;
        }
        self.left -= 1;
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: an open folder, a NUL-terminated name and writable memory for the answer.
        let got = unsafe {
            libc::fstatat(
                dir.as_raw_fd(),
                name.as_ptr(),
                &mut st,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if got == 0 {
            return Some(st);
        }
        self.missed(&std::io::Error::last_os_error());
        None
    }

    fn missed(&mut self, error: &std::io::Error) {
        if error.kind() != ErrorKind::NotFound {
            self.unreadable += 1;
        }
    }

    fn open(&mut self, dir: &File, name: &CStr) -> Option<File> {
        dirfd::dir_at(dir, name, false)
            .map_err(|e| self.missed(&e))
            .ok()
    }

    /// Gives the size and the time of every file at and under `name`.
    fn files(&mut self, dir: &File, name: &CStr, depth: usize, file: &mut dyn FnMut(u64, i64)) {
        let Some(st) = self.stat(dir, name) else {
            return;
        };
        match st.st_mode & libc::S_IFMT {
            libc::S_IFREG => {
                if st.st_nlink < 2 || self.linked.insert((st.st_dev, st.st_ino)) {
                    file(st.st_blocks as u64 * 512, st.st_mtime);
                }
            }
            libc::S_IFDIR if depth >= DEPTH_MAX => self.unreadable += 1,
            libc::S_IFDIR => {
                let Some(inner) = self.open(dir, name) else {
                    return;
                };
                for name in self.names(&inner) {
                    self.files(&inner, &name, depth + 1, file);
                }
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct Sum {
    files: u64,
    missed: bool,
    parts: BTreeMap<(State, Age), u64>,
}

struct Scan<'a> {
    look: Look,
    now: i64,
    sessions: Option<&'a BTreeMap<String, State>>,
    sums: BTreeMap<Kind, Sum>,
}

impl Scan<'_> {
    /// Counts `name` and what is under it. `state`: all of it belongs to one session, so it has one age.
    fn count(&mut self, dir: &File, name: &CStr, kind: Kind, state: Option<State>) {
        let (now, before) = (self.now, self.look.unreadable);
        let sum = self.sums.entry(kind).or_default();
        let (mut whole, mut newest) = (0, i64::MIN);
        self.look.files(dir, name, 0, &mut |bytes, changed| {
            sum.files += 1;
            if state.is_some() {
                whole += bytes;
                newest = newest.max(changed);
            } else {
                let part = (State::Unknown, age(now, changed));
                *sum.parts.entry(part).or_default() += bytes;
            }
        });
        if let Some(state) = state
            && whole > 0
        {
            *sum.parts.entry((state, age(now, newest))).or_default() += whole;
        }
        sum.missed |= self.look.stopped.is_some() || self.look.unreadable > before;
    }

    /// Counts each entry of the folder `name` by itself. `kinds`: what the folder can hold, when it is not read whole.
    fn each(
        &mut self,
        root: &File,
        name: &CStr,
        kinds: &[Kind],
        of: impl Fn(&Self, &str) -> (Kind, Option<State>),
    ) {
        let before = self.look.unreadable;
        let is_dir = |st: libc::stat| st.st_mode & libc::S_IFMT == libc::S_IFDIR;
        let dir = (self.look.stat(root, name).is_some_and(is_dir))
            .then(|| self.look.open(root, name))
            .flatten();
        let entries = dir.as_ref().map_or(vec![], |dir| self.look.names(dir));
        // The folder itself only: `count` marks the kind of an entry that cannot be read.
        let shut = self.look.unreadable > before;
        if let Some(dir) = dir {
            for entry in entries {
                let (kind, state) = of(self, &entry.to_string_lossy());
                self.count(&dir, &entry, kind, state);
            }
        }
        if shut || self.look.stopped.is_some() {
            for kind in kinds {
                self.sums.entry(*kind).or_default().missed = true;
            }
        }
    }

    fn top(&mut self, root: &File, name: &CStr) {
        let text = name.to_string_lossy();
        match group(&text) {
            Group::Files(kind) => self.count(root, name, kind, None),
            Group::Own(id) => {
                let state = state_of(id, self.sessions);
                self.count(root, name, Kind::SessionFiles, Some(state));
            }
            Group::Sessions(kind) => self.each(root, name, &[kind], |scan, entry| {
                (kind, Some(state_of(entry, scan.sessions)))
            }),
            Group::Agents => self.each(root, name, &AGENTS, |_, entry| (agent(entry), None)),
        }
    }
}

pub fn scan(
    home: &Path,
    sessions: Option<&BTreeMap<String, State>>,
    limits: &Limits,
    now: i64,
) -> Result<Report, String> {
    // The data folder itself may be a link: the user may keep it on another disk.
    let root = File::open(home).map_err(|e| format!("the data folder cannot be read: {e}"))?;
    let mut scan = Scan {
        look: Look {
            until: Instant::now() + limits.time,
            left: limits.entries,
            stopped: None,
            unreadable: 0,
            linked: HashSet::new(),
        },
        now,
        sessions,
        sums: BTreeMap::new(),
    };
    let mut names = scan.look.names(&root);
    // Whole checkouts can hold most of the files: last, so that a limit cuts them and not the rest.
    names.sort_by_key(|name| (name.as_bytes() == b"worktrees", name.clone()));
    for name in names {
        scan.top(&root, &name);
    }
    let files = scan.sums.values().map(|sum| sum.files).sum();
    let rows: Vec<StorageRow> = (scan.sums.into_iter())
        .map(|(kind, sum)| StorageRow {
            kind,
            bytes: sum.parts.values().sum(),
            files: sum.files,
            complete: !sum.missed,
            parts: (sum.parts.into_iter())
                .map(|((state, age), bytes)| StoragePart { state, age, bytes })
                .collect(),
        })
        // A kind that could not be read keeps its row: its size is not known.
        .filter(|row| row.bytes > 0 || !row.complete)
        .collect();
    Ok(Report {
        bytes: rows.iter().map(|row| row.bytes).sum(),
        files,
        free_bytes: crate::probe::disk_space(home, true).free_bytes,
        complete: scan.look.stopped.is_none() && scan.look.unreadable == 0,
        stopped: scan.look.stopped,
        unreadable: scan.look.unreadable,
        rows,
    })
}

#[cfg(test)]
#[path = "storage_report_tests.rs"]
mod tests;
