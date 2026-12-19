//! VC1 part A: when the core sees a new Claude Code or Codex version, the canary runs one cheap turn of its own on the
//! owner's default account, if enabled, so the seats that wait for that version's delivery (`delivery`) need not wait for
//! one of the owner's sessions. The turn is an ordinary core session: a throwaway folder under `<home>/canary`, a
//! fixed one-word prompt, the agent's lightest level (Claude `--model haiku` and no tools; Codex low effort and a
//! read-only sandbox; Claude also without the owner's MCP servers and connectors, in Ask mode), as launch arguments.
//! Claude still records the folder's trust in its own config and keeps a transcript, as for Home folders. The delivery
//! steps are read by `delivery` as for any session; one miss on this turn is a failure (its card, and the seats keep waiting).
//! After its verdict or `LIMIT` the session is closed, the folder removed, and one line goes to the Home room.
//!
//! Once per agent version (`Record::turned`, kept on disk), never in a test core (`delivery::checks`), and only while
//! the owner's setting `agents.version_check_turn` is `true`.
use super::{Kept, build, delivery, key, name, save, with};
use crate::api::{AgentKind, StartSession};
use crate::sessions::Sessions;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The owner's switch (`settings.json` `features`); absent means off.
pub(crate) const SETTING: &str = "agents.version_check_turn";
const PROMPT: &str = "Reply with the single word ok. Use no tools.";
/// Longer than a step's limit after Enter plus one after the agent goes quiet (`delivery::STEP_LIMIT`), so a slow
/// turn still gets its verdict there.
const LIMIT: Duration = Duration::from_secs(300);
/// How often the core's loop looks for a version to check.
const EVERY: Duration = Duration::from_secs(5);
/// How many agent versions per agent `Record::turned` remembers.
const TURNED_MAX: usize = 8;

/// The turn in progress for one agent: its session once started, and when it was claimed.
pub(crate) struct Turn {
    session: Option<String>,
    since: Instant,
    /// The step this turn missed (`delivery::missed`), its verdict.
    pub(super) missed: Option<&'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Ok,
    Failed(String),
    NoAnswer,
    /// The core stopped first: no line, the turn's row is closed at the next core's open.
    Stopped,
}

/// Whether session `id` is the canary's own turn for agent `k`.
pub(super) fn is_turn(kept: &Kept, k: &str, id: &str) -> bool {
    kept.turns
        .get(k)
        .is_some_and(|t| t.session.as_deref() == Some(id))
}

/// A folder of the canary's own turn: the core made it and nothing in it is the user's, so its folder-trust question
/// is the core's to answer (`sessions/observe.rs`) and closing its session files no project in the tree. Lexical, so
/// it holds once the folder is gone (a restored row of a turn a stopped core left); the folder is made from `home`
/// canonicalized, so either spelling of `home` matches.
pub(crate) fn turn_folder(home: &Path, folder: &Path) -> bool {
    let under = |root: &Path| {
        folder.parent() == Some(root.join("canary").as_path())
            && folder
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("turn-"))
    };
    let plain = folder.components().all(|c| {
        !matches!(
            c,
            std::path::Component::ParentDir | std::path::Component::CurDir
        )
    });
    plain && (under(home) || home.canonicalize().is_ok_and(|h| under(&h)))
}

/// The next agent version that needs its turn: this build's record, its delivery not yet seen and no turn run for it.
/// Marked run (on disk) before it is returned, so it is never run twice; one turn at a time per home.
fn claim(home: &Path) -> Option<(AgentKind, String)> {
    if !delivery::checks(home) {
        return None;
    }
    with(home, |kept| {
        if !kept.turns.is_empty() {
            return None;
        }
        let (k, r) = kept.state.iter_mut().find(|(_, r)| {
            r.build == build() && !r.turned.contains(&r.version) && !delivery::checked(r)
        })?;
        r.turned.push(r.version.clone());
        let over = r.turned.len().saturating_sub(TURNED_MAX);
        r.turned.drain(..over);
        let (k, version) = (k.clone(), r.version.clone());
        let kind = [AgentKind::Claude, AgentKind::Codex]
            .into_iter()
            .find(|kind| key(*kind) == Some(k.as_str()))?;
        let turn = Turn {
            session: None,
            since: Instant::now(),
            missed: None,
        };
        kept.turns.insert(k, turn);
        save(home, &kept.state);
        Some((kind, version))
    })
}

