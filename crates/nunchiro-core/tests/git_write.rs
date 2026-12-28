//! The Diff panel's Push, run by the app: `git_write::push` against a local bare remote in a temp folder. The confirmed
//! head commit is checked again, the default branch, a detached HEAD and a branch behind its remote are refused, a
//! first push sets the upstream, and a refusal (the remote's hook, a pre-push hook) comes back as a sentence with git's
//! own lines under it. Nothing here reaches a network remote.
#[path = "fixtures/git_env.rs"]
mod git_env;
use nunchiro_core::git_write::{self, Pushed, Shown};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_env::scrubbed("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A temp folder holding `origin.git` (bare, HEAD main) and `work`, a clone on `main` with one pushed commit.
struct Repo {
    root: PathBuf,
}
impl Repo {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nunchiro-gw-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        git(&root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        git(&root, &["init", "-q", "-b", "main", "work"]);
        let r = Self { root };
        r.commit("base");
        git(
            &r.work(),
            &["remote", "add", "origin", r.origin().to_str().unwrap()],
        );
        git(&r.work(), &["push", "-q", "-u", "origin", "main"]);
        git(&r.work(), &["remote", "set-head", "origin", "main"]);
        r
    }
    fn work(&self) -> PathBuf {
        self.root.join("work")
    }
    fn origin(&self) -> PathBuf {
        self.root.join("origin.git")
    }
    fn commit(&self, msg: &str) {
        git(&self.work(), &["commit", "-q", "--allow-empty", "-m", msg]);
    }
    fn head(&self) -> String {
        git(&self.work(), &["rev-parse", "HEAD"])
    }
    /// The bare remote's `refs/heads/<branch>`, or "" when it has none.
    fn remote(&self, branch: &str) -> String {
        let out = git_env::scrubbed("git")
            .arg("-C")
            .arg(self.origin())
            .args([
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/heads/{branch}"),
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
    /// A branch with `n` local commits, tracking `origin/<name>` that holds the base.
    fn tracked(&self, name: &str, n: usize) {
        git(&self.work(), &["checkout", "-q", "-b", name]);
        git(&self.work(), &["push", "-q", "-u", "origin", name]);
        for i in 0..n {
            self.commit(&format!("change {i}"));
        }
    }
}
impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// What the strip shows for `dir` now (the window reads it from the Diff list's git facts); a state with no push target
/// shows the head alone.
fn shown(dir: &Path) -> Shown {
    git_write::shown(dir).unwrap_or_else(|| Shown {
        head: git(dir, &["rev-parse", "HEAD"]),
        ..Default::default()
    })
}

fn hook(dir: &Path, name: &str, script: &str) {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn push_moves_the_remote_branch_to_the_confirmed_head() {
    let r = Repo::new("ahead");
    r.tracked("parser-fix", 3);
    let head = r.head();
    let got = git_write::push(&r.work(), &shown(&r.work())).unwrap();
    assert_eq!(
        got,
        Pushed {
            pushed: 3,
            remote: "origin".into(),
            branch: "parser-fix".into(),
            note: None,
        }
    );
    assert_eq!(r.remote("parser-fix"), head);
}

#[test]
fn push_refuses_a_head_that_changed_after_it_was_shown() {
    let r = Repo::new("changed");
    r.tracked("parser-fix", 1);
    let strip = shown(&r.work());
    let before = r.remote("parser-fix");
    r.commit("made after the strip showed");
    let e = git_write::push(&r.work(), &strip).unwrap_err();
    let new = &r.head()[..7];
    assert_eq!(
        e,
        format!("nothing was sent: the branch changed after this was shown (new head {new})")
    );
    assert_eq!(r.remote("parser-fix"), before, "the remote moved");
}

#[test]
fn push_refuses_default_detached_behind_and_nothing_ahead() {
    let r = Repo::new("refuse");
    // The default branch, one commit ahead of origin/main.
    r.commit("on main");
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(e, "not pushed: this is the default branch");
    // Detached.
    git(&r.work(), &["checkout", "-q", "--detach"]);
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(e, "not pushed: HEAD is not on a branch");
    // Nothing ahead.
    git(&r.work(), &["checkout", "-q", "-b", "same"]);
    git(&r.work(), &["push", "-q", "-u", "origin", "same"]);
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(e, "not pushed: there are no new commits to push");
    // Behind 1 (and ahead 1): the remote gained a commit this clone lacks.
    let other = r.root.join("other");
    git(
        &r.root,
        &["clone", "-q", r.origin().to_str().unwrap(), "other"],
    );
    git(&other, &["checkout", "-q", "same"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "theirs"]);
    git(&other, &["push", "-q", "origin", "same"]);
    git(&r.work(), &["fetch", "-q", "origin"]);
    r.commit("mine");
    let theirs = r.remote("same");
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(e, "not pushed: origin has newer commits on same");
    assert_eq!(r.remote("same"), theirs, "the remote moved");
}

#[test]
fn first_push_sets_the_upstream() {
    let r = Repo::new("upstream");
    git(&r.work(), &["checkout", "-q", "-b", "new-work"]);
    r.commit("one");
    r.commit("two");
    let head = r.head();
    let got = git_write::push(&r.work(), &shown(&r.work())).unwrap();
    assert_eq!((got.pushed, got.branch.as_str()), (2, "new-work"));
    assert_eq!(r.remote("new-work"), head);
    assert_eq!(
        git(&r.work(), &["rev-parse", "--abbrev-ref", "@{u}"]),
        "origin/new-work"
    );
}

#[test]
fn a_rejecting_remote_and_a_failing_pre_push_hook_are_sentences() {
    let r = Repo::new("hooks");
    r.tracked("parser-fix", 1);
    let before = r.remote("parser-fix");
    hook(
        &r.origin().join("hooks"),
        "pre-receive",
        "#!/bin/sh\necho 'policy: no pushes today' >&2\nexit 1\n",
    );
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert!(
        e.starts_with("not pushed: origin refused the push\n"),
        "{e}"
    );
    assert!(e.contains("policy: no pushes today"), "{e}");
    fs::remove_file(r.origin().join("hooks/pre-receive")).unwrap();
    // The folder's own pre-push hook runs, as it does for a push in a terminal.
    let lines: String = (1..=30)
        .map(|i| format!("echo 'check {i}' >&2\n"))
        .collect();
    hook(
        &r.work().join(".git/hooks"),
        "pre-push",
        &format!("#!/bin/sh\n{lines}exit 1\n"),
    );
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert!(
        e.starts_with("not pushed: the pre-push hook failed\n"),
        "{e}"
    );
    assert!(
        e.contains("check 30") && !e.contains("check 10\n"),
        "the last 20 lines: {e}"
    );
    assert_eq!(r.remote("parser-fix"), before, "the remote moved");
}

#[test]
fn several_remotes_and_none_chosen_is_refused_with_the_list() {
    let r = Repo::new("remotes");
    git(&r.work(), &["remote", "rename", "origin", "upstream"]);
    git(
        &r.work(),
        &["remote", "add", "fork", r.origin().to_str().unwrap()],
    );
    git(&r.work(), &["checkout", "-q", "-b", "new-work"]);
    r.commit("one");
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(
        e,
        "not pushed: this branch has no remote set and there are several (fork, upstream)"
    );
    // remote.pushDefault picks one.
    git(&r.work(), &["config", "remote.pushDefault", "fork"]);
    let got = git_write::push(&r.work(), &shown(&r.work())).unwrap();
    assert_eq!(got.remote, "fork");
}

#[test]
fn push_refuses_when_where_it_goes_changed_after_the_strip() {
    let r = Repo::new("target");
    r.tracked("shown-branch", 1);
    git(&r.work(), &["push", "-q", "origin", "main:release"]);
    // Another branch name at the same head.
    let strip = shown(&r.work());
    git(&r.work(), &["checkout", "-q", "-b", "other-branch"]);
    let e = git_write::push(&r.work(), &strip).unwrap_err();
    assert_eq!(
        e,
        "nothing was sent: where this pushes changed after this was shown (now origin/other-branch)"
    );
    assert_eq!(r.remote("other-branch"), "");
    // The same branch, its upstream moved to another remote branch.
    git(&r.work(), &["checkout", "-q", "shown-branch"]);
    let strip = shown(&r.work());
    git(&r.work(), &["fetch", "-q", "origin"]);
    git(&r.work(), &["branch", "-q", "-u", "origin/release"]);
    let release = r.remote("release");
    let e = git_write::push(&r.work(), &strip).unwrap_err();
    assert!(
        e.starts_with("nothing was sent: where this pushes changed"),
        "{e}"
    );
    assert_eq!(r.remote("release"), release, "origin/release moved");
    // The same names, the remote's push URL changed.
    git(&r.work(), &["branch", "-q", "-u", "origin/shown-branch"]);
    let strip = shown(&r.work());
    git(
        &r.root,
        &["init", "-q", "--bare", "-b", "main", "elsewhere.git"],
    );
    let elsewhere = r.root.join("elsewhere.git");
    git(
        &r.work(),
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            elsewhere.to_str().unwrap(),
        ],
    );
    let e = git_write::push(&r.work(), &strip).unwrap_err();
    assert!(
        e == "nothing was sent: the push URL of origin changed after this was shown",
        "{e}"
    );
}

#[test]
fn push_sends_no_tags_and_no_submodules() {
    let r = Repo::new("tags");
    r.tracked("parser-fix", 1);
    git(&r.work(), &["config", "push.followTags", "true"]);
    git(
        &r.work(),
        &["config", "push.recurseSubmodules", "on-demand"],
    );
    git(&r.work(), &["tag", "-a", "-m", "private", "v9", "HEAD"]);
    git_write::push(&r.work(), &shown(&r.work())).unwrap();
    let tags = git(&r.origin(), &["tag", "--list"]);
    assert_eq!(tags, "", "a tag went out");
}

#[test]
fn the_push_remotes_own_default_branch_is_refused() {
    let r = Repo::new("forkdefault");
    git(
        &r.root,
        &["init", "-q", "--bare", "-b", "trunk", "fork.git"],
    );
    let fork = r.root.join("fork.git");
    git(
        &r.work(),
        &["remote", "add", "fork", fork.to_str().unwrap()],
    );
    git(&r.work(), &["push", "-q", "fork", "main:trunk"]);
    git(&r.work(), &["remote", "set-head", "fork", "trunk"]);
    git(
        &r.work(),
        &["checkout", "-q", "-b", "work", "--track", "fork/trunk"],
    );
    r.commit("on the fork's default");
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert_eq!(e, "not pushed: this is the default branch");
}

/// A remote reached through `core.sshCommand` set to a script: what git prints when sign-in fails or the network is
/// down, and a push that never ends.
fn ssh_remote(r: &Repo, script: &str) {
    let bin = r.root.join("fake-ssh");
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &r.work(),
        &["config", "core.sshCommand", bin.to_str().unwrap()],
    );
    git(
        &r.work(),
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "ssh://git@example.invalid/o/r.git",
        ],
    );
}

#[test]
fn sign_in_network_and_timeout_failures_are_sentences() {
    let r = Repo::new("ssh");
    r.tracked("parser-fix", 1);
    ssh_remote(
        &r,
        "#!/bin/sh\necho 'git@example.invalid: Permission denied (publickey).' >&2\nexit 255\n",
    );
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert!(
        e.starts_with("not pushed: git needs you to sign in\n"),
        "{e}"
    );
    ssh_remote(
        &r,
        "#!/bin/sh\necho 'ssh: connect to host example.invalid port 22: Network is unreachable' >&2\nexit 255\n",
    );
    let e = git_write::push(&r.work(), &shown(&r.work())).unwrap_err();
    assert!(
        e.starts_with("not pushed: git push failed\n") && e.contains("Network is unreachable"),
        "{e}"
    );
    ssh_remote(&r, "#!/bin/sh\nexec /bin/sleep 30\n");
    let e = git_write::push_within(
        &r.work(),
        &shown(&r.work()),
        std::time::Duration::from_secs(2),
    )
    .unwrap_err();
    assert_eq!(e, "not pushed: git push did not finish in 2 seconds");
}

#[test]
fn a_second_push_url_or_a_new_url_is_caught_and_said() {
    let r = Repo::new("pushurls");
    r.tracked("feat", 1);
    git(
        &r.root,
        &["init", "-q", "--bare", "-b", "main", "other.git"],
    );
    let other = r.root.join("other.git");
    // A second push URL added after the strip showed: nothing goes to either.
    let strip = shown(&r.work());
    git(
        &r.work(),
        &[
            "config",
            "--add",
            "remote.origin.pushurl",
            r.origin().to_str().unwrap(),
        ],
    );
    git(
        &r.work(),
        &[
            "config",
            "--add",
            "remote.origin.pushurl",
            other.to_str().unwrap(),
        ],
    );
    let e = git_write::push(&r.work(), &strip).unwrap_err();
    assert_eq!(
        e,
        "nothing was sent: the push URL of origin changed after this was shown"
    );
    let other_has = git_env::scrubbed("git")
        .arg("-C")
        .arg(&other)
        .args(["rev-parse", "--verify", "-q", "refs/heads/feat"])
        .output()
        .unwrap();
    assert!(!other_has.status.success(), "other.git got the branch");
}

#[test]
fn the_push_url_key_holds_no_password() {
    let r = Repo::new("userinfo");
    r.tracked("feat", 1);
    git(
        &r.work(),
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://me:first@example.invalid/o/r.git",
        ],
    );
    let a = shown(&r.work()).key;
    git(
        &r.work(),
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://me:second@example.invalid/o/r.git",
        ],
    );
    let b = shown(&r.work()).key;
    assert_eq!(
        a, b,
        "the key changes with the password, so it is made from it"
    );
    git(
        &r.work(),
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://example.invalid/o/other.git",
        ],
    );
    assert_ne!(shown(&r.work()).key, a);
}

