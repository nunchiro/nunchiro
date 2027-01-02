//! V2-8a: auto-clean of merged worktrees. Every clock here is a number passed in (no test sleeps through the delay);
//! the worktrees are made by a real `nunchiro serve` on a short temp home, never a real one.
#[path = "fixtures/home.rs"]
mod home;
use home::cli;
use nunchiro_core::{
    api::*,
    server::call,
    worktree_clean::{Candidate, Cleaner, DELAY_MS, merged, pass},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = home::git_env::scrubbed("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=f@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}
fn commit(dir: &Path, file: &str, text: &str, msg: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", msg]);
}
fn repo(at: &Path) -> PathBuf {
    fs::create_dir_all(at).unwrap();
    git(at, &["init", "-q", "-b", "main"]);
    commit(at, "a.txt", "a\n", "initial");
    at.canonicalize().unwrap()
}
const T0: u64 = 1_000_000_000;

struct Core {
    home: PathBuf,
    repo: PathBuf,
    process: Option<Child>,
}
impl Core {
    fn new() -> Self {
        let home = home::short("wtac");
        let repo = repo(&home.join("repo"));
        let process = home::git_env::scrubbed(cli::path())
            .arg("serve")
            .env("NUNCHIRO_HOME", &home)
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .env_remove("NUNCHIRO_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let core = Self {
            home,
            repo,
            process: Some(process),
        };
        let until = Instant::now() + Duration::from_secs(30);
        while !core.home.join("window.json").exists() {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        core
    }
    /// In-process fixture without `nunchiro serve`: seeds worktrees directly via `git worktree add` + `worktrees.json`.
    fn headless() -> Self {
        let home = home::short("wtac");
        let repo = repo(&home.join("repo"));
        Self {
            home,
            repo,
            process: None,
        }
    }
    fn seed_worktree(&self, branch: &str) -> PathBuf {
        let root = self.home.join("worktrees");
        let path = root.join("repo").join(branch);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                path.to_str().unwrap(),
                "HEAD",
            ],
        );
        let path = path.canonicalize().unwrap();
        let file = self.home.join("worktrees.json");
        let mut list: Vec<Value> = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v["worktrees"].as_array().cloned())
            .unwrap_or_default();
        list.push(json!({
            "project": self.repo,
            "path": path,
            "branch": branch,
            "label": branch,
            "root": root,
        }));
        fs::write(
            &file,
            serde_json::to_vec(&json!({"version": 1, "worktrees": list})).unwrap(),
        )
        .unwrap();
        path
    }
    fn seed_merged_worktree(&self, branch: &str) -> PathBuf {
        let path = self.seed_worktree(branch);
        commit(&path, &format!("{branch}.txt"), branch, branch);
        git(
            &self.repo,
            &["merge", "-q", "--no-ff", "-m", "merge", branch],
        );
        path
    }
    fn wt(&self, operation: &str, extra: Value) -> Result<Value, String> {
        let mut r = json!({"op":"worktree","operation":operation,"project":self.repo,"path":null,"branch":null,"base":"HEAD","label":""});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        call(&self.home, serde_json::from_value(r).unwrap())
            .map(|r| serde_json::to_value(r).unwrap())
    }
    /// A worktree on `branch` with one commit, merged into main by a plain merge.
    fn merged_worktree(&self, branch: &str) -> PathBuf {
        let r = self.wt("create", json!({"branch":branch})).unwrap();
        let w = r["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["branch"] == branch)
            .unwrap();
        let path = PathBuf::from(w["path"].as_str().unwrap());
        commit(&path, &format!("{branch}.txt"), branch, branch);
        git(
            &self.repo,
            &["merge", "-q", "--no-ff", "-m", "merge", branch],
        );
        path
    }
    fn pass(
        &self,
        cleaner: &mut Cleaner,
        on: bool,
        now: u64,
        running: &[PathBuf],
    ) -> Vec<WorktreeCleaned> {
        pass(
            &self.home,
            &self.home.join("worktrees"),
            on,
            now,
            running,
            cleaner,
            &mut |_| Ok(()),
            &mut |_| {},
            &|| false,
        )
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        if let Some(mut process) = self.process.take() {
            let _ = call(&self.home, Request::Stop);
            let _ = process.kill();
            let _ = process.wait();
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn auto_clean_default_off() {
    let core = Core::new();
    let Reply::QuitSettings { settings } = call(
        &core.home,
        Request::QuitSettings {
            patch: LifetimePatch::default(),
        },
    )
    .unwrap() else {
        panic!()
    };
    assert!(
        !settings.auto_clean_worktrees,
        "auto-clean is on in a fresh home"
    );
    let path = core.merged_worktree("done");
    let mut c = Cleaner::default();
    for now in [T0, T0 + DELAY_MS + 1, T0 + 10 * DELAY_MS] {
        assert!(core.pass(&mut c, false, now, &[]).is_empty());
    }
    assert!(path.exists(), "removed while the setting is off");
}

#[test]
fn auto_clean_never_removes_dirty_or_running() {
    let core = Core::headless();
    let control = core.seed_merged_worktree("control");
    let dirty = core.seed_merged_worktree("dirty");
    fs::write(dirty.join("wip.txt"), "x").unwrap();
    let running = core.seed_merged_worktree("running");
    let open = core.seed_worktree("open");
    commit(&open, "open.txt", "open", "not merged");
    let extra = core.seed_merged_worktree("extra");
    commit(&extra, "more.txt", "more", "after the merge");
    let mut c = Cleaner::default();
    assert!(
        core.pass(&mut c, true, T0, std::slice::from_ref(&running))
            .is_empty(),
        "removed at first sight"
    );
    assert!(
        core.pass(
            &mut c,
            true,
            T0 + DELAY_MS - 1,
            std::slice::from_ref(&running)
        )
        .is_empty(),
        "removed before 10 minutes"
    );
    let done = core.pass(&mut c, true, T0 + DELAY_MS, std::slice::from_ref(&running));
    assert_eq!(
        done.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        vec![control.clone()]
    );
    for p in [&dirty, &running, &open, &extra] {
        assert!(p.exists(), "{} removed", p.display());
    }
    // A merge seen less than 10 minutes ago: left alone, then due.
    let late = core.seed_merged_worktree("late");
    assert!(
        core.pass(
            &mut c,
            true,
            T0 + DELAY_MS + 1,
            std::slice::from_ref(&running)
        )
        .is_empty()
    );
    assert!(late.exists());
    // The setting turned off mid-delay cancels: on again, the 10 minutes start over.
    assert!(core.pass(&mut c, false, T0 + DELAY_MS + 2, &[]).is_empty());
    assert!(
        core.pass(
            &mut c,
            true,
            T0 + 2 * DELAY_MS + 2,
            std::slice::from_ref(&running)
        )
        .is_empty()
    );
    assert!(late.exists(), "the off turn did not cancel the delay");
}

#[test]
fn due_needs_every_condition_for_the_whole_delay() {
    let p = PathBuf::from("/x");
    let ok = Candidate {
        path: p.clone(),
        merged: true,
        uncommitted: 0,
        running: false,
    };
    let mut c = Cleaner::default();
    assert!(c.due(true, T0, std::slice::from_ref(&ok)).is_empty());
    // Dirty for one look: the clock restarts.
    assert!(
        c.due(
            true,
            T0 + 1,
            &[Candidate {
                uncommitted: 1,
                ..ok.clone()
            }]
        )
        .is_empty()
    );
    assert!(
        c.due(true, T0 + DELAY_MS, std::slice::from_ref(&ok))
            .is_empty()
    );
    assert_eq!(
        c.due(true, T0 + 2 * DELAY_MS, std::slice::from_ref(&ok)),
        vec![p.clone()]
    );
    // Gone from the list: forgotten.
    let mut c = Cleaner::default();
    c.due(true, T0, std::slice::from_ref(&ok));
    c.due(true, T0 + 1, &[]);
    assert!(
        c.due(true, T0 + DELAY_MS, std::slice::from_ref(&ok))
            .is_empty()
    );
    for bad in [
        Candidate {
            running: true,
            ..ok.clone()
        },
        Candidate {
            merged: false,
            ..ok.clone()
        },
    ] {
        let mut c = Cleaner::default();
        c.due(true, T0, std::slice::from_ref(&bad));
        assert!(
            c.due(true, T0 + 2 * DELAY_MS, std::slice::from_ref(&bad))
                .is_empty()
        );
    }
}

#[test]
fn auto_clean_recognises_squash_and_rebase() {
    let dir = home::short("wtm");
    let r = repo(&dir.join("r"));
    // Squash: two commits on the branch become one on main.
    git(&r, &["switch", "-q", "-c", "squashed"]);
    commit(&r, "s1.txt", "1", "s1");
    commit(&r, "s2.txt", "2", "s2");
    git(&r, &["switch", "-q", "main"]);
    commit(&r, "m.txt", "m", "main moves on");
    git(&r, &["merge", "-q", "--squash", "squashed"]);
    git(&r, &["commit", "-q", "-m", "squash"]);
    // Rebase: the branch's commit replayed onto main.
    git(&r, &["switch", "-q", "-c", "rebased", "HEAD~2"]);
    commit(&r, "r.txt", "r", "rebased work");
    git(&r, &["switch", "-q", "main"]);
    git(&r, &["cherry-pick", "rebased"]);
    // Plain merge, and fast-forward.
    git(&r, &["switch", "-q", "-c", "ff"]);
    commit(&r, "ff.txt", "ff", "ff");
    git(&r, &["switch", "-q", "main"]);
    git(&r, &["merge", "-q", "--ff-only", "ff"]);
    // Not merged: an extra commit after a squash; a branch that never moved; one never merged.
    git(&r, &["switch", "-q", "-c", "extra"]);
    commit(&r, "e1.txt", "1", "e1");
    git(&r, &["switch", "-q", "main"]);
    git(&r, &["merge", "-q", "--squash", "extra"]);
    git(&r, &["commit", "-q", "-m", "squash extra"]);
    git(&r, &["switch", "-q", "extra"]);
    commit(&r, "e2.txt", "2", "e2 after the squash");
    git(&r, &["switch", "-q", "main"]);
    git(&r, &["branch", "fresh"]);
    git(&r, &["switch", "-q", "-c", "open"]);
    commit(&r, "o.txt", "o", "open");
    git(&r, &["switch", "-q", "main"]);
    for b in ["squashed", "rebased", "ff"] {
        assert!(merged(&r, b), "{b} not recognised as merged");
    }
    for b in ["extra", "fresh", "open", "no-such-branch", "--all"] {
        assert!(!merged(&r, b), "{b} recognised as merged");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn auto_clean_nonforce_branch_kept_one_toast() {
    let core = Core::new();
    let path = core.merged_worktree("due");
    let mut c = Cleaner::default();
    assert!(core.pass(&mut c, true, T0, &[]).is_empty());
    let done = core.pass(&mut c, true, T0 + DELAY_MS, &[]);
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!((done[0].branch.as_str(), &done[0].path), ("due", &path));
    assert!(!path.exists());
    assert!(
        git(&core.repo, &["branch", "--list", "due"]).contains("due"),
        "branch not kept"
    );
    assert!(
        core.pass(&mut c, true, T0 + 2 * DELAY_MS, &[]).is_empty(),
        "a second toast for the same removal"
    );
    // Undo, as in undo_readds_from_kept_branch.
    core.wt(
        "restore",
        json!({"path":path,"branch":"due","label":done[0].label}),
    )
    .unwrap();
    assert!(path.exists());
    // A tree that becomes dirty between the check and the remove: nothing is removed, no toast.
    let mut c = Cleaner::default();
    core.pass(&mut c, true, T0, &[]);
    let mut dirtied = |p: &Path| {
        fs::write(p.join("late.txt"), "x").unwrap();
        Ok(())
    };
    let done = pass(
        &core.home,
        &core.home.join("worktrees"),
        true,
        T0 + DELAY_MS,
        &[],
        &mut c,
        &mut dirtied,
        &mut |_| {},
        &|| false,
    );
    assert!(done.is_empty(), "{done:?}");
    assert!(path.join("late.txt").exists());
    // A reservation refused (a session started there meanwhile): nothing is removed.
    fs::remove_file(path.join("late.txt")).unwrap();
    let done = pass(
        &core.home,
        &core.home.join("worktrees"),
        true,
        T0 + 2 * DELAY_MS,
        &[],
        &mut c,
        &mut |_| Err("close live worktree sessions first".into()),
        &mut |_| {},
        &|| false,
    );
    assert!(done.is_empty() && path.exists());
}

#[test]
fn an_undone_removal_waits_ten_minutes_again() {
    let core = Core::new();
    let path = core.merged_worktree("undone");
    let mut c = Cleaner::default();
    assert!(core.pass(&mut c, true, T0, &[]).is_empty());
    assert_eq!(core.pass(&mut c, true, T0 + DELAY_MS, &[]).len(), 1);
    assert!(!path.exists());
    // Undo before the next look, so no look saw the folder gone.
    core.wt("restore", json!({"path":path,"branch":"undone"}))
        .unwrap();
    let back = T0 + DELAY_MS + DELAY_MS / 2;
    for now in [back, back + DELAY_MS - 1] {
        let done = core.pass(&mut c, true, now, &[]);
        assert!(done.is_empty(), "removed again too early: {done:?}");
    }
    assert!(path.exists());
    assert_eq!(core.pass(&mut c, true, back + DELAY_MS, &[]).len(), 1);
}

#[test]
fn a_failed_list_starts_the_ten_minutes_again() {
    let core = Core::new();
    let path = core.merged_worktree("listed");
    let mut c = Cleaner::default();
    assert!(core.pass(&mut c, true, T0, &[]).is_empty());
    let store = core.home.join("worktrees.json");
    let good = fs::read(&store).unwrap();
    fs::write(&store, "not json").unwrap();
    assert!(core.pass(&mut c, true, T0 + 1, &[]).is_empty());
    fs::write(&store, good).unwrap();
    let back = T0 + DELAY_MS;
    for now in [back, back + DELAY_MS - 1] {
        let done = core.pass(&mut c, true, now, &[]);
        assert!(done.is_empty(), "the old time was kept: {done:?}");
    }
    assert!(path.exists());
    assert_eq!(core.pass(&mut c, true, back + DELAY_MS, &[]).len(), 1);
}

#[test]
fn auto_clean_removes_a_squash_merged_worktree_whose_commits_are_not_pushed() {
    // The common GitHub flow: squash-merged, the remote branch deleted, the local commits never "pushed" anywhere.
    let core = Core::new();
    let r = core.wt("create", json!({"branch":"squashy"})).unwrap();
    let w = r["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["branch"] == "squashy")
        .unwrap()
        .clone();
    let path = PathBuf::from(w["path"].as_str().unwrap());
    commit(&path, "s1.txt", "1", "s1");
    commit(&path, "s2.txt", "2", "s2");
    git(&core.repo, &["merge", "-q", "--squash", "squashy"]);
    git(&core.repo, &["commit", "-q", "-m", "squash"]);
    let mut c = Cleaner::default();
    assert!(core.pass(&mut c, true, T0, &[]).is_empty());
    let done = core.pass(&mut c, true, T0 + DELAY_MS, &[]);
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(!path.exists());
    assert!(git(&core.repo, &["branch", "--list", "squashy"]).contains("squashy"));
}

#[test]
fn auto_clean_skips_ignored_files_other_than_build_output() {
    // `.env` is git-ignored: a remove would delete it, so it is unsaved work. `target/` beside a `Cargo.toml` is build
    // output: not (V2-8h). A `.env` inside `target/` is listed too.
    let core = Core::new();
    commit(&core.repo, "Cargo.toml", "", "cargo");
    fs::write(core.repo.join(".git/info/exclude"), ".env\ntarget/\n").unwrap();
    let env = core.merged_worktree("with-env");
    fs::write(env.join(".env"), "SECRET=1").unwrap();
    let built = core.merged_worktree("built");
    fs::create_dir_all(built.join("target/debug")).unwrap();
    fs::write(built.join("target/debug/x"), "bin").unwrap();
    let nested = core.merged_worktree("nested-env");
    fs::create_dir_all(nested.join("target/debug")).unwrap();
    fs::write(nested.join("target/debug/.env"), "SECRET=1").unwrap();
    let mut c = Cleaner::default();
    core.pass(&mut c, true, T0, &[]);
    let done = core.pass(&mut c, true, T0 + DELAY_MS, &[]);
    assert_eq!(
        done.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        vec![built.clone()]
    );
    assert!(
        env.join(".env").exists(),
        "auto-clean deleted an ignored .env"
    );
    assert!(
        nested.join("target/debug/.env").exists(),
        "auto-clean deleted a .env inside target/"
    );
    assert!(!built.exists());
}

#[test]
fn a_stopping_core_starts_no_removal() {
    let looks = std::cell::Cell::new(0);
    let core = Core::new();
    let path = core.merged_worktree("stopping");
    let mut c = Cleaner::default();
    core.pass(&mut c, true, T0, &[]);
    let root = core.home.join("worktrees");
    let done = pass(
        &core.home,
        &root,
        true,
        T0 + DELAY_MS,
        &[],
        &mut c,
        &mut |_| Ok(()),
        &mut |_| {},
        // The core starts stopping after the pass began: past its first look.
        &|| {
            looks.set(looks.get() + 1);
            looks.get() > 1
        },
    );
    assert!(done.is_empty() && path.exists());
}

#[test]
fn auto_clean_surfaces_exact_blocker_reasons_for_deferred_merged_worktrees() {
    let core = Core::headless();
    fs::write(core.repo.join(".git/info/exclude"), ".scratch/\n").unwrap();

    // 1. Merged worktree with untracked BRIEF.md and REPORT.md.
    let untracked = core.seed_merged_worktree("with-brief");
    fs::write(untracked.join("BRIEF.md"), "brief\n").unwrap();
    fs::write(untracked.join("REPORT.md"), "report\n").unwrap();

    // 2. Merged worktree with gitignored .scratch/ leftovers.
    let scratch = core.seed_merged_worktree("with-scratch");
    fs::create_dir_all(scratch.join(".scratch")).unwrap();
    fs::write(scratch.join(".scratch/notes.md"), "notes\n").unwrap();

    // 3. Merged worktree with dirty tracked file.
    let dirty = core.seed_merged_worktree("with-dirty");
    fs::write(dirty.join("a.txt"), "modified\n").unwrap();

    // 4. Merged worktree with an active session.
    let active = core.seed_merged_worktree("with-session");

    // 5. Clean detached-HEAD merged worktree (0 unpushed commits): must still be auto-cleaned, not deferred.
    let detached = core.seed_merged_worktree("clean-detached");
    git(&detached, &["checkout", "-q", "--detach", "HEAD"]);

    let mut c = Cleaner::default();
    assert!(
        core.pass(&mut c, true, T0, std::slice::from_ref(&active))
            .is_empty()
    );
    let done = core.pass(&mut c, true, T0 + DELAY_MS, std::slice::from_ref(&active));
    assert_eq!(
        done.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        vec![detached.clone()],
        "clean detached-HEAD worktree with no unpushed commits should be auto-cleaned"
    );
    assert!(!detached.exists());
    for p in [&untracked, &scratch, &dirty, &active] {
        assert!(p.exists(), "blocked worktree {} was removed", p.display());
    }
    // Blocker state is strictly in-memory; no blockers JSON file is written on disk.
    assert!(!core.home.join("worktree-clean-blockers.json").exists());

    let blocker_of = |path: &Path| -> Option<String> {
        nunchiro_core::worktree_clean::blocker_reason_for(&core.home, path)
    };

    let b_untracked = blocker_of(&untracked).unwrap_or_default();
    assert!(
        b_untracked.contains("untracked")
            && b_untracked.contains("BRIEF.md")
            && b_untracked.contains("REPORT.md"),
        "expected untracked BRIEF.md/REPORT.md blocker, got: {b_untracked:?}"
    );

    let b_scratch = blocker_of(&scratch).unwrap_or_default();
    assert!(
        b_scratch.contains(".scratch"),
        "expected .scratch blocker, got: {b_scratch:?}"
    );

    let b_dirty = blocker_of(&dirty).unwrap_or_default();
    assert!(
        b_dirty.contains("dirty") && b_dirty.contains("a.txt"),
        "expected dirty working tree blocker naming a.txt, got: {b_dirty:?}"
    );

    let b_active = blocker_of(&active).unwrap_or_default();
    assert!(
        b_active.contains("active session"),
        "expected active session blocker, got: {b_active:?}"
    );

    // Cleaner in-memory state matches the in-memory facts blockers.
    assert_eq!(c.blocker_reason(&untracked), Some(b_untracked.as_str()));
    assert_eq!(c.blocker_reason(&scratch), Some(b_scratch.as_str()));
    assert_eq!(c.blocker_reason(&dirty), Some(b_dirty.as_str()));
    assert_eq!(c.blocker_reason(&active), Some(b_active.as_str()));

    // Clearing BRIEF.md and REPORT.md allows auto-clean to proceed and remove the worktree.
    fs::remove_file(untracked.join("BRIEF.md")).unwrap();
    fs::remove_file(untracked.join("REPORT.md")).unwrap();
    assert!(
        core.pass(
            &mut c,
            true,
            T0 + DELAY_MS + 1,
            std::slice::from_ref(&active)
        )
        .is_empty()
    );
    assert_eq!(c.blocker_reason(&untracked), None);
    let done = core.pass(
        &mut c,
        true,
        T0 + 2 * DELAY_MS + 1,
        std::slice::from_ref(&active),
    );
    assert_eq!(
        done.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        vec![untracked.clone()]
    );
    assert!(!untracked.exists());
    assert_eq!(c.blocker_reason(&untracked), None);

    // Turning auto-clean off clears all remaining in-memory blockers for this home.
    assert!(blocker_of(&scratch).is_some());
    assert!(blocker_of(&dirty).is_some());
    assert!(
        core.pass(&mut c, false, T0 + 2 * DELAY_MS + 2, &[])
            .is_empty()
    );
    assert_eq!(blocker_of(&scratch), None);
    assert_eq!(blocker_of(&dirty), None);
    assert_eq!(blocker_of(&active), None);
}
