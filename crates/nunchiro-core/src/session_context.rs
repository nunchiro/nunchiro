//! CHAT-USAGE: read only the selected conversation's last 256 KiB; never return transcript text.
use crate::{
    accounts,
    api::{AgentKind, Breakdown, BreakdownRow, Reply, Response},
    sessions::Sessions,
    usage,
};
use serde_json::Value;
use std::{
    ffi::CString,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const TAIL: u64 = 256 << 10;
const MAX_CACHE: usize = 128;
#[derive(Clone)]
pub(crate) struct Target {
    pub kind: AgentKind,
    pub agent_session_id: String,
    pub config_dir: Option<PathBuf>,
    /// A confined Codex Home seat's own Codex home (`Session::codex_home`).
    pub codex_home: Option<PathBuf>,
    pub cwd: PathBuf,
    /// The transcript the session's observer reads (it follows a linked `~/.codex/sessions`, which the confined
    /// read below refuses).
    pub transcript: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Context {
    used: u64,
    /// None: a Claude model outside `claude_window`'s table; the status line's window may still name it (ticket 1048).
    window: Option<u64>,
}
/// The model the transcript last named and the effort that same request ran at (ticket 994), when it names one.
type Seen = (String, Option<String>);
/// B15 (ticket 991): the context fill when known, and the model the transcript last named either way.
/// Ticket 1048: `told` is the window Claude Code's status line reported for this session; it wins over the table.
/// The folder whose transcripts hold this session's context: a confined Codex Home seat's own Codex home, else the
/// account folder (only one the registry names), else "Your own".
fn context_folder(home: &Path, target: &Target) -> Option<PathBuf> {
    if target.kind == AgentKind::Codex
        && let Some(seat) = &target.codex_home
    {
        return Some(seat.clone());
    }
    let agent = accounts::agent_of(target.kind)?;
    match target.config_dir.as_deref() {
        None => accounts::config_home(target.kind, None),
        Some(folder) => {
            let real =
                accounts::real_folder(home, agent, folder.file_name()?.to_str()?, false).ok()?;
            (real == folder).then_some(real)
        }
    }
}
/// A trusted context fill reading for handover decisions (`sure_fill`): `used_percentage` from the agent's status
/// line wins over `used / window` when present (Claude measures `used_percentage` against its auto-compact window).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fill {
    pub used: u64,
    pub window: u64,
    pub used_percentage: Option<f64>,
}
impl Fill {
    pub(crate) fn percent(self) -> Option<u64> {
        if let Some(pct) = self.used_percentage.filter(|p| p.is_finite()) {
            return Some(pct.clamp(0.0, 100.0).floor() as u64);
        }
        self.used.saturating_mul(100).checked_div(self.window)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    window: u64,
    used_percentage: Option<f64>,
}
fn reply_of(value: Option<Context>, seen: Option<Seen>, told: Option<Told>) -> Reply {
    let (model, effort) = seen.map_or((None, None), |(m, e)| (Some(m), e));
    let value = value.and_then(|c| {
        let window = told.map(|t| t.window).or(c.window)?;
        (window > 0 && c.used <= window).then_some((c.used, window))
    });
    match (value, model) {
        (Some((used, window)), model) => Reply::SessionContext {
            used,
            window,
            used_percentage: told.and_then(|t| t.used_percentage),
            model,
            effort,
            breakdown: None,
        },
        (None, Some(model)) => Reply::SessionModel { model, effort },
        (None, None) => Reply::Unknown,
    }
}
struct Cached {
    folder: PathBuf,
    id: String,
    codex: bool,
    path: PathBuf,
    stamp: (u64, i64, i64, u64, u64),
    value: Option<Context>,
    model: Option<Seen>,
    breakdown: Option<Breakdown>,
}
struct Miss {
    search: PathBuf,
    id: String,
    stamp: Option<(u64, u64, i64, i64)>,
    until: Instant,
}
#[derive(Default)]
struct Cache {
    miss: Option<Miss>,
    /// The model of the file the last `read` reached; cleared at each read's start.
    model: Option<Seen>,
    /// Ticket 1059: the /context table of that same file, as `model`.
    breakdown: Option<Breakdown>,
    entries: Vec<Cached>,
    #[cfg(test)]
    reads: Vec<(PathBuf, usize)>,
    #[cfg(test)]
    opens: Vec<PathBuf>,
    #[cfg(test)]
    stats: usize,
}
struct Reader {
    folder: PathBuf,
    id: String,
    codex: bool,
    project: String,
    cache: Arc<Mutex<Cache>>,
}
static CACHE: Mutex<Vec<Reader>> = Mutex::new(Vec::new());
/// Ticket 1048: `context_window` (`context_window_size` and optional `used_percentage`) of each Claude session's last
/// status line, by Nunchiro session id. In memory only: after a core restart the next status line (each assistant
/// message sends one) fills it again.
static TOLD: Mutex<Vec<(String, Told)>> = Mutex::new(Vec::new());
const MAX_TOLD: usize = 512;

/// Ticket 1048: keeps the window and `used_percentage` the status line reports; a payload without a positive size
/// changes nothing.
pub(crate) fn observe(id: &str, context_window: &Value) {
    let Some(window) = context_window["context_window_size"]
        .as_u64()
        .filter(|s| *s > 0)
    else {
        return;
    };
    let used_percentage = context_window["used_percentage"]
        .as_f64()
        .filter(|u| u.is_finite())
        .map(|u| u.clamp(0.0, 100.0));
    let Ok(mut told) = TOLD.lock() else {
        return;
    };
    told.retain(|(k, _)| k != id);
    told.push((
        id.to_string(),
        Told {
            window,
            used_percentage,
        },
    ));
    if told.len() > MAX_TOLD {
        told.remove(0);
    }
}
/// Live context occupancy reported by an ACP agent (`sessionUpdate: "usage_update"`).
/// Occupancy drops on compaction; this feeds only the live `Context %` bar and is NEVER summed into usage ledgers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContextUse {
    pub used: u64,
    pub window: u64,
}
static ACP_USAGE: Mutex<Vec<(String, ContextUse)>> = Mutex::new(Vec::new());

fn parse_u64(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| {
        // `u64::MAX as f64` rounds up to 2^64, so strict `<` rejects any float >= 2^64.
        v.as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && *n < (u64::MAX as f64))
            .map(|n| n.round() as u64)
    })
}