fn started(home: &Path, k: &str, id: &str) {
    with(home, |kept| {
        if let Some(t) = kept.turns.get_mut(k) {
            t.session = Some(id.into());
        }
    });
}

/// The turn's verdict once there is one: the delivery seen (by this turn or any session), the step this turn missed,
/// or no answer within `limit`.
fn verdict(home: &Path, k: &str, limit: Duration) -> Option<Verdict> {
    with(home, |kept| {
        let t = kept.turns.get(k)?;
        if kept.state.get(k).is_some_and(delivery::checked) {
            return Some(Verdict::Ok);
        }
        match t.missed {
            Some(why) => Some(Verdict::Failed(why.into())),
            None => (t.since.elapsed() >= limit).then_some(Verdict::NoAnswer),
        }
    })
}

fn claim_enabled(registry: &Mutex<Sessions>) -> Option<(std::path::PathBuf, AgentKind, String)> {
    let home = {
        let sessions = registry.lock().ok()?;
        if sessions.feature::<bool>(SETTING) != Some(true) {
            return None;
        }
        sessions.home().to_path_buf()
    };
    let (kind, version) = claim(&home)?;
    Some((home, kind, version))
}

/// The core's loop, every tick: a version that needs its turn gets it on a thread of its own.
pub(crate) fn watch(registry: &Arc<Mutex<Sessions>>) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|l| l.elapsed() < EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    let Some((home, kind, version)) = claim_enabled(registry) else {
        return;
    };
    let registry = registry.clone();
    let spawned = std::thread::Builder::new()
        .name("agent-check".into())
        .spawn(move || run(&registry, &home, kind, &version, LIMIT));
    if let Err(e) = spawned {
        eprintln!("agent check: no thread ({e})");
    }
}

/// One turn, start to close, and its line in the Home room. The turn's slot is freed however it ends.
pub(super) fn run(
    registry: &Mutex<Sessions>,
    home: &Path,
    kind: AgentKind,
    version: &str,
    limit: Duration,
) {
    let k = key(kind).unwrap_or_default();
    struct Free<'a>(&'a Path, &'a str);
    impl Drop for Free<'_> {
        fn drop(&mut self) {
            with(self.0, |kept| kept.turns.remove(self.1));
        }
    }
    let _free = Free(home, k);
    let number = version.split_whitespace().next().unwrap_or(version);
    let (id, v) = match turn(registry, home, kind, k, number, limit) {
        Ok(done) => done,
        Err(e) => {
            eprintln!("agent check: {k} {version}: {e}");
            return;
        }
    };
    let body = match v {
        Verdict::Ok => format!("Checked {} {number}: delivery ok", name(k)),
        Verdict::Failed(why) => format!("Checked {} {number}: {why}", name(k)),
        Verdict::NoAnswer => format!(
            "Checked {} {number}: no answer in {} minutes; seats on it wait for a session's first message",
            name(k),
            limit.as_secs() / 60
        ),
        Verdict::Stopped => return,
    };
    note(home, &id, body);
}

fn lock(registry: &Mutex<Sessions>) -> Result<std::sync::MutexGuard<'_, Sessions>, String> {
    registry
        .lock()
        .map_err(|_| "session registry unavailable".into())
}