/// The Commit form's Commit: every change (new, changed, deleted) goes into one commit with the form's message, on the
/// head the form showed; the folder's pre-commit hook runs and its refusal is a sentence.
#[test]
fn commit_takes_every_change_with_the_forms_message() {
    let r = Repo::new("commit");
    let w = r.work();
    git(&w, &["config", "user.name", "t"]);
    git(&w, &["config", "user.email", "t@example.com"]);
    fs::write(w.join("kept.txt"), "one\n").unwrap();
    git(&w, &["add", "kept.txt"]);
    git(&w, &["commit", "-q", "-m", "add kept"]);
    git(&w, &["checkout", "-q", "-b", "lexer-fix"]);
    fs::write(w.join("kept.txt"), "two\n").unwrap();
    fs::write(w.join("new.txt"), "new\n").unwrap();
    let head = r.head();
    let seen = git_write::changes(&w).unwrap();
    let message = "Stop the lexer at the end\n\nIt read past the last byte.";
    let (commit, subject) = git_write::commit(&w, message, &head, &seen).unwrap();
    assert_eq!(commit, r.head());
    assert_eq!(subject, "Stop the lexer at the end");
    assert_eq!(git(&w, &["log", "-1", "--format=%B"]), message);
    assert_eq!(git(&w, &["status", "--porcelain"]), "");
    assert_eq!(
        git(&w, &["show", "--name-only", "--format=", "HEAD"]),
        "kept.txt\nnew.txt"
    );
    // Nothing left to commit, a stale head, an empty subject: refused, nothing made.
    let now = r.head();
    let e = git_write::commit(&w, "again", &now, &seen).unwrap_err();
    assert!(e.starts_with("not committed: there are no changes"), "{e}");
    fs::write(w.join("new.txt"), "newer\n").unwrap();
    let seen = git_write::changes(&w).unwrap();
    let e = git_write::commit(&w, "again", &head, &seen).unwrap_err();
    assert!(e.starts_with("not committed: the branch changed"), "{e}");
    let e = git_write::commit(&w, "again", &now, "").unwrap_err();
    assert!(e.starts_with("commit needs the changes"), "{e}");
    let e = git_write::commit(&w, "\nbody only", &now, &seen).unwrap_err();
    assert!(e.starts_with("not committed: the first line"), "{e}");
    let e = git_write::commit(&w, "bell\u{7}", &now, &seen).unwrap_err();
    assert!(e.starts_with("not committed: the message"), "{e}");
    // A failing pre-commit hook: the sentence with the hook's own line under it, HEAD unchanged.
    hook(
        &w.join(".git/hooks"),
        "pre-commit",
        "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n",
    );
    let e = git_write::commit(&w, "Newer", &now, &seen).unwrap_err();
    assert!(e.starts_with("not committed: git commit failed"), "{e}");
    assert!(e.contains("lint failed"), "{e}");
    assert_eq!(r.head(), now);
}

