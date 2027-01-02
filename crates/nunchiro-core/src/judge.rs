//! The user's judge (Settings > Team > How this place works), run by the core before a merge into main with no card.
//! The judge's command comes from the user, but the code it runs is the project's, which agents write. So it never acts
//! with the owner's authority:
//! - it runs in a tree that already has its dependencies and build caches: the task's own worktree for a merge into
//!   main, the project's checkout for a goal run's end. The tree must be exactly the reviewed (or judged) commit with no uncommitted change before the run and after it, and which must not hold the core's home or a
//!   credential store;
//! - under a sandbox that writes only in that worktree, the temp folders and the common build caches (`WRITABLE`,
//!   `CACHES`), and reads neither the core's home (its owner token) nor the credential stores (`SECRETS`), with no
//!   `NUNCHIRO_*` variable in its environment;
//! - in a session of its own: every process the core sees in it, or started from it (one that left with `setsid`
//!   included), is marked while it runs (`marks`), so the server refuses an owner call from any of them or below them
//!   (`server::inside_token`), and every one of them is killed when the run ends.
//!
//! Its output comes to the core through pipes; the core keeps the last `LOG_KEEP` bytes (counting what it dropped) and
//! writes the log itself, in its home, which the judge cannot reach.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

/// How long the judge may run before a merge into main with no card.
pub(crate) const LIMIT: Duration = Duration::from_secs(600);
const LOG_KEEP: usize = 64 * 1024;

/// Where a judge may write besides its worktree: the temp folders (`$TMPDIR` too) and `/dev`.
const WRITABLE: [&str; 4] = ["/tmp", "/private/tmp", "/private/var/folders", "/dev"];
/// And the download caches whose content the tools check by hash, under the user's home. Never a folder that holds code
/// run later outside the sandbox: cargo's unpacked crates (`registry/src`) and git checkouts, the pnpm store, Maven's
/// and Gradle's caches, Homebrew's, a tool's binaries, env or config files, nor a toolchain.
const CACHES: [&str; 4] = [
    ".cargo/registry/cache",
    ".cargo/registry/index",
    ".cargo/git/db",
    ".npm/_cacache",
];
/// Files no judge reads, wherever they are: every Nunchiro home's owner token (any copy of a home included).
const SECRET_NAMES: [&str; 1] = ["core.token"];
/// What it may never read or write, under the user's home (as seats are denied), besides the core's home.
const SECRETS: [&str; 14] = [
    ".cargo/credentials.toml",
    ".cargo/credentials",
    ".claude",
    ".codex",
    ".ssh",
    ".nunchiro",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".docker",
    ".kube",
    ".netrc",
    ".git-credentials",
    "Library/Keychains",
];

/// Each run's session leader, with every process the core saw in it (pid and unique id).
static RUNNING: Mutex<BTreeMap<i32, BTreeMap<i32, u64>>> = Mutex::new(BTreeMap::new());

/// The pids an owner call is refused from (with their sessions, groups and everything below them): each run's leader
/// and the processes seen in it.
pub(crate) fn marks() -> BTreeSet<i32> {
    RUNNING
        .lock()
        .map(|r| {
            r.iter()
                .flat_map(|(root, seen)| std::iter::once(*root).chain(seen.keys().copied()))
                .collect()
        })
        .unwrap_or_default()
}

/// The server's owner check: a judge run is never the owner, not the run, nor anything in its session or group, nor
/// any process it started that the core saw (one that left with `setsid` included), nor anything below those.
pub(crate) fn outside(peer: &crate::peer::Peer) -> Result<(), String> {
    let marks = marks();
    if !marks.is_empty() && crate::peer::marked(peer, &marks).unwrap_or(true) {
        return Err("a call from inside a judge run".into());
    }
    Ok(())
}

/// Lists (or unlists) a process as a judge run, for the server's guard test.
#[cfg(test)]
pub(crate) fn hold(pid: u32, on: bool) {
    let mut r = RUNNING.lock().unwrap();
    if on {
        r.insert(pid as i32, BTreeMap::new());
    } else {
        r.remove(&(pid as i32));
    }
}

/// One tree to judge: a worktree of the task and the commit that was reviewed there.
pub(crate) struct Tree {
    pub repo: PathBuf,
    pub commit: String,
}