/// Records the latest live context occupancy from ACP `session/update` (`usage_update`).
/// Replaces prior occupancy (including downward drops on compaction) and writes nothing to any token ledger.
pub(crate) fn observe_acp_usage(id: &str, update: &Value) {
    let (Some(used), Some(window)) = (parse_u64(&update["used"]), parse_u64(&update["size"]))
    else {
        return;
    };
    if window == 0 || used > window {
        return;
    }
    let Ok(mut map) = ACP_USAGE.lock() else {
        return;
    };
    map.retain(|(k, _)| k != id);
    map.push((id.to_string(), ContextUse { used, window }));
    if map.len() > MAX_TOLD {
        map.remove(0);
    }
}

pub(crate) fn acp_context_use(id: &str) -> Option<ContextUse> {
    let map = ACP_USAGE.lock().ok()?;
    map.iter().find(|(k, _)| k == id).map(|(_, u)| *u)
}

fn told(id: &str) -> Option<Told> {
    let told = TOLD.lock().ok()?;
    told.iter().find(|(k, _)| k == id).map(|(_, t)| *t)
}

pub(crate) fn reply(home: &Path, registry: &Mutex<Sessions>, id: &str, refresh: bool) -> Response {
    let mut sessions = registry
        .lock()
        .map_err(|_| "session registry unavailable")?;
    // Ticket 1059: queued only; Claude writes its answer later, so this reply still carries the previous table.
    if refresh {
        sessions.context_send(id)?;
    }
    let target = sessions.context_target(id);
    drop(sessions);
    if let Some(t) = target.as_ref().filter(|t| t.kind == AgentKind::Acp) {
        return Ok(match acp_context_use(id) {
            Some(u) => Reply::SessionContext {
                used: u.used,
                window: u.window,
                used_percentage: None,
                model: t.model.clone(),
                effort: t.effort.clone(),
                breakdown: None,
            },
            None => Reply::Unknown,
        });
    }
    let observed = target
        .as_ref()
        .filter(|t| t.kind == AgentKind::Codex)
        .and_then(|t| Some((t.transcript.clone()?, t.codex_home.is_some())));
    let value = target.and_then(|target| {
        let folder = context_folder(home, &target)?;
        // Match the Claude adapter's cwd encoding; a UUID from another project is not this conversation.
        let project: String = target
            .cwd
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        read_cached(
            &CACHE,
            &folder,
            &target.agent_session_id,
            target.kind == AgentKind::Codex,
            &project,
        )
    });
    // Look 11-17 B15: a Codex whose sessions folder is a link (the owner's) still names its model, from the file its
    // observer already reads.
    let value = match value {
        Some((c, Some(m), b)) => Some((c, Some(m), b)),
        _ => observed
            .and_then(|(path, seat)| codex_tail(&path, seat))
            .map(|(c, m)| (c, m, None))
            .or(value),
    };
    let told = told(id);
    Ok(value.map_or(Reply::Unknown, |(c, m, b)| {
        let mut reply = reply_of(c, m, told);
        if let Reply::SessionContext { breakdown, .. } = &mut reply {
            *breakdown = b;
        }
        reply
    }))
}
/// The context fill the coordinator's context handover acts on: only a window the agent itself reported. A Claude
/// session's window and auto-compact `used_percentage` come from its status line; with none yet (the first message
/// after a core restart) the model table may name a smaller window than the session has, so there is no reading.
pub(crate) fn sure_fill(home: &Path, registry: &Mutex<Sessions>, id: &str) -> Option<Fill> {
    let kind = registry.lock().ok()?.context_target(id)?.kind;
    // Untrusted ACP `usage_update` feeds only the live UI Context % bar (`reply`), never automatic coordinator handover.
    if kind == AgentKind::Acp {
        return None;
    }
    if kind == AgentKind::Claude && told(id).is_none() {
        return None;
    }
    sure(kind, told(id), reply(home, registry, id, false).ok()?)
}
/// `sure_fill`'s rule on a context reply: a Claude window only as its status line told it (`told`), never ACP.
fn sure(kind: AgentKind, told: Option<Told>, reply: Reply) -> Option<Fill> {
    if kind == AgentKind::Acp {
        return None;
    }
    match reply {
        Reply::SessionContext {
            used,
            window,
            used_percentage,
            ..
        } if kind != AgentKind::Claude || told.is_some() => Some(Fill {
            used,
            window,
            used_percentage,
        }),
        _ => None,
    }
}
/// The context and model the last `TAIL` bytes of a Codex rollout name; a cut first line is skipped. The file itself is
/// never a link and never a FIFO or device (it would block or point elsewhere); its folders may be links, as the
/// owner's `~/.codex/sessions` is (security look, wave 8), except in a confined seat's own Codex home (`seat`).
fn codex_tail(path: &Path, seat: bool) -> Option<(Option<Context>, Option<Seen>)> {
    let mut file = crate::waiting::transcript::open_transcript(path, seat).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let len = meta.len();
    // The same file unchanged since the last read (device, inode, size, mtime): its last answer, so a linked
    // sessions folder (which the stat cache of `read_cached` never reaches) is not read again every pass.
    let stamp = (meta.dev(), meta.ino(), len, meta.mtime(), meta.mtime_nsec());
    type Stamp = (u64, u64, u64, i64, i64);
    type Tail = (Option<Context>, Option<Seen>);
    static TAILS: Mutex<Vec<(Stamp, Tail)>> = Mutex::new(Vec::new());
    if let Some((_, seen)) = TAILS.lock().ok()?.iter().find(|(s, _)| *s == stamp) {
        return Some(seen.clone());
    }
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut tail = vec![];
    file.take(TAIL).read_to_end(&mut tail).ok()?;
    let read = (parse(&tail, true), model(&tail, true));
    if let Ok(mut tails) = TAILS.lock() {
        tails.retain(|((dev, ino, ..), _)| (*dev, *ino) != (stamp.0, stamp.1));
        if tails.len() == MAX_CACHE {
            tails.remove(0);
        }
        tails.push((stamp, read.clone()));
    }
    Some(read)
}