#[test]
fn commit_refuses_the_default_branch_and_a_detached_head() {
    let r = Repo::new("commit-default");
    let w = r.work();
    fs::write(w.join("a.txt"), "a\n").unwrap();
    let head = r.head();
    let seen = git_write::changes(&w).unwrap();
    let e = git_write::commit(&w, "On main", &head, &seen).unwrap_err();
    assert!(
        e.starts_with("not committed: this is the default branch"),
        "{e}"
    );
    git(&w, &["checkout", "-q", "--detach"]);
    let e = git_write::commit(&w, "Detached", &head, &seen).unwrap_err();
    assert!(
        e.starts_with("not committed: HEAD is not on a branch"),
        "{e}"
    );
    assert_eq!(r.head(), head);
}

/// A file written after the form opened (an agent's turn) changes the fingerprint: Commit refuses and nothing is
/// staged or committed; a fresh look commits it. A new file's content counts, not only its name.
#[test]
fn commit_refuses_files_that_changed_after_the_form_opened() {
    let r = Repo::new("commit-changed");
    let w = r.work();
    git(&w, &["config", "user.name", "t"]);
    git(&w, &["config", "user.email", "t@example.com"]);
    git(&w, &["checkout", "-q", "-b", "fix"]);
    fs::write(w.join("seen.txt"), "seen\n").unwrap();
    let head = r.head();
    let seen = git_write::changes(&w).unwrap();
    assert_eq!(
        git_write::changes(&w).unwrap(),
        seen,
        "stable while nothing moves"
    );
    for late in [("seen.txt", "edited\n"), ("late.txt", "late\n")] {
        fs::write(w.join(late.0), late.1).unwrap();
        let e = git_write::commit(&w, "Add seen", &head, &seen).unwrap_err();
        assert_eq!(
            e,
            "not committed: the files changed since you opened this; review again"
        );
        assert_eq!(r.head(), head);
        assert!(
            git(&w, &["diff", "--cached", "--name-only"]).is_empty(),
            "nothing staged"
        );
    }
    let again = git_write::changes(&w).unwrap();
    assert_ne!(again, seen);
    git_write::commit(&w, "Add seen and late", &head, &again).unwrap();
    assert_eq!(
        git(&w, &["show", "--name-only", "--format=", "HEAD"]),
        "late.txt\nseen.txt"
    );
}