fn turn(
    registry: &Mutex<Sessions>,
    home: &Path,
    kind: AgentKind,
    k: &str,
    number: &str,
    limit: Duration,
) -> Result<(String, Verdict), String> {
    let dir = home
        .join("canary")
        .join(format!("turn-{k}-{}", crate::store::new_id()?));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let out = turn_in(registry, home, kind, k, number, limit, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn turn_in(
    registry: &Mutex<Sessions>,
    home: &Path,
    kind: AgentKind,
    k: &str,
    number: &str,
    limit: Duration,
    dir: &Path,
) -> Result<(String, Verdict), String> {
    let start = start(kind, dir, &format!("{} {number} check", name(k)));
    // As a schedule's start: the owner's (default account), prepared off the lock, started under it.
    let launch = lock(registry)?.launch_as(None, start, false)?;
    let mut launch = launch.prepare()?;
    let id = {
        let mut sessions = lock(registry)?;
        if sessions.stopped() {
            return Err("core is stopping".into());
        }
        let id = sessions.start(&launch)?.id;
        launch.committed = true;
        started(home, k, &id);
        if let Err(e) = sessions.prompt_as_user(&id, PROMPT.into()) {
            eprintln!("agent check: {id}: prompt not sent: {e}");
        }
        id
    };
    let v = loop {
        if let Some(v) = verdict(home, k, limit) {
            break v;
        }
        if lock(registry)?.stopped() {
            break Verdict::Stopped;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    if let Err(e) = lock(registry)?.close(&id, true, false) {
        eprintln!("agent check: {id}: not closed: {e}");
    }
    Ok((id, v))
}

/// The turn's start: the lightest level as launch arguments only (as the team's Light level picks it).
pub(crate) fn start(kind: AgentKind, dir: &Path, label: &str) -> StartSession {
    let (model, effort, args) = match kind {
        // No tools, no MCP server or claude.ai connector of the owner's (strict with no config), and an explicit Ask
        // mode so the owner's stored Full access never reaches this unattended turn.
        AgentKind::Claude => (
            Some("haiku"),
            None,
            [
                "--tools",
                "",
                "--strict-mcp-config",
                "--permission-mode",
                "manual",
            ]
            .map(String::from)
            .to_vec(),
        ),
        // The folder is trusted for this run only (a `-c` override, never written to Codex's config); no MCP server of
        // the owner's (`NO_MCP_ARG`, turned off by name in `prepare`).
        _ => (
            None,
            Some("low"),
            vec![
                crate::api::NO_MCP_ARG.into(),
                "--sandbox".into(),
                "read-only".into(),
                "-c".into(),
                format!(
                    "projects={{{}={{trust_level=\"trusted\"}}}}",
                    serde_json::to_string(&dir.to_string_lossy()).unwrap_or_default()
                ),
            ],
        ),
    };
    StartSession {
        kind,
        project: dir.to_path_buf(),
        worktree: false,
        label: label.into(),
        args,
        model: model.map(Into::into),
        effort: effort.map(Into::into),
        resume: None,
        account: None,
    }
}

/// The one quiet line, in the Home room, to the person.
fn note(home: &Path, id: &str, body: String) {
    use crate::room::{By, Draft, Kind, Log, PERSON};
    let log = Log::open(home, &crate::team::Team::open(home).home());
    if let Err(e) = log.name_seat(id, "Version check") {
        eprintln!("agent check: seat not named: {e}");
    }
    let sent = log.event(Draft {
        kind: Kind::Message,
        from: id.into(),
        to: PERSON.into(),
        thread: None,
        reply_to: None,
        body,
        created_by: By::Core,
        peers: false,
    });
    if let Err(e) = sent {
        eprintln!("agent check: line not noted: {e}");
    }
}

/// Tests: the Home room's lines, and a claim and its turn on this thread with a short `limit`.
#[cfg(test)]
pub(crate) fn room(home: &Path) -> Vec<String> {
    crate::room::Log::open(home, &crate::team::Team::open(home).home())
        .read()
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.body)
        .collect()
}
#[cfg(test)]
pub(crate) fn turn_now(registry: &Mutex<Sessions>, home: &Path, limit: Duration) -> bool {
    let Some((claimed_home, kind, version)) = claim_enabled(registry) else {
        return false;
    };
    assert_eq!(claimed_home, home);
    run(registry, home, kind, &version, limit);
    true
}

#[cfg(test)]
mod tests;
