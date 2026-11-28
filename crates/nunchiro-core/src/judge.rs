//! The user's judge (Settings > Team > How this place works), run by the core before a merge into main with no card.
//! The judge's command comes from the user, but the code it runs is the project's, which agents write. So it never acts
//! with the owner's authority:
//! - it runs in the task's own worktree (its dependencies and build caches are there), which must be exactly the reviewed
//!   commit with no uncommitted change before the run and after it;
//! - under a sandbox that denies reading the core's home (its owner token among them) and the credential stores seats
//!   are denied, with no `NUNCHIRO_*` variable in its environment;
//! - and, as a second guard, its process group is listed while it runs (`running`), so the server refuses an owner call
//!   from any process that descends from it (`server::inside_token`).
//!
//! Its output (stdout and stderr) goes to a log in the core's home; the last `LOG_KEEP` bytes are kept.
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

/// How long the judge may run before a merge into main with no card.
pub(crate) const LIMIT: Duration = Duration::from_secs(600);
const LOG_KEEP: u64 = 64 * 1024;

static RUNNING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

/// The process groups of the judge runs under way (each is a child of the core and leads its own group).
pub(crate) fn running() -> Vec<u32> {
    RUNNING
        .lock()
        .map(|r| r.iter().copied().collect())
        .unwrap_or_default()
}

/// Lists (or unlists) a process group as a judge run, for the server's guard test.
#[cfg(test)]
pub(crate) fn hold(pid: u32, on: bool) {
    let mut r = RUNNING.lock().unwrap();
    if on {
        r.insert(pid);
    } else {
        r.remove(&pid);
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
    if let Some(dir) = log.parent() {
        crate::store::private_dir(dir)?;
    }
    let mut out = fs::File::create(log).map_err(|e| format!("the judge's log: {e}"))?;
    let mut outcome = Ok(());
    for tree in trees {
        if !at(tree) {
            outcome = Err(format!(
                "{} is not exactly the reviewed commit {} with no uncommitted change: the judge did not run and nothing was merged",
                tree.repo.display(),
                tree.commit
            ));
            break;
        }
        outcome = one(judge, &tree.repo, home, limit, &mut out, log);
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
    drop(out);
    keep_tail(log);
    outcome
}

/// Whether the tree's HEAD is its reviewed commit and `git status --porcelain` shows no change but the rules file.
fn at(tree: &Tree) -> bool {
    let read = |args: &[&str]| {
        crate::process::git_read(&tree.repo, args, Duration::from_secs(30))
            .ok()
            .map(|o| String::from_utf8_lossy(&o).trim().to_string())
    };
    read(&["rev-parse", "HEAD"]).as_deref() == Some(tree.commit.as_str())
        // The place's own rules file (Settings writes it) is no change of the work.
        && read(&["status", "--porcelain", "--untracked-files=all"]).is_some_and(|s| !crate::auto_pull::dirty(&s))
}

fn quoted(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or("a path the sandbox cannot name")?;
    if s.contains(['"', '\\']) {
        return Err(format!("a path the sandbox cannot name: {s}"));
    }
    Ok(format!("\"{s}\""))
}

/// The judge's sandbox: everything a test run needs, but no read or write of the core's home or the credential stores
/// a seat is denied (`sandbox::profile`'s list), whatever the checkout is under.
fn profile(home: &Path, tree: &Path) -> Result<String, String> {
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut s = String::from("(version 1)\n(allow default)\n");
    let user = std::env::var_os("HOME").map(PathBuf::from);
    let mut denied: Vec<PathBuf> = [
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
    ]
    .iter()
    .filter_map(|d| user.as_ref().map(|u| u.join(d)))
    .collect();
    denied.push(canon(home));
    for dir in denied {
        s.push_str(&format!(
            "(deny file-read* file-write* (require-all (subpath {}) (require-not (subpath {}))))\n",
            quoted(&dir)?,
            quoted(&canon(tree))?
        ));
    }
    Ok(s)
}

fn one(
    judge: &str,
    tree: &Path,
    home: &Path,
    limit: Duration,
    out: &mut fs::File,
    log: &Path,
) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let _ = writeln!(out, "$ {judge}   (in {})", tree.display());
    let mut c = crate::process::command("/usr/bin/sandbox-exec");
    c.arg("-p")
        .arg(profile(home, tree)?)
        .arg("/bin/sh")
        .arg("-c")
        .arg(judge);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("NUNCHIRO") {
            c.env_remove(name);
        }
    }
    let err = out.try_clone().map_err(|e| e.to_string())?;
    c.current_dir(tree)
        .stdin(std::process::Stdio::null())
        .stdout(out.try_clone().map_err(|e| e.to_string())?)
        .stderr(err)
        .process_group(0);
    let mut child = c
        .spawn()
        .map_err(|e| format!("the judge `{judge}` did not start: {e}"))?;
    let pid = child.id();
    if let Ok(mut r) = RUNNING.lock() {
        r.insert(pid);
    }
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() >= deadline => break Err(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break Err(()),
        }
    };
    // The whole group goes, whatever it left running, before the pid is forgotten.
    unsafe {
        libc::killpg(pid as i32, libc::SIGKILL);
    }
    if status.is_err() {
        let _ = child.wait();
    }
    if let Ok(mut r) = RUNNING.lock() {
        r.remove(&pid);
    }
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!(
            "the judge `{judge}` failed (exit {}): nothing was merged; its output is in {}",
            s.code().map_or("a signal".into(), |c| c.to_string()),
            log.display()
        )),
        Err(()) => {
            let _ = writeln!(out, "(stopped after {}s)", limit.as_secs());
            Err(format!(
                "the judge `{judge}` did not finish in {}s: nothing was merged; its output is in {}",
                limit.as_secs(),
                log.display()
            ))
        }
    }
}

/// The log keeps its last `LOG_KEEP` bytes: the end of a run says why it failed.
fn keep_tail(log: &Path) {
    let Ok(mut f) = fs::File::open(log) else {
        return;
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len <= LOG_KEEP {
        return;
    }
    let mut tail = Vec::new();
    if f.seek(SeekFrom::Start(len - LOG_KEEP)).is_ok() && f.read_to_end(&mut tail).is_ok() {
        let _ = crate::store::atomic_write(log, &tail);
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

    #[test]
    fn the_judge_passes_fails_and_times_out_on_a_clean_checkout() {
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
        assert!(running().is_empty());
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
        assert!(e.contains("changed while the judge ran"), "{e}");
        let _ = fs::remove_dir_all(root);
    }

    /// The judge never has the owner's means: the core's home (its owner token) cannot be read, and no NUNCHIRO_*
    /// variable reaches it. Only the log's last 64 KB is kept.
    #[test]
    fn the_judge_cannot_read_the_owner_token_and_keeps_the_end_of_its_output() {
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
        run("i=0; while [ $i -lt 3000 ]; do echo line-$i-..............................; i=$((i+1)); done", &trees, &home, limit, &log).unwrap();
        let kept = fs::read_to_string(&log).unwrap();
        assert!(
            kept.len() as u64 <= LOG_KEEP && kept.contains("line-2999"),
            "{}",
            kept.len()
        );
        let _ = fs::remove_dir_all(root);
    }
}
