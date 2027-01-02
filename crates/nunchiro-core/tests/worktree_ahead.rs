//! What the worktree list says about a folder that is not finished: `ahead`, the commits it has and the default branch has
//! not, and `made_at`. A real `nunchiro serve` on a short home with a temp git repo in it; a `git` before the real one in
//! its PATH logs, stops or slows the one read that counts them.
#[path = "fixtures/home.rs"]
mod home;
use home::{cli, git_env::scrubbed};
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant, SystemTime},
};

fn git(dir: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
    let mut run = scrubbed("git");
    let out = run
        .arg("-C")
        .arg(dir)
        .args(who)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {said}");
    String::from_utf8_lossy(&out.stdout).trim().into()
}
fn commit(dir: &Path, words: &str) {
    git(dir, &["commit", "-q", "--allow-empty", "-m", words]);
}

struct Core {
    home: PathBuf,
    process: Child,
}
impl Core {
    fn new() -> Self {
        let home = home::short("wta");
        fs::create_dir_all(home.join("bin")).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.join("bin").display());
        let process = scrubbed(cli::path().to_str().unwrap())
            .arg("serve")
            .env("NUNCHIRO_HOME", &home)
            .env("HOME", &home)
            .env("PATH", path)
            .env_remove("NUNCHIRO_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let core = Self { home, process };
        let start = Instant::now();
        while !core.home.join("window.json").exists() {
            assert!(start.elapsed() < Duration::from_secs(30));
            thread::sleep(Duration::from_millis(10));
        }
        core
    }
    /// A project with one commit; with `github` also its origin's default branch at that commit, "as last fetched".
    fn project(&self, name: &str, github: bool) -> PathBuf {
        let p = self.home.join(name);
        fs::create_dir_all(&p).unwrap();
        git(&p, &["init", "-q", "-b", "main"]);
        commit(&p, "initial");
        if github {
            let url = format!("https://github.com/acme/{name}.git");
            git(&p, &["remote", "add", "origin", &url]);
            git(&p, &["update-ref", "refs/remotes/origin/main", "main"]);
            let head = ["refs/remotes/origin/HEAD", "refs/remotes/origin/main"];
            git(&p, &["symbolic-ref", head[0], head[1]]);
        }
        p
    }
    fn wt(
        home: &Path,
        operation: &str,
        project: Option<&Path>,
        branch: Option<&str>,
    ) -> Vec<Value> {
        let request = json!({"op":"worktree","operation":operation,"project":project,"path":null,"branch":branch,"base":"HEAD","label":""});
        let reply = call(home, serde_json::from_value(request).unwrap()).unwrap();
        serde_json::to_value(reply).unwrap()["worktrees"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn create(&self, project: &Path, branch: &str) -> PathBuf {
        let all = Self::wt(&self.home, "create", Some(project), Some(branch));
        let made = all.iter().find(|w| w["branch"] == branch).unwrap();
        PathBuf::from(made["path"].as_str().unwrap())
    }
    fn facts(&self, path: &Path) -> Value {
        let all = Self::wt(&self.home, "list", None, None);
        let row = all.iter().find(|w| w["path"] == json!(path));
        row.unwrap()["facts"].clone()
    }
    /// The count of commits runs `script` first; every one is a line in the log that `counts` reads.
    fn before_the_count(&self, script: &str) {
        self.before_git(script, "");
    }
    /// `then`: what git runs first when it is asked for the commit of the project `slow` after a count began.
    fn before_git(&self, script: &str, then: &str) {
        let (bin, log) = (self.home.join("bin/git"), self.home.join("count.log"));
        let log = log.display();
        let body = format!(
            "#!/bin/sh\ncase \"$*\" in\n*ahead-behind*) echo run >> '{log}'\n{script};;\n*'/slow '*'rev-parse --verify HEAD') if [ -s '{log}' ]; then :; {then}\nfi;;\nesac\nexec /usr/bin/git \"$@\"\n",
        );
        fs::write(&bin, body).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn counts(&self) -> usize {
        let log = fs::read_to_string(self.home.join("count.log"));
        log.unwrap_or_default().lines().count()
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        let _ = call(&self.home, Request::Stop);
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// `unpushed` is 0 for a branch that is pushed and not merged; `ahead` still counts its commits.
#[test]
fn ahead_counts_what_the_default_branch_has_not() {
    let core = Core::new();
    let p = core.project("app", true);
    let pushed = core.create(&p, "pushed");
    commit(&pushed, "one");
    git(&p, &["update-ref", "refs/remotes/origin/pushed", "pushed"]);
    git(&p, &["branch", "-q", "-u", "origin/pushed", "pushed"]);
    let local = core.create(&p, "local");
    commit(&local, "one");
    commit(&local, "two");
    let same = core.create(&p, "same");
    let loose = core.create(&p, "loose");
    git(&loose, &["checkout", "-q", "--detach"]);
    commit(&loose, "on no branch");
    // Its branch is merged, and the folder's own log has a commit that no branch has.
    let stray = core.create(&p, "stray");
    commit(&stray, "merged");
    let tree = git(&p, &["rev-parse", "main^{tree}"]);
    let merge = git(
        &p,
        &[
            "commit-tree",
            &tree,
            "-p",
            "main",
            "-p",
            "stray",
            "-m",
            "merge",
        ],
    );
    git(&p, &["update-ref", "refs/remotes/origin/main", &merge]);
    git(&stray, &["switch", "-q", "--detach"]);
    commit(&stray, "only here");
    git(&stray, &["switch", "-q", "stray"]);

    let ahead = |path: &Path| core.facts(path)["ahead"].clone();
    assert_eq!(core.facts(&pushed)["unpushed"], 0);
    assert_eq!(ahead(&pushed), 1);
    assert_eq!(ahead(&local), 2);
    assert_eq!(ahead(&same), 0);
    assert_eq!(ahead(&loose), 1);
    assert_eq!(ahead(&stray), 1, "a commit that a remove would lose");
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap();
    let made = core.facts(&same)["made_at"]
        .as_u64()
        .expect("the time of the folder");
    assert!((now.as_millis() as u64).abs_diff(made) < 600_000, "{made}");
}

/// Without a GitHub remote, and for a branch made from commits that are not pushed yet, the project's own checkout counts.
/// In the weekly run (scripts/extended-tests.sh): on a slow Mac git needs more than the count's 3 seconds, and the list then has
/// no `ahead`. The tree shows that number only; a remove reads its own facts (worktree_loss_rules.rs).
#[cfg(feature = "measure")]
#[test]
fn ahead_takes_the_projects_checkout_too() {
    let core = Core::new();
    let (alone, app) = (core.project("alone", false), core.project("app", true));
    commit(&app, "not pushed yet");
    let [a, b] = [&alone, &app].map(|p| core.create(p, "work"));
    assert_eq!([&a, &b].map(|w| core.facts(w)["ahead"].clone()), [0, 0]);
    commit(&a, "one");
    commit(&b, "one");
    assert_eq!([&a, &b].map(|w| core.facts(w)["ahead"].clone()), [1, 1]);
}

/// The count names only the branches of the folders: a list of every kept branch passes git's 65,536 bytes of output.
#[test]
fn many_kept_branches_do_not_hide_the_count() {
    let core = Core::new();
    let p = core.project("app", true);
    let w = core.create(&p, "work");
    let old = git(&p, &["rev-parse", "main"]);
    for n in 0..1500 {
        let name = format!("finished-work-of-an-earlier-week-{n:04}");
        fs::write(p.join(".git/refs/heads").join(name), format!("{old}\n")).unwrap();
    }
    commit(&w, "one");
    assert_eq!(core.facts(&w)["ahead"], 1);
}

/// One git run counts all the folders of a project.
#[test]
fn many_folders_are_one_count_for_each_project() {
    let core = Core::new();
    let last = ["app", "lib"].map(|name| {
        let p = core.project(name, true);
        let made = (0..6).map(|i| core.create(&p, &format!("w{i}")));
        made.collect::<Vec<_>>().pop().unwrap()
    });
    core.before_the_count("");
    last.iter().for_each(|w| commit(w, "one"));
    let all = Core::wt(&core.home, "list", None, None);
    let ahead = |n: u32| all.iter().filter(|w| w["facts"]["ahead"] == n).count();
    assert_eq!((ahead(0), ahead(1)), (10, 2), "{all:?}");
    assert_eq!(core.counts(), 2);
}

/// The window asks for the list every 30 s: that runs no count while nothing changed. A commit in a folder where no
/// session runs is counted at the next list, a session's own commits when the session is closed.
#[test]
fn a_list_without_a_change_runs_no_count() {
    let core = Core::new();
    let p = core.project("app", true);
    let w = core.create(&p, "work");
    core.before_the_count("");
    for _ in 0..3 {
        assert_eq!(core.facts(&w)["ahead"], 0);
    }
    assert_eq!(core.counts(), 0, "the create's own list counted");
    commit(&w, "one");
    assert_eq!(core.facts(&w)["ahead"], 1);
    assert_eq!(core.facts(&w)["ahead"], 1);
    assert_eq!(core.counts(), 1);

    let op = |request| {
        let reply = call(&core.home, serde_json::from_value(request).unwrap());
        serde_json::to_value(reply.unwrap()).unwrap()
    };
    let shell = op(
        json!({"op":"start","session":{"kind":"shell","project":w,"args":["/bin/cat"],"label":"busy","worktree":false}}),
    );
    commit(&w, "two");
    core.facts(&w);
    assert_eq!(core.counts(), 1, "a session runs there");
    op(json!({"op":"close","id":shell["session"]["id"]}));
    assert_eq!(core.facts(&w)["ahead"], 2);
    assert_eq!(core.counts(), 2);
}

/// Without the count the list still comes, with the other facts.
#[test]
fn a_count_that_fails_or_hangs_is_left_out() {
    let core = Core::new();
    let p = core.project("app", true);
    let w = core.create(&p, "work");
    fs::write(w.join("new.txt"), "x").unwrap();
    for (n, script) in ["exit 1", "exec sleep 60"].iter().enumerate() {
        core.before_the_count(script);
        commit(&w, script);
        let start = Instant::now();
        let facts = core.facts(&w);
        assert!(start.elapsed() < Duration::from_secs(20), "{script}");
        assert_eq!(facts["uncommitted"], 1, "{script}");
        assert_eq!(facts.get("ahead"), None, "{script}");
        assert_eq!(core.counts(), n + 1, "{script} was asked");
    }
}

/// Many projects whose git hangs share the time of one list. A project whose turn did not come is counted at the next.
/// In the weekly run, as `ahead_takes_the_projects_checkout_too`.
#[cfg(feature = "measure")]
#[test]
fn many_slow_projects_share_one_limit() {
    let core = Core::new();
    let folders =
        ["a", "b", "c", "d", "e"].map(|name| core.create(&core.project(name, true), name));
    folders.iter().for_each(|w| commit(w, "one"));
    core.before_the_count("exec sleep 60");
    let start = Instant::now();
    let all = Core::wt(&core.home, "list", None, None);
    assert!(start.elapsed() < Duration::from_secs(12));
    assert_eq!(core.counts(), 1, "one of the five took the time");
    assert_eq!(all.len(), 5);
    for w in &all {
        assert_eq!(w["facts"]["unpushed"], 1, "{w}");
        assert_eq!(w["facts"].get("ahead"), None, "{w}");
    }
    core.before_the_count("");
    let all = Core::wt(&core.home, "list", None, None);
    let counted = all.iter().filter(|w| w["facts"]["ahead"] == 1).count();
    assert_eq!(counted, 4, "{all:?}");
}

/// Every git run of the count ends with the list's time, not only the count itself. What a project lost to the one before
/// it is not kept: the next list asks again.
#[test]
fn a_project_behind_another_loses_no_count() {
    let core = Core::new();
    let folders = ["fast", "slow"].map(|name| core.create(&core.project(name, true), "work"));
    folders.iter().for_each(|w| commit(w, "one"));
    core.before_git("sleep 1", "exec sleep 8");
    let ahead = || {
        let all = Core::wt(&core.home, "list", None, None);
        let of = |w: &PathBuf| {
            all.iter().find(|row| row["path"] == json!(w)).unwrap()["facts"]
                .get("ahead")
                .cloned()
        };
        folders.each_ref().map(of)
    };
    let start = Instant::now();
    assert_eq!(ahead(), [Some(json!(1)), None]);
    assert!(
        start.elapsed() < Duration::from_secs(8),
        "{:?}",
        start.elapsed()
    );
    core.before_git("", "");
    assert_eq!(ahead(), [Some(json!(1)), Some(json!(1))]);
}

/// Lists that overlap share one count of a project.
/// In the weekly run, as `ahead_takes_the_projects_checkout_too`.
#[cfg(feature = "measure")]
#[test]
fn overlapping_lists_share_one_count() {
    let core = Core::new();
    let p = core.project("app", true);
    let w = core.create(&p, "work");
    core.before_the_count("sleep 2");
    commit(&w, "one");
    let lists = [0, 1, 2].map(|_| {
        let home = core.home.clone();
        thread::spawn(move || Core::wt(&home, "list", None, None))
    });
    for list in lists {
        assert_eq!(list.join().unwrap()[0]["facts"]["ahead"], 1);
    }
    assert_eq!(core.counts(), 1);
}