fn read_cached(
    cache: &Mutex<Vec<Reader>>,
    folder: &Path,
    id: &str,
    codex: bool,
    project: &str,
) -> Option<(Option<Context>, Option<Seen>, Option<Breakdown>)> {
    if !uuid(id) {
        return None;
    }
    let reader = {
        let mut readers = cache.lock().ok()?;
        if let Some(reader) = readers
            .iter()
            .find(|r| r.folder == folder && r.id == id && r.codex == codex && r.project == project)
        {
            reader.cache.clone()
        } else {
            let reader = Arc::new(Mutex::new(Cache::default()));
            if readers.len() == MAX_CACHE {
                readers.remove(0);
            }
            readers.push(Reader {
                folder: folder.into(),
                id: id.into(),
                codex,
                project: project.into(),
                cache: reader.clone(),
            });
            reader
        }
    };
    // Only this conversation waits for its disk I/O; the global cache lock covers lookup alone.
    let mut reader = reader.lock().ok()?;
    let value = reader.read(folder, id, codex, project);
    Some((value, reader.model.take(), reader.breakdown.take()))
}

#[cfg(test)]
thread_local! {
    static WALK_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

impl Cache {
    fn read(&mut self, folder: &Path, id: &str, codex: bool, project: &str) -> Option<Context> {
        self.model = None;
        self.breakdown = None;
        if !uuid(id) {
            return None;
        }
        // Check every directory with O_NOFOLLOW, including the account folder. A path swap cannot redirect a read.
        let root = directory(folder)?;
        let sub = if codex { "sessions" } else { "projects" };
        child(&root, Path::new(sub), true)?;
        let project = Path::new("projects").join(project);
        let prior = self.entries.iter().position(|c| {
            c.folder == folder
                && c.id == id
                && c.codex == codex
                && (codex || c.path.parent() == Some(project.as_path()))
        });
        let path = if let Some(i) = prior {
            self.entries[i].path.clone()
        } else {
            let search = if codex {
                folder.join(sub)
            } else {
                folder.join(&project)
            };
            let stamp = fs::symlink_metadata(&search)
                .ok()
                .map(|m| (m.dev(), m.ino(), m.mtime(), m.mtime_nsec()));
            if self.miss.as_ref().is_some_and(|miss| {
                miss.search == search
                    && miss.id == id
                    && miss.stamp == stamp
                    && Instant::now() < miss.until
            }) {
                return None;
            }
            let found = (|| {
                let mut files = vec![];
                let mut budget = usage::Budget::new(500_000, 20_000, TAIL);
                #[cfg(test)]
                {
                    WALKS.with(|n| n.set(n.get() + 1));
                    WALK_HOOK.with(|hook| {
                        if let Some(hook) = hook.borrow_mut().take() {
                            hook();
                        }
                    });
                }
                usage::walk(&folder.join(sub), 0, &mut files, &mut budget);
                if budget.partial {
                    return None;
                }
                let mut matches = files.into_iter().filter(|p| {
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        return false;
                    };
                    if codex {
                        name.starts_with("rollout-") && name.ends_with(&format!("-{id}.jsonl"))
                    } else {
                        name == format!("{id}.jsonl")
                            && p.parent() == Some(folder.join(&project).as_path())
                    }
                });
                let path = matches.next()?;
                if matches.next().is_some() {
                    return None;
                }
                Some(path.strip_prefix(folder).ok()?.to_path_buf())
            })();
            if found.is_none() {
                // Retry Unknown searches after one second (or sooner when the search directory changes).
                self.miss = Some(Miss {
                    search,
                    id: id.into(),
                    stamp,
                    until: Instant::now() + Duration::from_secs(1),
                });
            }
            found?
        };
        let parent = descend(root, path.parent()?)?;
        let name = path.file_name()?;
        let name = CString::new(name.as_bytes()).ok()?;
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: parent and name stay live; stat points to writable storage. The final link is never followed.
        if unsafe {
            libc::fstatat(
                parent.as_raw_fd(),
                name.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } != 0
            || stat.st_mode & libc::S_IFMT != libc::S_IFREG
        {
            return None;
        }
        #[cfg(test)]
        {
            self.stats += 1;
        }
        let nanos = stat.st_mtime_nsec;
        let stamp = (
            stat.st_size as u64,
            stat.st_mtime,
            nanos,
            stat.st_dev as u64,
            stat.st_ino,
        );
        if let Some(i) = prior
            && self.entries[i].stamp == stamp
        {
            self.model = self.entries[i].model.clone();
            self.breakdown = self.entries[i].breakdown.clone();
            return self.entries[i].value;
        }
        // Canonical confinement is checked as well as descriptor-relative no-link traversal.
        if !folder
            .join(&path)
            .canonicalize()
            .ok()?
            .starts_with(folder.canonicalize().ok()?)
        {
            return None;
        }
        let mut file = child(
            &parent,
            Path::new(std::ffi::OsStr::from_bytes(name.as_bytes())),
            false,
        )?;
        #[cfg(test)]
        {
            self.opens.push(folder.join(&path));
        }
        let meta = file.metadata().ok()?;
        if !meta.is_file() || meta.ino() != stat.st_ino || meta.dev() != stat.st_dev as u64 {
            return None;
        }
        let start = meta.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        file.take(meta.len().min(TAIL))
            .read_to_end(&mut bytes)
            .ok()?;
        #[cfg(test)]
        {
            self.reads.push((folder.join(&path), bytes.len()));
        }
        let tail = if start > 0 {
            &bytes[bytes
                .iter()
                .position(|&b| b == b'\n')
                .map_or(bytes.len(), |end| end + 1)..]
        } else {
            bytes.as_slice()
        };
        let value = parse(tail, codex);
        let model = model(tail, codex);
        self.model = model.clone();
        let breakdown = if codex { None } else { breakdown(tail) };
        self.breakdown = breakdown.clone();
        if let Some(i) = prior {
            self.entries.remove(i);
        }
        if self.entries.len() == MAX_CACHE {
            self.entries.remove(0);
        }
        self.entries.push(Cached {
            folder: folder.to_path_buf(),
            id: id.into(),
            codex,
            path,
            stamp,
            value,
            model,
            breakdown,
        });
        value
    }
}

fn directory(path: &Path) -> Option<File> {
    if !path.is_absolute() {
        return None;
    }
    let root = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open("/")
        .ok()?;
    descend(root, path.strip_prefix("/").ok()?)
}
fn descend(mut dir: File, path: &Path) -> Option<File> {
    for part in path.components() {
        let Component::Normal(name) = part else {
            return None;
        };
        dir = child(&dir, Path::new(name), true)?;
    }
    Some(dir)
}
fn child(parent: &File, name: &Path, dir: bool) -> Option<File> {
    let name = CString::new(name.as_os_str().as_bytes()).ok()?;
    let flags = libc::O_RDONLY
        | libc::O_CLOEXEC
        | libc::O_NOFOLLOW
        | libc::O_NONBLOCK
        | if dir { libc::O_DIRECTORY } else { 0 };
    // SAFETY: parent is an open directory and name is a live NUL-terminated component; ownership passes to File.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
}

fn parse(bytes: &[u8], codex: bool) -> Option<Context> {
    for line in bytes.split(|&b| b == b'\n').rev() {
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let (used, window) = if codex {
            if v["type"] != "event_msg" || v["payload"]["type"] != "token_count" {
                continue;
            }
            let info = &v["payload"]["info"];
            // Codex tui/token_usage.rs: last_token_usage is active context; total_token_usage is cumulative.
            (
                info["last_token_usage"]["total_tokens"].as_u64()?,
                Some(info["model_context_window"].as_u64()?),
            )
        } else {
            if v["type"] != "assistant"
                || v["isSidechain"] == true
                || v["isVirtual"] == true
                || v.get("parentToolUseID").is_some_and(|p| !p.is_null())
            {
                continue;
            }
            let message = &v["message"];
            if message["model"] == "<synthetic>" {
                continue;
            }
            let usage = &message["usage"];
            if !usage.is_object() {
                return None;
            }
            let used = usage["input_tokens"]
                .as_u64()?
                .checked_add(
                    usage
                        .get("cache_read_input_tokens")
                        .map_or(Some(0), Value::as_u64)?,
                )?
                .checked_add(
                    usage
                        .get("cache_creation_input_tokens")
                        .map_or(Some(0), Value::as_u64)?,
                )?;
            (used, claude_window(message["model"].as_str()?))
        };
        // The window check is in `reply_of`, where the status line's window can replace the table's.
        return Some(Context { used, window });
    }
    None
}
/// B15 (ticket 991): the newest model the transcript names: Claude's main-chain assistant `message.model` (not its
/// `<synthetic>` error stand-in), Codex's `turn_context` `payload.model`. A short, plain id only.
/// Ticket 994: with the effort of that same line, as the agent sent it: Claude's top-level `effort` (its request's
/// `output_config.effort`, absent when none was sent), Codex's `payload.effort`. A short lowercase word only.
fn model(bytes: &[u8], codex: bool) -> Option<Seen> {
    bytes.split(|&b| b == b'\n').rev().find_map(|line| {
        let v = serde_json::from_slice::<Value>(line).ok()?;
        let (m, e) = if codex {
            (v["type"] == "turn_context")
                .then(|| Some((v["payload"]["model"].as_str()?, &v["payload"]["effort"])))??
        } else {
            let main = v["type"] == "assistant"
                && v["isSidechain"] != true
                && v.get("parentToolUseID").is_none_or(Value::is_null);
            main.then(|| Some((v["message"]["model"].as_str()?, &v["effort"])))??
        };
        let effort = e.as_str().filter(|e| {
            (1..=16).contains(&e.len())
                && e.bytes()
                    .all(|b| b.is_ascii_lowercase() || b"-_".contains(&b))
        });
        (m.len() <= 64
            && !m.is_empty()
            && m.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._[]".contains(&b)))
        .then(|| (m.to_string(), effort.map(str::to_string)))
    })
}
/// Ticket 1059: a compaction, or a /clear, /new or /compact in either record form (Claude 2.1.329 wrote a command line as
/// user text; today's Claude writes a system `local_command` record).
pub(crate) fn resets_breakdown(v: &Value) -> bool {
    use crate::transcript_record::{Kind, classify, command_name};
    classify(AgentKind::Claude, v) == Kind::Boundary
        || command_name(AgentKind::Claude, v)
            .is_some_and(|c| ["/clear", "/new", "/compact"].contains(&c.as_str()))
}
/// Ticket 1059: the newest /context table in the tail. A /clear, /new or /compact after it, or a compaction, drops it:
/// that table no longer describes the conversation.
// shortcut: a table older than the 256 KiB tail is not seen; press Show breakdown again (a long turn can push it out).
fn breakdown(bytes: &[u8]) -> Option<Breakdown> {
    for line in bytes.split(|&b| b == b'\n').rev() {
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if resets_breakdown(&v) {
            return None;
        }
        let Some(text) = crate::transcript_record::context_usage(&v) else {
            continue;
        };
        let Some(at) = v["timestamp"]
            .as_str()
            .and_then(crate::usage::epoch)
            .and_then(|s| u64::try_from(s).ok())
        else {
            continue;
        };
        let at = at * 1000;
        return Some(Breakdown {
            at,
            rows: rows(text),
        });
    }
    None
}
/// The "Estimated usage by category" table only; the MCP, memory and skills tables after it are not read. A row whose
/// numbers do not read (the header, the `|---|` line) is skipped; any label is kept as Claude wrote it.
fn rows(text: &str) -> Vec<BreakdownRow> {
    let Some((_, table)) = text.split_once("### Estimated usage by category") else {
        return vec![];
    };
    table
        .lines()
        .map(str::trim)
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .filter_map(|l| {
            let cells: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
            let [label, tokens, pct] = cells[..] else {
                return None;
            };
            let pct: f64 = pct.strip_suffix('%')?.parse().ok()?;
            Some(BreakdownRow {
                label: label.chars().take(64).collect(),
                tokens: tokens_of(tokens)?,
                pct: pct.is_finite().then_some(pct)?,
            })
        })
        .take(32)
        .collect()
}
/// "4.5k" = 4500, "1m" = 1000000, "812" = 812, as /context writes its counts.
fn tokens_of(text: &str) -> Option<u64> {
    let (number, unit) = match text.as_bytes().last()? {
        b'k' | b'K' => (&text[..text.len() - 1], 1e3),
        b'm' | b'M' => (&text[..text.len() - 1], 1e6),
        _ => (text, 1.0),
    };
    let n: f64 = number.replace(',', "").parse().ok()?;
    (n.is_finite() && n >= 0.0).then(|| (n * unit).round() as u64)
}
/// Ticket 1059: /context goes only into a live local Claude at rest: a working turn would take it as queued input, a
/// question would take its Enter as an answer, and words already in the box would be sent with it.
pub(crate) fn may_refresh(
    claude: bool,
    working: bool,
    asking: bool,
    typed: bool,
) -> Result<(), String> {
    let why = if !claude {
        "the breakdown is read from a local Claude session only"
    } else if asking {
        "a question is waiting for an answer"
    } else if working {
        "the agent is working"
    } else if typed {
        "words are typed in the terminal input"
    } else {
        return Ok(());
    };
    Err(format!("context breakdown not sent: {why}"))
}
/// Ticket 1059: the /context record as a real Claude wrote it on 2026-11-23 (the table, then a section not read).
#[cfg(test)]
pub(crate) fn context_record() -> Value {
    let table = "## Context Usage\n\n**Model:** claude-fable-5-2  \n**Tokens:** 255.7k / 1m (26%)\n\n### Estimated usage by category\n\n| Category | Tokens | Percentage |\n|----------|--------|------------|\n| System prompt | 4.5k | 0.4% |\n| System tools | 3.4k | 0.3% |\n| MCP server instructions | 1.1k | 0.1% |\n| Memory files | 4.3k | 0.4% |\n| Skills | 10k | 1.0% |\n| Messages | 232.5k | 23.2% |\n| Free space | 711.3k | 71.1% |\n| Autocompact buffer | 33k | 3.3% |\n\n### MCP Tools\n\n| Tool | Server | Tokens |\n|------|--------|--------|\n| mcp__x__y | x | 1.2k |\n";
    serde_json::json!({"type":"user","isMeta":true,"timestamp":"2026-11-23T02:22:39.372Z","message":{"role":"user","content":table}})
}
fn claude_window(model: &str) -> Option<u64> {
    // Owner-approved CHAT-USAGE table (needs 66/121); standard 200k windows:
    // https://platform.claude.com/docs/en/build-with-claude/context-windows
    // 5.5 IDs advertise 1M in https://platform.claude.com/docs/en/models/overview; leave them Unknown here.
    // Never infer a window from a prefix or strip a [1m] suffix; >200k usage is Unknown.
    const MODELS: &[&str] = &[
        "claude-opus-4-20250514",
        "claude-opus-4-1-20250805",
        "claude-sonnet-4-20250514",
        "claude-sonnet-4-5-20250929",
        "claude-haiku-4-5-20251001",
        "claude-opus-4-5-20251101",
    ];
    MODELS.contains(&model).then_some(200_000)
}

#[cfg(test)]
#[path = "session_context_tests.rs"]
mod tests;