/// From a session folder below the repository's top: the commit takes every change in the repository (as the form
/// says and as the message input and the fingerprint read it), not only the subfolder's.
#[test]
fn commit_from_a_subfolder_takes_the_whole_repository() {
    let r = Repo::new("commit-sub");
    let w = r.work();
    git(&w, &["config", "user.name", "t"]);
    git(&w, &["config", "user.email", "t@example.com"]);
    git(&w, &["checkout", "-q", "-b", "fix"]);
    fs::create_dir_all(w.join("app/src")).unwrap();
    fs::write(w.join("app/src/in.txt"), "in\n").unwrap();
    fs::write(w.join("top.txt"), "top\n").unwrap();
    let sub = w.join("app");
    let head = r.head();
    let seen = git_write::changes(&sub).unwrap();
    assert_eq!(
        seen,
        git_write::changes(&w).unwrap(),
        "one fingerprint per repository"
    );
    git_write::commit(&sub, "Add both", &head, &seen).unwrap();
    assert_eq!(
        git(&w, &["show", "--name-only", "--format=", "HEAD"]),
        "app/src/in.txt\ntop.txt"
    );
    assert_eq!(git(&w, &["status", "--porcelain"]), "");
}

/// A repository on the branch `fix` for the choice in the Commit form.
fn choice(tag: &str) -> (Repo, PathBuf) {
    let r = Repo::new(tag);
    let w = r.work();
    git(&w, &["config", "user.name", "t"]);
    git(&w, &["config", "user.email", "t@example.com"]);
    git(&w, &["config", "core.quotepath", "false"]);
    git(&w, &["checkout", "-q", "-b", "fix"]);
    let lines = |from: u32| {
        (from..from + 40)
            .map(|n| format!("{n}\n"))
            .collect::<String>()
    };
    fs::write(w.join("part.txt"), lines(0)).unwrap();
    fs::write(w.join("old name.txt"), lines(100)).unwrap();
    fs::write(w.join("gone.txt"), "gone\n").unwrap();
    fs::write(w.join("kept.txt"), "one\n").unwrap();
    git(&w, &["add", "--all"]);
    git(&w, &["commit", "-q", "-m", "files"]);
    (r, w)
}
/// Commits `files` alone, from what the form reads now.
fn choose(r: &Repo, files: &[&str]) -> Result<(String, String), String> {
    let w = r.work();
    let head = git(&w, &["rev-parse", "-q", "--verify", "HEAD"]);
    let (seen, _) = git_write::draft_files(&w).unwrap();
    let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
    git_write::commit_files(&w, "Some", &head, &seen, Some(&files))
}
fn committed(w: &Path) -> String {
    git(
        w,
        &["show", "--name-status", "--no-renames", "--format=", "HEAD"],
    )
}
/// All that a commit must not move for the files it leaves: the index entries and the status lines.
fn state(w: &Path) -> String {
    git(w, &["ls-files", "-s"]) + "\n" + &git(w, &["status", "--porcelain", "-uall"])
}
fn part(w: &Path) {
    let text = fs::read_to_string(w.join("part.txt")).unwrap();
    let staged = text.replace("\n3\n", "\nthree\n");
    fs::write(w.join("part.txt"), &staged).unwrap();
    git(w, &["add", "part.txt"]);
    fs::write(w.join("part.txt"), staged.replace("\n30\n", "\nthirty\n")).unwrap();
}