/// Runs `judge` in each tree, in order; the first that fails or times out refuses. A tree must be exactly its reviewed
/// commit with no uncommitted change (ignored files, such as installed dependencies and build caches, are allowed),
/// before the run and again after it.
pub(crate) fn run(
    judge: &str,
    trees: &[Tree],
    home: &Path,
    limit: Duration,
    log: &Path,
) -> Result<(), String> {
    let user = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    run_as(judge, trees, home, &user, limit, log)
}

/// `run`, with the user's home named (a test names a folder of its own).
fn run_as(
    judge: &str,
    trees: &[Tree],
    home: &Path,
    user: &Path,
    limit: Duration,
    log: &Path,
) -> Result<(), String> {
    let ring = Arc::new(Mutex::new(Ring::default()));
    let mut outcome = Ok(());
    for tree in trees {
        if let Err(e) = holds_no_secret(&tree.repo, home, user) {
            outcome = Err(e);
            break;
        }
        if !at(tree) {
            outcome = Err(format!(
                "{} is not exactly the reviewed commit {} with no uncommitted change: the judge did not run and nothing was merged",
                tree.repo.display(),
                tree.commit
            ));
            break;
        }
        outcome = one(judge, &tree.repo, home, user, limit, &ring, log);
        if outcome.is_ok() && !at(tree) {
            outcome = Err(format!(
                "{} changed while the judge ran (its commit or its files): nothing was merged",
                tree.repo.display()
            ));
        }
        if outcome.is_err() {
            break;
        }
    }
    // The core writes the log: the judge only ever had its pipes.
    let kept = ring.lock().map(|r| r.text()).unwrap_or_default();
    let written = log
        .parent()
        .map_or(Ok(()), crate::store::private_dir)
        .and_then(|_| crate::store::atomic_write(log, &kept));
    if let Err(e) = written {
        crate::digest::faults::record(
            home,
            crate::digest::faults::Place::Tasks,
            format_args!("judge output not kept in {}: {e}", log.display()),
        );
    }
    outcome
}

/// The last `LOG_KEEP` bytes of a run's output, and how many came before them.
#[derive(Default)]
struct Ring {
    kept: VecDeque<u8>,
    dropped: u64,
}
impl Ring {
    fn push(&mut self, bytes: &[u8]) {
        self.kept.extend(bytes);
        let over = self.kept.len().saturating_sub(LOG_KEEP);
        if over > 0 {
            self.kept.drain(..over);
            self.dropped += over as u64;
        }
    }
    fn text(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.dropped > 0 {
            out.extend_from_slice(format!("({} earlier bytes dropped)\n", self.dropped).as_bytes());
        }
        out.extend(self.kept.iter());
        out
    }
}

/// Whether the tree's HEAD is its reviewed commit and `git status --porcelain` shows no change but the rules file.
fn at(tree: &Tree) -> bool {
    let read = |args: &[&str]| {
        crate::process::git_read(&tree.repo, args, Duration::from_secs(30))
            .ok()
            .map(|o| String::from_utf8_lossy(&o).trim().to_string())
    };
    read(&["rev-parse", "HEAD"]).as_deref() == Some(tree.commit.as_str())
        // The place's own rules file (Settings writes it) is no change of the work; the status is read untrimmed.
        && crate::auto_pull::dirty_at(&tree.repo).is_ok_and(|dirty| !dirty)
}

fn canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The folders the judge may never read or write: the core's home and the credential stores.
fn secrets(home: &Path, user: &Path) -> Vec<PathBuf> {
    SECRETS
        .iter()
        .map(|d| canon(user).join(d))
        .chain(std::iter::once(canon(home)))
        .collect()
}

/// A tree that holds the core's home or a credential store (a project at the home folder) is never judged: the
/// sandbox lets the judge reach all of its tree.
fn holds_no_secret(tree: &Path, home: &Path, user: &Path) -> Result<(), String> {
    let tree = canon(tree);
    match secrets(home, user)
        .into_iter()
        .find(|s| s.starts_with(&tree))
    {
        Some(s) => Err(format!(
            "the judge does not run in {}: it holds {}, which a judge may never reach; nothing was merged",
            tree.display(),
            s.display()
        )),
        None => Ok(()),
    }
}