/// Names that Git could read as an option or a pattern, and names of other letters: exactly the chosen ones go in.
#[test]
fn a_commit_of_chosen_files_takes_their_names_as_they_are() {
    let (r, w) = choice("some-names");
    let names = ["-dash", ":colon", "a b.txt", "st*r", "한글.txt"];
    for name in names.iter().chain(&["star", "colon", "left.txt"]) {
        fs::write(w.join(name), "new\n").unwrap();
    }
    choose(&r, &names).unwrap();
    assert_eq!(
        committed(&w),
        "A\t-dash\nA\t:colon\nA\ta b.txt\nA\tst*r\nA\t한글.txt"
    );
    assert_eq!(
        git(&w, &["status", "--porcelain", "-uall"]),
        "?? colon\n?? left.txt\n?? star"
    );
}

/// The files left out keep both of their states: one staged in part, one staged as new, one staged as deleted, one
/// renamed, one only edited.
#[test]
fn a_commit_of_chosen_files_leaves_the_others_as_they_were() {
    let (r, w) = choice("some-left");
    part(&w);
    fs::write(w.join("staged.txt"), "staged\n").unwrap();
    git(&w, &["add", "staged.txt"]);
    git(&w, &["rm", "-q", "gone.txt"]);
    git(&w, &["mv", "old name.txt", "new name.txt"]);
    let before = state(&w);
    fs::write(w.join("chosen.txt"), "chosen\n").unwrap();
    let half = git(&w, &["diff", "--cached", "--", "part.txt"]);
    choose(&r, &["chosen.txt"]).unwrap();
    assert_eq!(committed(&w), "A\tchosen.txt");
    let line = git(&w, &["ls-files", "-s", "chosen.txt"]) + "\n";
    assert_eq!(state(&w).replace(&line, ""), before);
    assert_eq!(git(&w, &["diff", "--cached", "--", "part.txt"]), half);
}

#[test]
fn a_commit_of_chosen_files_takes_a_rename_a_deletion_and_a_partly_staged_file_whole() {
    let (r, w) = choice("some-kinds");
    part(&w);
    fs::remove_file(w.join("gone.txt")).unwrap();
    git(&w, &["mv", "old name.txt", "new name.txt"]);
    fs::write(w.join("kept.txt"), "two\n").unwrap();
    let (_, files) = git_write::draft_files(&w).unwrap();
    let files = files.unwrap();
    let of = |p: &str| files.iter().find(|f| f.path == p).unwrap();
    assert_eq!(files.len(), 4);
    assert_eq!(of("new name.txt").old_path.as_deref(), Some("old name.txt"));
    assert_eq!(
        (of("part.txt").additions, of("part.txt").deletions),
        (Some(2), Some(2))
    );
    assert_eq!(of("gone.txt").deletions, Some(1));
    choose(&r, &["new name.txt", "gone.txt", "part.txt"]).unwrap();
    assert_eq!(
        committed(&w),
        "D\tgone.txt\nA\tnew name.txt\nD\told name.txt\nM\tpart.txt"
    );
    assert_eq!(git(&w, &["status", "--porcelain"]), "M kept.txt");
}

/// A hook's no, and no name set: nothing is committed, and what was staged is staged as before.
#[test]
fn a_failed_commit_of_chosen_files_leaves_the_staged_state() {
    let (r, w) = choice("some-failed");
    part(&w);
    fs::write(w.join("new.txt"), "new\n").unwrap();
    fs::write(w.join("kept.txt"), "two\n").unwrap();
    let (head, before) = (r.head(), state(&w));
    hook(
        &w.join(".git/hooks"),
        "pre-commit",
        "#!/bin/sh\ngit diff --cached --name-only >&2\nexit 1\n",
    );
    let e = choose(&r, &["new.txt", "kept.txt"]).unwrap_err();
    assert!(e.starts_with("not committed: git commit failed"), "{e}");
    assert!(
        e.ends_with("kept.txt\nnew.txt"),
        "the hook sees the chosen files: {e}"
    );
    assert_eq!((r.head(), state(&w)), (head.clone(), before.clone()));
    fs::remove_file(w.join(".git/hooks/pre-commit")).unwrap();
    // A lock of another Git.
    fs::write(w.join(".git/index.lock"), "").unwrap();
    assert!(choose(&r, &["new.txt"]).is_err());
    fs::remove_file(w.join(".git/index.lock")).unwrap();
    assert_eq!((r.head(), state(&w)), (head, before));
}