fn quoted(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or("a path the sandbox cannot name")?;
    if s.contains(['"', '\\']) {
        return Err(format!("a path the sandbox cannot name: {s}"));
    }
    Ok(format!("\"{s}\""))
}

/// The judge's sandbox: writes only where `WRITABLE`, `CACHES` and its tree say; never a read or write of the secrets.
fn profile(home: &Path, user: &Path, tree: &Path) -> Result<String, String> {
    let tree = canon(tree);
    let mut writable: Vec<PathBuf> = WRITABLE.iter().map(PathBuf::from).collect();
    writable.extend(std::env::var_os("TMPDIR").map(|t| canon(Path::new(&t))));
    writable.extend(CACHES.iter().map(|c| canon(user).join(c)));
    // Cargo's target folder when the environment names one, unless it sits in a dot folder of the home (a tool's own).
    writable.extend(
        std::env::var_os("CARGO_TARGET_DIR")
            .map(|t| canon(Path::new(&t)))
            .filter(|t| !in_dot_folder(t, user)),
    );
    writable.push(tree.clone());
    let allow = writable
        .iter()
        .map(|w| quoted(w).map(|q| format!("(subpath {q})")))
        .collect::<Result<Vec<_>, _>>()?
        .join(" ");
    let mut s =
        format!("(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write* {allow})\n");
    // What the judge measures stays as reviewed: never the tree's git data (its hooks, its config).
    s.push_str(&format!(
        "(deny file-write* (subpath {}))\n",
        quoted(&tree.join(".git"))?
    ));
    for dir in secrets(home, user) {
        s.push_str(&format!(
            "(deny file-read* file-write* (require-all (subpath {}) (require-not (subpath {}))))\n",
            quoted(&dir)?,
            quoted(&tree)?
        ));
    }
    for name in SECRET_NAMES {
        s.push_str(&format!(
            "(deny file-read* file-write* (regex #\"/{}$\"))\n",
            name.replace('.', "\\.")
        ));
    }
    Ok(s)
}

/// Whether `path` is inside a dot folder of the user's home (`~/.cargo`, `~/.config`, ...) or is the home itself.
fn in_dot_folder(path: &Path, user: &Path) -> bool {
    let user = canon(user);
    match path.strip_prefix(&user) {
        Ok(rest) => rest
            .components()
            .next()
            .is_none_or(|c| c.as_os_str().to_string_lossy().starts_with('.')),
        Err(_) => false,
    }
}