/// The undo of a failed commit gives back what `add` moved: a staged rename whose old name is a new file, and staged
/// text in a folder that a new file replaced.
#[test]
fn a_failed_commit_of_chosen_files_gives_back_what_a_new_file_replaced() {
    let (r, w) = choice("some-undo");
    git(&w, &["mv", "old name.txt", "new name.txt"]);
    fs::write(w.join("old name.txt"), "another\n").unwrap();
    hook(&w.join(".git/hooks"), "pre-commit", "#!/bin/sh\nexit 1\n");
    let before = state(&w);
    choose(&r, &["new name.txt", "old name.txt"]).unwrap_err();
    assert_eq!(state(&w), before);
    fs::create_dir(w.join("dir")).unwrap();
    fs::write(w.join("dir/in.txt"), "staged\n").unwrap();
    git(&w, &["add", "dir/in.txt"]);
    fs::remove_dir_all(w.join("dir")).unwrap();
    fs::write(w.join("dir"), "a file now\n").unwrap();
    let before = state(&w);
    choose(&r, &["dir", "dir/in.txt"]).unwrap_err();
    assert_eq!(state(&w), before);
}

/// A file at the old name of a rename that the list does not show would go in unseen: it is refused.
#[test]
fn a_commit_of_chosen_files_refuses_a_rename_whose_old_name_is_an_ignored_file() {
    let (r, w) = choice("some-ignored");
    fs::write(w.join(".gitignore"), "old name.txt\n").unwrap();
    git(&w, &["add", ".gitignore"]);
    git(&w, &["commit", "-q", "-m", "ignore"]);
    git(&w, &["mv", "old name.txt", "new name.txt"]);
    fs::write(w.join("old name.txt"), "secret\n").unwrap();
    let (head, before) = (r.head(), state(&w));
    let e = choose(&r, &["new name.txt"]).unwrap_err();
    assert_eq!(
        e,
        "not committed: there is a file at the old name of new name.txt; commit all files"
    );
    assert_eq!((r.head(), state(&w)), (head, before));
}

/// A rename of letter case alone, on a disk that takes both names for one file: Git cannot commit it by its names.
#[test]
fn a_commit_of_chosen_files_refuses_a_rename_of_letter_case_alone() {
    let (r, w) = choice("some-case");
    git(&w, &["mv", "kept.txt", "KEPT.txt"]);
    if !w.join("kept.txt").exists() {
        return; // this disk tells the two names apart
    }
    let (head, before) = (r.head(), state(&w));
    let e = choose(&r, &["KEPT.txt"]).unwrap_err();
    assert_eq!(
        e,
        "not committed: there is a file at the old name of KEPT.txt; commit all files"
    );
    assert_eq!((r.head(), state(&w)), (head, before));
}

/// Only names of the form's list, and the check of the fingerprint covers the files left out too.
#[test]
fn a_commit_of_chosen_files_refuses_other_names_and_any_change_since_the_form() {
    let (r, w) = choice("some-refused");
    fs::write(w.join("a.txt"), "a\n").unwrap();
    fs::write(w.join("kept.txt"), "two\n").unwrap();
    let (head, before) = (r.head(), state(&w));
    for other in ["../x", "/etc/hosts", "part.txt", ".", "*", ":/", "-A", ""] {
        let e = choose(&r, &["a.txt", other]).unwrap_err();
        assert_eq!(e, "not committed: a chosen file is not one the form showed");
    }
    assert!(choose(&r, &[]).is_err());
    let (seen, _) = git_write::draft_files(&w).unwrap();
    fs::write(w.join("kept.txt"), "three\n").unwrap();
    let e = git_write::commit_files(&w, "Some", &head, &seen, Some(&["a.txt".into()])).unwrap_err();
    assert!(e.starts_with("not committed: the files changed"), "{e}");
    assert_eq!((r.head(), state(&w)), (head, before));
}