/// The processes of a run: its session, its group, and the children of any process already seen (one that called
/// `setsid` among them), found by walking the process table until it holds no new one.
fn record(root: i32) {
    let Ok(pids) = crate::peer::all_pids() else {
        return;
    };
    for _ in 0..4 {
        let seen: BTreeSet<i32> = RUNNING
            .lock()
            .map(|r| {
                r.get(&root)
                    .map(|m| m.keys().copied().collect())
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let mut found = BTreeMap::new();
        for &pid in &pids {
            if pid <= 1 || seen.contains(&pid) {
                continue;
            }
            let Ok((ppid, sid, group, id)) = crate::peer::facts(pid) else {
                continue;
            };
            // A process seen leads its own session or group after `setsid`: what it starts there is the run's too, also
            // once its parent is gone.
            if pid == root
                || sid == root
                || group == root
                || ppid == root
                || seen.contains(&ppid)
                || seen.contains(&sid)
                || seen.contains(&group)
            {
                found.insert(pid, id);
            }
        }
        if found.is_empty() {
            break;
        }
        if let Ok(mut r) = RUNNING.lock()
            && let Some(m) = r.get_mut(&root)
        {
            m.extend(found);
        }
    }
}

/// Kills every process of the run the core saw, as long as each pid is still that process.
fn kill_all(root: i32) {
    record(root);
    let seen = RUNNING
        .lock()
        .ok()
        .and_then(|r| r.get(&root).cloned())
        .unwrap_or_default();
    // SAFETY: plain signals to the run's own group and to processes whose identity was just checked.
    unsafe {
        libc::killpg(root, libc::SIGKILL);
    }
    for (pid, id) in seen {
        if crate::peer::facts(pid).is_ok_and(|(_, _, _, now)| now == id) {
            // Its group too: a `setsid` child leads one, and what it started stays in it.
            unsafe {
                libc::killpg(pid, libc::SIGKILL);
                libc::kill(pid, libc::SIGKILL);
            }
        }
    }
}

/// The first path in the output that the sandbox refused, so the refusal says what the judge was not let write.
fn denied(output: &str) -> Option<String> {
    // "sh: /path: Operation not permitted": the path is the part just before the reason.
    output.lines().find_map(|l| {
        let before = &l[..l.find("Operation not permitted")?];
        let path = before
            .trim_end()
            .trim_end_matches(':')
            .rsplit(": ")
            .next()?
            .trim();
        path.starts_with('/').then(|| path.to_string())
    })
}

fn one(
    judge: &str,
    tree: &Path,
    home: &Path,
    user: &Path,
    limit: Duration,
    ring: &Arc<Mutex<Ring>>,
    log: &Path,
) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if let Ok(mut r) = ring.lock() {
        r.push(format!("$ {judge}   (in {})\n", tree.display()).as_bytes());
    }
    let mut c = crate::process::command("/usr/bin/sandbox-exec");
    c.arg("-p")
        .arg(profile(home, user, tree)?)
        .arg("/bin/sh")
        .arg("-c")
        .arg(judge);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("NUNCHIRO") {
            c.env_remove(name);
        }
    }
    c.current_dir(tree)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // SAFETY: `setsid` only, between fork and exec: the run leads a session (and a group) of its own.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c
        .spawn()
        .map_err(|e| format!("the judge `{judge}` did not start: {e}"))?;
    let root = child.id() as i32;
    if let Ok(mut r) = RUNNING.lock() {
        r.insert(root, BTreeMap::new());
    }
    // Two readers keep the end of the output in memory; nothing reaches the disk while the run lasts.
    let (done_tx, done_rx) = mpsc::channel();
    let pipes: Vec<Box<dyn Read + Send>> = vec![
        Box::new(child.stdout.take().expect("piped")),
        Box::new(child.stderr.take().expect("piped")),
    ];
    for mut pipe in pipes {
        let (ring, done) = (ring.clone(), done_tx.clone());
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 * 1024];
            while let Ok(n) = pipe.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut r) = ring.lock() {
                    r.push(&buf[..n]);
                }
            }
            let _ = done.send(());
        });
    }
    let deadline = Instant::now() + limit;
    let mut next_look = Instant::now();
    let status = loop {
        if Instant::now() >= next_look {
            record(root);
            next_look = Instant::now() + Duration::from_millis(100);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => break Err(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break Err(()),
        }
    };
    kill_all(root);
    if status.is_err() {
        let _ = child.wait();
    }
    // A process that kept a pipe open is dead by now; a reader still waiting after that is left behind.
    for _ in 0..2 {
        let _ = done_rx.recv_timeout(Duration::from_secs(3));
    }
    if let Ok(mut r) = RUNNING.lock() {
        r.remove(&root);
    }
    let said = || {
        let text = ring
            .lock()
            .map(|r| String::from_utf8_lossy(&r.text()).into_owned())
            .unwrap_or_default();
        match denied(&text) {
            Some(path) => {
                let line = format!(
                    "(the sandbox denied writing {path}: a judge writes only in its worktree, the temp folders and the build caches)\n"
                );
                if let Ok(mut r) = ring.lock() {
                    r.push(line.as_bytes());
                }
                format!("; the sandbox denied writing {path}")
            }
            None => String::new(),
        }
    };
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!(
            "the judge `{judge}` failed (exit {}){}: nothing was merged; its output is in {}",
            s.code().map_or("a signal".into(), |c| c.to_string()),
            said(),
            log.display()
        )),
        Err(()) => {
            if let Ok(mut r) = ring.lock() {
                r.push(format!("(stopped after {}s)\n", limit.as_secs()).as_bytes());
            }
            Err(format!(
                "the judge `{judge}` did not finish in {}s: nothing was merged; its output is in {}",
                limit.as_secs(),
                log.display()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    /// A repository with one committed `marker`, the core's home beside it, and the tree to judge at HEAD.
    fn scene(name: &str) -> (PathBuf, PathBuf, Vec<Tree>) {
        let root = std::env::temp_dir().join(format!(
            "nunchiro-judge-{name}-{}",
            crate::store::new_id().unwrap()
        ));
        let (home, repo) = (root.join("home"), root.join("repo"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&repo).unwrap();
        fs::write(home.join("core.token"), "owner-secret").unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("marker"), "committed").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "one"]);
        let head = std::process::Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let commit = String::from_utf8_lossy(&head.stdout).trim().to_string();
        let home = fs::canonicalize(home).unwrap();
        (root, home.clone(), vec![Tree { repo, commit }])
    }

    /// A stand-in for the user's home folder, outside every folder a judge may write (the temp folders are writable).
    fn user_home() -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!(
                "judge-home-{}",
                &crate::store::new_id().unwrap()[..8]
            ));
        fs::create_dir_all(dir.join("Library/LaunchAgents")).unwrap();
        fs::create_dir_all(dir.join(".cargo/registry/cache")).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn the_judge_passes_fails_and_times_out() {
        let (root, home, trees) = scene("runs");
        let log = home.join("judge/t1.log");
        let limit = Duration::from_secs(20);
        run(
            "grep -q committed marker && echo judged",
            &trees,
            &home,
            limit,
            &log,
        )
        .unwrap();
        assert!(fs::read_to_string(&log).unwrap().contains("judged"));
        let e = run("echo broken >&2; exit 3", &trees, &home, limit, &log).unwrap_err();
        assert!(
            e.contains("failed (exit 3)") && e.contains("nothing was merged"),
            "{e}"
        );
        assert!(fs::read_to_string(&log).unwrap().contains("broken"));
        let at = Instant::now();
        let e = run("sleep 30", &trees, &home, Duration::from_secs(1), &log).unwrap_err();
        assert!(e.contains("did not finish in 1s"), "{e}");
        assert!(at.elapsed() < Duration::from_secs(15));
        let _ = fs::remove_dir_all(root);
    }

    /// The judge runs in the task's own worktree: a tree that is dirty, or not at the reviewed commit, is refused
    /// before the run; one the run changes (a file, or a new commit) is refused after it. Ignored files are allowed.
    #[test]
    fn the_worktree_must_be_the_reviewed_commit_before_and_after_the_run() {
        let (root, home, trees) = scene("tree");
        let log = home.join("judge/t1.log");
        let limit = Duration::from_secs(20);
        let repo = trees[0].repo.clone();
        // Ignored files (dependencies, build output) are fine; the judge sees them.
        fs::write(repo.join(".gitignore"), "node_modules/\n").unwrap();
        git(&repo, &["add", ".gitignore"]);
        git(&repo, &["commit", "-q", "-m", "ignore"]);
        let head = std::process::Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        let trees = vec![Tree {
            repo: repo.clone(),
            commit: String::from_utf8_lossy(&head.stdout).trim().to_string(),
        }];
        fs::create_dir_all(repo.join("node_modules")).unwrap();
        fs::write(repo.join("node_modules/dep.js"), "ok").unwrap();
        run("test -f node_modules/dep.js", &trees, &home, limit, &log).unwrap();
        // Dirty before the run: refused, and the judge does not run.
        fs::write(repo.join("marker"), "edited").unwrap();
        let e = run("touch ran", &trees, &home, limit, &log).unwrap_err();
        assert!(
            e.contains("not exactly the reviewed commit") && !repo.join("ran").exists(),
            "{e}"
        );
        git(&repo, &["checkout", "--", "marker"]);
        // Changed by the run: a file, then a commit. Both refused after it.
        let e = run("echo more >> marker", &trees, &home, limit, &log).unwrap_err();
        assert!(e.contains("changed while the judge ran"), "{e}");
        git(&repo, &["checkout", "--", "marker"]);
        let e = run(
            "git -c user.name=j -c user.email=j@j commit -q --allow-empty -m sneak",
            &trees,
            &home,
            limit,
            &log,
        )
        .unwrap_err();
        // The sandbox denies the commit's write to .git: the run fails and HEAD stays the reviewed commit.
        assert!(e.contains("failed"), "{e}");
        let now = std::process::Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&now.stdout).trim(), trees[0].commit);
        let _ = fs::remove_dir_all(root);
    }

    /// The judge never has the owner's means: the core's home (its owner token) cannot be read, and no NUNCHIRO_*
    /// variable reaches it.
    #[test]
    fn the_judge_cannot_read_the_owner_token() {
        let (root, home, trees) = scene("owner");
        let log = home.join("judge/t1.log");
        let limit = Duration::from_secs(20);
        let token = home.join("core.token");
        let e = run(
            &format!("cat '{}'", token.display()),
            &trees,
            &home,
            limit,
            &log,
        )
        .unwrap_err();
        assert!(e.contains("failed"), "{e}");
        assert!(!fs::read_to_string(&log).unwrap().contains("owner-secret"));
        // SAFETY: a name no other test reads; every NUNCHIRO_* variable is dropped from the judge's environment.
        unsafe { std::env::set_var("NUNCHIRO_JUDGE_PROBE", "x") };
        run(
            "test -z \"$NUNCHIRO_JUDGE_PROBE\"",
            &trees,
            &home,
            limit,
            &log,
        )
        .unwrap();
        let _ = fs::remove_dir_all(root);
    }

    /// Writes go only to the worktree, the temp folders and the build caches. A login file or a launch agent of the
    /// user is denied, and the refusal names the path.
    #[test]
    fn the_judge_writes_only_where_it_may() {
        let (root, home, trees) = scene("writes");
        let user = user_home();
        let log = home.join("judge/t1.log");
        let limit = Duration::from_secs(20);
        let tmp = std::env::temp_dir().join(format!(
            "judge-ok-{}",
            &crate::store::new_id().unwrap()[..8]
        ));
        let ok = format!(
            "touch inside && rm inside && touch '{}' && touch '{}/.cargo/registry/cache/built'",
            tmp.display(),
            user.display()
        );
        run_as(&ok, &trees, &home, &user, limit, &log).unwrap();
        assert!(tmp.exists() && user.join(".cargo/registry/cache/built").exists());
        // A login file, a launch agent, and the tool files that run later (cargo's env and config, a cargo binary).
        for target in [
            ".zshenv",
            "Library/LaunchAgents/x.plist",
            ".cargo/env",
            ".cargo/config.toml",
        ] {
            let e = run_as(
                &format!("echo bad > '{}'", user.join(target).display()),
                &trees,
                &home,
                &user,
                limit,
                &log,
            )
            .unwrap_err();
            assert!(
                e.contains(&format!(
                    "the sandbox denied writing {}",
                    user.join(target).display()
                )),
                "{e}"
            );
            assert!(!user.join(target).exists());
            assert!(
                fs::read_to_string(&log)
                    .unwrap()
                    .contains("the sandbox denied writing")
            );
        }
        // The tree's git data (a hook that would run later) and the caches that hold code run later outside the sandbox
        // (cargo's unpacked crates and git checkouts, the pnpm store) are never written.
        for dir in [
            ".cargo/registry/src",
            ".cargo/git/checkouts",
            "Library/pnpm/store",
        ] {
            fs::create_dir_all(user.join(dir)).unwrap();
        }
        for target in [
            trees[0].repo.join(".git/hooks/x"),
            user.join(".cargo/registry/src/x.rs"),
            user.join(".cargo/git/checkouts/x.rs"),
            user.join("Library/pnpm/store/x.js"),
        ] {
            let e = run_as(
                &format!("echo bad > '{}'", target.display()),
                &trees,
                &home,
                &user,
                limit,
                &log,
            )
            .unwrap_err();
            assert!(e.contains("failed") && !target.exists(), "{e}");
        }
        // A tree that holds a credential store (a project at the home folder) is never judged.
        let at_home = vec![Tree {
            repo: user.clone(),
            commit: "0".into(),
        }];
        let e = run_as("true", &at_home, &home, &user, limit, &log).unwrap_err();
        assert!(e.contains("which a judge may never reach"), "{e}");
        let _ = fs::remove_file(tmp);
        let _ = fs::remove_dir_all(user);
        let _ = fs::remove_dir_all(root);
    }

    /// A process that left the run's session with `setsid` is still the run's: it is killed when the run ends.
    #[test]
    fn a_setsid_child_does_not_outlive_the_run() {
        let (root, home, trees) = scene("setsid");
        let log = home.join("judge/t1.log");
        let pidfile = std::env::temp_dir().join(format!(
            "judge-pid-{}",
            &crate::store::new_id().unwrap()[..8]
        ));
        let script = format!(
            "python3 -c 'import os,time; os.setsid(); open(\"{}\",\"w\").write(str(os.getpid())); time.sleep(60)' & sleep 1",
            pidfile.display()
        );
        run(&script, &trees, &home, Duration::from_secs(20), &log).unwrap();
        let pid: i32 = fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        // SAFETY: signal 0 only asks whether the process exists.
        while unsafe { libc::kill(pid, 0) } == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_ne!(
            unsafe { libc::kill(pid, 0) },
            0,
            "the setsid child {pid} survived"
        );
        let _ = fs::remove_file(pidfile);
        let _ = fs::remove_dir_all(root);
    }

    /// A `setsid` child's own child, left behind when that child exits (its parent is then launchd), is still the run's:
    /// it is killed when the run ends.
    #[test]
    fn a_setsid_childs_child_does_not_outlive_the_run() {
        let (root, home, trees) = scene("grandchild");
        let log = home.join("judge/t1.log");
        let pidfile = std::env::temp_dir().join(format!(
            "judge-gpid-{}",
            &crate::store::new_id().unwrap()[..8]
        ));
        let script = format!(
            "python3 -c 'import os,time\nos.setsid()\nif os.fork() == 0:\n    open(\"{}\",\"w\").write(str(os.getpid()))\n    time.sleep(60)\ntime.sleep(0.5)' & sleep 1.5",
            pidfile.display()
        );
        run(&script, &trees, &home, Duration::from_secs(20), &log).unwrap();
        let pid: i32 = fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        // SAFETY: signal 0 only asks whether the process exists.
        while unsafe { libc::kill(pid, 0) } == 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_ne!(
            unsafe { libc::kill(pid, 0) },
            0,
            "the setsid child's child {pid} survived"
        );
        let _ = fs::remove_file(pidfile);
        let _ = fs::remove_dir_all(root);
    }

    /// No judge reads a Nunchiro owner token, wherever it lies (another home, a copy of one).
    #[test]
    fn no_core_token_is_read_anywhere() {
        let (root, home, trees) = scene("anytoken");
        let other = std::env::temp_dir().join(format!(
            "judge-rc-{}",
            &crate::store::new_id().unwrap()[..8]
        ));
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("core.token"), "rc-secret").unwrap();
        fs::write(other.join("plain.txt"), "fine").unwrap();
        let log = home.join("judge/t1.log");
        run(
            &format!("cat '{}/plain.txt'", other.display()),
            &trees,
            &home,
            Duration::from_secs(20),
            &log,
        )
        .unwrap();
        let e = run(
            &format!("cat '{}/core.token'", other.display()),
            &trees,
            &home,
            Duration::from_secs(20),
            &log,
        )
        .unwrap_err();
        assert!(e.contains("failed"), "{e}");
        assert!(!fs::read_to_string(&log).unwrap().contains("rc-secret"));
        let _ = fs::remove_dir_all(other);
        let _ = fs::remove_dir_all(root);
    }

    /// The core keeps only the end of the output, while it runs too: 4 MB (64x LOG_KEEP) never makes a big log.
    #[test]
    fn a_flood_of_output_keeps_only_its_end() {
        let (root, home, trees) = scene("flood");
        let log = home.join("judge/t1.log");
        run(
            "head -c 4000000 /dev/zero | tr '\\0' a; echo; echo the-end",
            &trees,
            &home,
            Duration::from_secs(120),
            &log,
        )
        .unwrap();
        let kept = fs::read_to_string(&log).unwrap();
        assert!(kept.len() <= LOG_KEEP + 200, "{}", kept.len());
        assert!(kept.contains("earlier bytes dropped") && kept.contains("the-end"));
        let _ = fs::remove_dir_all(root);
    }
}