/// A new file at the place of a folder, or under the old name of a rename: Git cannot commit one without the other.
#[test]
fn a_commit_of_chosen_files_refuses_half_of_a_change_at_one_place() {
    let (r, w) = choice("some-place");
    fs::create_dir(w.join("dir")).unwrap();
    fs::write(w.join("dir/in.txt"), "in\n").unwrap();
    git(&w, &["add", "--all"]);
    git(&w, &["commit", "-q", "-m", "dir"]);
    fs::remove_dir_all(w.join("dir")).unwrap();
    fs::write(w.join("dir"), "a file now\n").unwrap();
    git(&w, &["mv", "old name.txt", "new name.txt"]);
    fs::write(w.join("old name.txt"), "another\n").unwrap();
    let before = state(&w);
    for half in ["dir", "dir/in.txt", "new name.txt", "old name.txt"] {
        let e = choose(&r, &[half]).unwrap_err();
        assert!(e.contains("choose both"), "{half}: {e}");
    }
    assert_eq!(state(&w), before);
    choose(&r, &["dir", "dir/in.txt"]).unwrap();
    assert_eq!(committed(&w), "A\tdir\nD\tdir/in.txt");
}

#[test]
fn a_commit_of_chosen_files_says_that_a_merge_must_end_first() {
    let (r, w) = choice("some-merge");
    git(&w, &["checkout", "-q", "-b", "side"]);
    fs::write(w.join("side.txt"), "side\n").unwrap();
    git(&w, &["add", "side.txt"]);
    git(&w, &["commit", "-q", "-m", "side"]);
    git(&w, &["checkout", "-q", "fix"]);
    r.commit("own");
    git(&w, &["merge", "-q", "--no-commit", "--no-ff", "side"]);
    fs::write(w.join("new.txt"), "new\n").unwrap();
    let before = state(&w);
    let e = choose(&r, &["new.txt"]).unwrap_err();
    assert_eq!(
        e.lines().next().unwrap(),
        "not committed: finish the merge first, or commit all files"
    );
    assert_eq!(state(&w), before);
    // All files, as before: the merge ends.
    let seen = git_write::changes(&w).unwrap();
    git_write::commit(&w, "Merge", &r.head(), &seen).unwrap();
    assert_eq!(git(&w, &["log", "-1", "--format=%P"]).split(' ').count(), 2);
}

#[test]
fn a_commit_of_chosen_files_works_without_a_first_commit_and_with_a_submodule() {
    let r = Repo::new("some-first");
    let w = r.work();
    git(&w, &["config", "user.name", "t"]);
    git(&w, &["config", "user.email", "t@example.com"]);
    git(&w, &["checkout", "-q", "--orphan", "first"]);
    for name in ["one.txt", "two.txt", "three.txt"] {
        fs::write(w.join(name), "x\n").unwrap();
    }
    git(&w, &["add", "three.txt"]);
    let (seen, files) = git_write::draft_files(&w).unwrap();
    assert_eq!(files.unwrap().len(), 3);
    git_write::commit_files(&w, "First", "", &seen, Some(&["one.txt".into()])).unwrap();
    assert_eq!(committed(&w), "A\tone.txt");
    assert_eq!(
        git(&w, &["status", "--porcelain"]),
        "A  three.txt\n?? two.txt"
    );
    // A submodule's new commit goes in alone, too.
    git(&w, &["init", "-q", "sub"]);
    git(
        &w.join("sub"),
        &["commit", "-q", "--allow-empty", "-m", "s1"],
    );
    git(&w, &["add", "sub"]);
    git(&w, &["commit", "-q", "-m", "sub"]);
    git(
        &w.join("sub"),
        &["commit", "-q", "--allow-empty", "-m", "s2"],
    );
    choose(&r, &["sub"]).unwrap();
    assert_eq!(committed(&w), "M\tsub");
    assert_eq!(git(&w, &["status", "--porcelain"]), "?? two.txt");
}

/// This window with a core that does not know the choice: that core reads the request as today's and finds no
/// fingerprint in it, which it refuses (`commit`, "commit needs the changes the form showed").
#[test]
fn a_choice_on_the_wire_leaves_the_old_fingerprint_empty() {
    let wire = r#"{"op":"git_commit","session":"s","message":"m","head":"","some":{"files":["a"],"changes":"f"}}"#;
    let nunchiro_core::api::Request::GitCommit { changes, some, .. } =
        serde_json::from_str(wire).unwrap()
    else {
        panic!("not a commit")
    };
    assert_eq!(changes, "");
    assert_eq!(some.unwrap().files, ["a"]);
}
