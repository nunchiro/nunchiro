//! `facts.merged` of the worktree list: the core's proof that the work of a folder is merged. Each test runs a real
//! `nunchiro serve` on a short temp home with its own repositories; `hub` stands in for GitHub, and a `gh` shim answers
//! the question about merged pull requests. Every "not merged" case has a folder beside it that is proved.
#[path = "fixtures/home.rs"]
mod home;
use home::{git_env::scrubbed, spawn_serve, wait_until};
use nunchiro_core::{
    api::*,
    server::call,
    worktree_clean::{Cleaner, DELAY_MS, merged, pass},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    net::TcpStream,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};

const ACME: &str = "https://github.com/acme/app.git";
const QUESTION: &str = "pr|list|--repo|github.com/acme/app|--state|merged|--limit|300|--json|number,url,state,baseRefName,headRefOid|";
const ORIGIN_HEAD: &str = "refs/remotes/origin/HEAD";
const ORIGIN_MAIN: &str = "refs/remotes/origin/main";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = scrubbed("git")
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}
fn commit(dir: &Path, file: &str, text: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", text]);
}
fn tip(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}
/// The file of the folder's own log.
fn own_log(path: &Path) -> PathBuf {
    let dir = git(path, &["rev-parse", "--absolute-git-dir"]);
    Path::new(&dir).join("logs/HEAD")
}
/// Makes a commit on no branch, then goes back to `branch`.
fn lose(path: &Path, branch: &str) {
    git(path, &["switch", "-q", "--detach"]);
    commit(path, "only-here.txt", "on no branch");
    git(path, &["switch", "-q", branch]);
}
/// One row of `gh pr list --json`: pull request `n` of acme/app, merged into main with this head.
fn pull(n: u64, head: &str) -> Value {
    json!({"number":n,"url":format!("https://github.com/acme/app/pull/{n}"),"state":"MERGED","baseRefName":"main","headRefOid":head})
}

type Proofs = BTreeMap<PathBuf, Value>;
/// The folders a list must prove, each with its present tip and, for the exact head of a pull request, its number.
fn proved(folders: &[(&Path, Option<u64>)]) -> Proofs {
    folders
        .iter()
        .map(|(path, pr)| {
            let mut proof = json!({"tip": tip(path)});
            if let Some(n) = pr {
                proof["pr"] = json!(n);
            }
            (path.to_path_buf(), proof)
        })
        .collect()
}

struct Core {
    home: PathBuf,
    repo: PathBuf,
    hub: PathBuf,
    serve: home::ServeGuard,
}
impl Core {
    /// A project with one commit and no remote.
    fn new() -> Self {
        let home = home::short("wtmp");
        let (repo, hub, bin) = (home.join("repo"), home.join("hub"), home.join("bin"));
        for dir in [&repo, &bin] {
            fs::create_dir_all(dir).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        commit(&repo, "a.txt", "initial");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let serve = spawn_serve(&home, &[("PATH", &path)]);
        Self {
            home,
            repo,
            hub,
            serve,
        }
    }
    /// The project's origin is acme/app, and `hub` holds what was last fetched from it. No test asks the network: the
    /// remote-tracking refs are written from `hub`.
    fn on_github() -> Self {
        let core = Self::new();
        git(
            &core.home,
            &[
                "clone",
                "-q",
                core.repo.to_str().unwrap(),
                core.hub.to_str().unwrap(),
            ],
        );
        git(&core.repo, &["remote", "add", "origin", ACME]);
        core.fetched();
        git(&core.repo, &["symbolic-ref", ORIGIN_HEAD, ORIGIN_MAIN]);
        core
    }
    fn fetched(&self) {
        let spec = ["+refs/heads/main:", ORIGIN_MAIN].concat();
        let hub = self.hub.to_str().unwrap();
        git(&self.repo, &["fetch", "-q", "--no-tags", hub, &spec]);
    }
    /// Merges `branch` on the hub, then changes the same file there, so the content of the branch is not in main any
    /// more; the project fetches it. Its checkout stays where it was.
    fn land(&self, branch: &str, squash: bool) {
        self.merge_on_hub(branch, squash);
        commit(&self.hub, &format!("{branch}.txt"), "changed later");
        self.fetched();
    }
    /// Merges `branch` on the hub; the project fetches it.
    fn merge(&self, branch: &str, squash: bool) {
        self.merge_on_hub(branch, squash);
        self.fetched();
    }
    fn merge_on_hub(&self, branch: &str, squash: bool) {
        let head = ["refs/heads/", branch].concat();
        git(
            &self.hub,
            &["fetch", "-q", self.repo.to_str().unwrap(), &head],
        );
        if squash {
            git(&self.hub, &["merge", "-q", "--squash", "FETCH_HEAD"]);
            // Not the branch's own words: in the same second they would give the branch's own commit.
            git(&self.hub, &["commit", "-q", "-m", "squash merge"]);
        } else {
            let merge = ["merge", "-q", "--no-ff", "-m", "merged", "FETCH_HEAD"];
            git(&self.hub, &merge);
        }
    }
    fn wt(&self, operation: &str, extra: Value) -> Vec<Value> {
        let mut r = json!({"op":"worktree","operation":operation,"project":self.repo,"path":null,"branch":null,"base":"HEAD","label":""});
        for (k, v) in extra.as_object().unwrap() {
            r[k] = v.clone();
        }
        let reply = call(&self.home, serde_json::from_value(r).unwrap()).unwrap();
        let reply = serde_json::to_value(reply).unwrap();
        reply["worktrees"].as_array().unwrap().clone()
    }
    /// A worktree on `branch`, made at `base` when the branch is new.
    fn create(&self, branch: &str, base: &str) -> PathBuf {
        let made = self.wt("create", json!({"branch":branch,"base":base}));
        let row = made.iter().find(|w| w["branch"] == branch).unwrap();
        PathBuf::from(row["path"].as_str().unwrap())
    }
    /// A new worktree with one commit of its own, which adds `<branch>.txt`.
    fn work(&self, branch: &str) -> PathBuf {
        let path = self.create(branch, "HEAD");
        commit(&path, &format!("{branch}.txt"), branch);
        path
    }
    /// The folders one list proves, with the proof as sent. Every folder must have its counts, so a folder that could
    /// not be read never passes for one that is not merged.
    fn proofs(&self) -> Proofs {
        self.wt("list", json!({}))
            .into_iter()
            .filter_map(|w| {
                assert!(w["facts"].is_object(), "no facts: {w}");
                let proof = w["facts"]["merged"].clone();
                let path = PathBuf::from(w["path"].as_str().unwrap());
                (!proof.is_null()).then_some((path, proof))
            })
            .collect()
    }
    fn window(&self, request: Value) {
        let v = self.frame(json!({"request": request}));
        assert!(v["Ok"].is_object(), "{request}: {v}");
    }
    /// The window's remove of a folder whose proof named `tip`: the core's answer.
    fn remove(&self, path: &Path, tip: &str) -> Value {
        let request = json!({"op":"worktree","operation":"remove","project":null,"path":path,"branch":null,"base":"HEAD","label":""});
        self.frame(json!({"request": request, "expected_tip": tip}))
    }
    /// The same remove, refused with the folder untouched.
    fn refused(&self, path: &Path, tip: &str, why: &str) {
        let v = self.remove(path, tip);
        let error = v["Err"].as_str().unwrap_or_default();
        assert!(error.contains(why), "{}: {v}", path.display());
        assert!(path.join(".git").exists(), "{}", path.display());
    }
    /// The window's remove without a tip.
    fn ask(&self, path: &Path, confirm: &Value) -> Value {
        let request = json!({"op":"worktree","operation":"remove","project":null,"path":path,"branch":null,"base":"HEAD","label":"","confirm":confirm});
        self.frame(json!({"request": request}))
    }
    /// The owner's cleanup script of this project.
    fn cleanup(&self, script: &str) {
        let scripts =
            json!({"worktree.scripts": {self.repo.to_str().unwrap(): {"cleanup": script}}});
        let r = json!({"op":"quit_settings","patch":{"features": scripts}});
        call(&self.home, serde_json::from_value(r).unwrap()).unwrap();
    }
    /// Sends one frame of the window and returns the core's response to it.
    fn frame(&self, mut frame: Value) -> Value {
        frame["id"] = json!(7);
        let info = serde_json::to_value(call(&self.home, Request::WindowAuth).unwrap()).unwrap();
        let port = info["port"].as_u64().unwrap() as u16;
        let mut req = format!("ws://127.0.0.1:{port}/ws")
            .into_client_request()
            .unwrap();
        let token = info["token"].as_str().unwrap();
        let protocol = format!("nunchiro.v1, nunchiro.token.{token}");
        for (name, value) in [
            ("Origin", "tauri://localhost"),
            ("Sec-WebSocket-Protocol", protocol.as_str()),
        ] {
            req.headers_mut()
                .insert(name, HeaderValue::from_str(value).unwrap());
        }
        let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        let mut ws = tungstenite::client(req, stream).unwrap().0;
        ws.send(Message::Text(frame.to_string().into())).unwrap();
        loop {
            if let Message::Text(t) = ws.read().unwrap() {
                let mut v: Value = serde_json::from_str(&t).unwrap();
                if v["id"] == 7 {
                    return v["response"].take();
                }
            }
        }
    }
    /// A program that the core finds before the system's.
    fn program(&self, name: &str, script: &str) {
        let file = self.home.join("bin").join(name);
        fs::write(&file, script).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        // macOS checks a new executable at its first run: that run is this one, outside the core's time limit.
        let first = std::process::Command::new(&file).arg("--version").status();
        assert!(first.unwrap().success());
    }
    /// A `git` that does `act` when the core asks for a log of the folder, else what git does.
    fn git_for_logs(&self, question: &str, act: &str) {
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  *\" reflog {question}\"*\" HEAD\") {act} ;;\nesac\nexec /usr/bin/git \"$@\"\n"
        );
        self.program("git", &script);
    }
    /// A `gh` that logs its arguments and answers the question about merged pull requests with `rows`.
    fn gh(&self, rows: Value) {
        let answer = self.home.join("merged.json");
        fs::write(&answer, rows.to_string()).unwrap();
        let script = format!(
            "#!/bin/sh\nprintf '%s|' \"$@\" >> '{log}'\nprintf '\\n' >> '{log}'\ncase \"$*\" in\n  *'--state merged'*) exec /bin/cat '{answer}' ;;\n  *) printf '[]' ;;\nesac\n",
            log = self.home.join("gh.log").display(),
            answer = answer.display(),
        );
        self.program("gh", &script);
        fs::remove_file(self.home.join("gh.log")).unwrap();
    }
    /// The questions about merged pull requests that were asked, one line of arguments each.
    fn asked(&self) -> Vec<String> {
        fs::read_to_string(self.home.join("gh.log"))
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("|--state|merged|"))
            .map(String::from)
            .collect()
    }
    /// The user watches a pull request of acme/app, so the core shows this repository.
    fn watch(&self) {
        self.window(json!({"op":"pr_watch","url":"https://github.com/acme/app/pull/1","on":true}));
    }
    /// Live status on, the repository shown, the window in front.
    fn live(&self) {
        self.window(json!({"op":"pr_live_set","on":true}));
        self.watch();
        self.window(json!({"op":"pr_front","front":true}));
    }
    /// The first list that proves `path`: the answer of `gh` comes after the list that asked for it.
    fn proofs_with(&self, path: &Path) -> Proofs {
        let first = self.proofs();
        if first.contains_key(path) {
            return first;
        }
        // Wait cheaply on `gh.log` before polling `worktree list` so we do not flood git while `pr_live` ticks.
        let asked_what = format!("gh asked for {}", path.display());
        wait_until(&asked_what, Duration::from_secs(20), || {
            let asked = self.asked();
            if asked.is_empty() { Err(asked) } else { Ok(()) }
        });
        let what = format!("a proof for {}", path.display());
        wait_until(&what, Duration::from_secs(20), || {
            let proofs = self.proofs();
            if proofs.contains_key(path) {
                Ok(proofs)
            } else {
                Err((proofs, self.asked()))
            }
        })
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        self.serve.stop();
        if !std::thread::panicking() {
            // A core on its own home makes its worktrees beside that home, under this name.
            let name = self.home.file_name().unwrap().to_string_lossy();
            let _ = fs::remove_dir_all(self.home.with_file_name(format!("{name}-worktrees")));
            let _ = fs::remove_dir_all(&self.home);
        }
    }
}

#[test]
fn work_in_githubs_default_branch_is_merged_with_a_checkout_far_behind() {
    let core = Core::on_github();
    let before = tip(&core.repo);
    let landed = core.work("landed");
    let more = core.work("more");
    let open = core.work("open");
    core.land("landed", false);
    core.land("more", false);
    assert_eq!(core.proofs(), proved(&[(&landed, None), (&more, None)]));
    // A commit after the merge, and a branch that was never merged: the tip is what counts.
    commit(&more, "after.txt", "after the merge");
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    // With a file that is not committed the work is merged all the same: the window keeps the folder's row for it.
    fs::write(landed.join("wip.txt"), "x").unwrap();
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    assert!(open.exists());
    assert_eq!(tip(&core.repo), before, "the checkout moved");
}

/// A branch stays when its folder goes, so a project collects them: the list of the merged ones passes 65,536 bytes.
#[test]
fn many_kept_branches_do_not_hide_a_merged_folder() {
    let core = Core::on_github();
    let old = tip(&core.repo);
    let landed = core.work("landed");
    core.land("landed", false);
    let one = proved(&[(&landed, None)]);
    assert_eq!(core.proofs(), one);
    let heads = core.repo.join(".git/refs/heads");
    for n in 0..900 {
        let name = format!("finished-work-of-an-earlier-week-{n:04}");
        fs::write(heads.join(name), format!("{old}\n")).unwrap();
    }
    assert_eq!(core.proofs(), one);
}

/// The automatic clean's rule compares with the checkout's HEAD. That is no proof here: the checkout may be on any
/// branch, and work that changes nothing in the end counts as merged there.
#[test]
fn the_checkout_is_never_a_proof() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    core.work("elsewhere");
    let empty = core.create("empty", "HEAD");
    git(
        &empty,
        &["commit", "-q", "--allow-empty", "-m", "only words"],
    );
    let cancelled = core.work("cancelled");
    git(&cancelled, &["rm", "-q", "cancelled.txt"]);
    git(&cancelled, &["commit", "-q", "-m", "taken back"]);
    git(&core.repo, &["switch", "-q", "-c", "side"]);
    git(
        &core.repo,
        &["merge", "-q", "--no-ff", "-m", "merged", "elsewhere"],
    );
    for branch in ["elsewhere", "empty", "cancelled"] {
        assert!(merged(&core.repo, branch), "the clean's rule: {branch}");
    }
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    git(&core.repo, &["remote", "remove", "origin"]);
    assert_eq!(core.proofs(), Proofs::new(), "without a remote");
}

#[test]
fn a_merged_pull_request_proves_its_head_and_older_commits() {
    let core = Core::on_github();
    let older = core.work("older");
    let head = core.create("newest", "older");
    commit(&head, "newest.txt", "the last repair");
    let later = core.work("later");
    let merged_later = tip(&later);
    // A name used twice: the pull request merged the first branch of this name, the folder is on the second.
    git(&core.repo, &["switch", "-q", "-c", "reused"]);
    commit(&core.repo, "first.txt", "first use of the name");
    let first = tip(&core.repo);
    git(&core.repo, &["switch", "-q", "main"]);
    git(&core.repo, &["branch", "-q", "-D", "reused"]);
    core.work("reused");
    for branch in ["newest", "later"] {
        core.land(branch, true);
    }
    commit(&later, "after.txt", "after the merge");
    core.gh(json!([
        pull(12, &tip(&head)),
        pull(13, &merged_later),
        pull(14, &first)
    ]));
    assert_eq!(core.proofs(), Proofs::new(), "proved before gh was asked");
    core.live();
    assert_eq!(
        core.proofs_with(&head),
        proved(&[(&head, Some(12)), (&older, None)])
    );
}

#[test]
fn only_merged_rows_of_this_repository_and_base_count() {
    let core = Core::on_github();
    let good = core.work("good");
    let mut rows = vec![];
    for (n, (name, field, value)) in [
        ("open", "state", "OPEN"),
        ("closed", "state", "CLOSED"),
        ("other-base", "baseRefName", "release"),
        (
            "other-repository",
            "url",
            "https://github.com/acme/other/pull/2",
        ),
        ("not-a-pull", "url", "https://github.com/acme/app/issues/2"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut row = pull(n as u64 + 20, &tip(&core.work(name)));
        row[field] = json!(value);
        rows.push(row);
    }
    // A head that is no full commit id never reaches git, not even as an option or a branch name.
    let short = core.work("short");
    for head in [&tip(&short)[..12], "short", "refs/heads/short", "--all", ""] {
        rows.push(pull(30, head));
    }
    rows.push(pull(12, &tip(&good)));
    core.gh(json!(rows));
    core.live();
    assert_eq!(core.proofs_with(&good), proved(&[(&good, Some(12))]));
}

#[test]
fn a_missing_head_does_not_hide_the_others() {
    let core = Core::on_github();
    let first = core.work("first");
    let last = core.work("last");
    core.gh(json!([
        pull(12, &tip(&first)),
        pull(13, &"0123456789".repeat(4)),
        pull(14, &tip(&last))
    ]));
    core.live();
    assert_eq!(
        core.proofs_with(&last),
        proved(&[(&first, Some(12)), (&last, Some(14))])
    );
}

#[test]
fn a_folder_without_own_commits_is_never_merged_work() {
    let core = Core::on_github();
    let real = core.work("real");
    let no_log = core.work("no-log");
    let forwarded = core.create("forwarded", "HEAD");
    core.land("real", false);
    core.land("no-log", false);
    // The checkout has all of it too, so no proof may accept these folders.
    git(&core.repo, &["merge", "-q", "--ff-only", ORIGIN_MAIN]);
    core.create("unused", "HEAD");
    let renamed = core.create("made-up-name", "HEAD");
    git(&renamed, &["branch", "-m", "made-up-name", "from-a-title"]);
    let stacked = core.create("stacked", "real");
    let reset = core.work("reset");
    git(&reset, &["reset", "-q", "--hard", "real"]);
    git(&forwarded, &["merge", "-q", "--ff-only", "main"]);
    // Without the branch's log nobody can tell whose commits they are.
    assert!(no_log.exists());
    fs::remove_file(core.repo.join(".git/logs/refs/heads/no-log")).unwrap();
    assert_eq!(core.proofs(), proved(&[(&real, None)]));
    // The first own commit is not merged yet.
    commit(&stacked, "stacked.txt", "stacked");
    assert_eq!(core.proofs(), proved(&[(&real, None)]));
}

#[test]
fn the_proof_is_for_the_branch_and_the_folder_together() {
    let core = Core::on_github();
    let on_branch = core.work("on-branch");
    let detached = core.work("detached");
    let elsewhere = core.work("elsewhere");
    for branch in ["on-branch", "detached", "elsewhere"] {
        core.land(branch, false);
    }
    git(&detached, &["switch", "-q", "--detach"]);
    git(&elsewhere, &["switch", "-q", "--detach", "HEAD~1"]);
    assert_eq!(core.proofs(), proved(&[(&on_branch, None)]));
    // A folder on the default branch itself is no finished work, although all its commits are there.
    git(&core.repo, &["switch", "-q", "-c", "dev"]);
    let default = core.create("main", "HEAD");
    commit(&default, "main.txt", "committed on main");
    core.land("main", false);
    assert_eq!(core.proofs(), proved(&[(&on_branch, None)]));
}

#[test]
fn a_commit_only_the_folders_own_log_knows_keeps_the_folder() {
    let core = Core::on_github();
    let amended = core.work("amended");
    git(&amended, &["commit", "-q", "--amend", "-m", "better words"]);
    let stray = core.work("stray");
    core.land("amended", false);
    core.land("stray", false);
    // An amended commit is in the log of the branch, which stays with the branch.
    let both = proved(&[(&amended, None), (&stray, None)]);
    assert_eq!(core.proofs(), both);
    git(&stray, &["switch", "-q", "--detach"]);
    commit(&stray, "stray.txt", "on no branch");
    let only_here = tip(&stray);
    git(&stray, &["switch", "-q", "stray"]);
    commit(&stray, "more.txt", "back on the branch");
    core.merge("stray", false);
    assert_eq!(core.proofs(), proved(&[(&amended, None)]));
    // Kept by a branch: nothing is only here any more.
    git(&stray, &["branch", "rescued", &only_here]);
    let both = proved(&[(&amended, None), (&stray, None)]);
    assert_eq!(core.proofs(), both);
}

/// The branch and its log stay when a folder goes, so the branch alone looks like finished work of the next folder.
#[test]
fn a_folder_made_for_a_merged_branch_waits_for_its_own_commit() {
    let core = Core::on_github();
    let real = core.work("real");
    let undone = core.work("undone");
    let again = core.work("again");
    for branch in ["real", "undone", "again"] {
        core.land(branch, false);
    }
    let all = proved(&[(&real, None), (&undone, None), (&again, None)]);
    assert_eq!(core.proofs(), all);
    let gone = core.remove(&undone, &tip(&undone));
    assert!(gone["Ok"].is_object() && !undone.exists(), "{gone}");
    core.wt("restore", json!({"path": undone, "branch": "undone"}));
    let at = again.to_str().unwrap();
    git(&core.repo, &["worktree", "remove", at]);
    git(&core.repo, &["worktree", "add", "-q", at, "again"]);
    assert_eq!(core.proofs(), proved(&[(&real, None)]));
    // Its own commit counts once that one is merged too.
    commit(&again, "second.txt", "second");
    assert_eq!(core.proofs(), proved(&[(&real, None)]));
    core.merge("again", false);
    assert_eq!(core.proofs(), proved(&[(&real, None), (&again, None)]));
}

#[test]
fn only_the_action_of_a_log_line_counts() {
    let core = Core::on_github();
    let mut words = vec![];
    for (branch, message) in [
        ("w1", "reset: moving to HEAD"),
        ("w2", "checkout: moving from a to b"),
        ("w3", "branch: Created from HEAD"),
    ] {
        let path = core.create(branch, "HEAD");
        fs::write(path.join(format!("{branch}.txt")), branch).unwrap();
        git(&path, &["add", "."]);
        git(&path, &["commit", "-q", "-m", message]);
        core.land(branch, false);
        words.push(path);
    }
    // "merge commit: Fast-forward" is the line of a branch named "commit", and no commit was made here.
    let forwarded = core.create("forwarded", "HEAD");
    git(&core.repo, &["branch", "commit", "w1"]);
    git(&forwarded, &["merge", "-q", "--ff-only", "commit"]);
    // A move with no words ends the search: nobody can tell what it was.
    let silent = core.work("silent");
    let next = git(
        &silent,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "moved"],
    );
    git(&silent, &["update-ref", "HEAD", &next]);
    core.land("silent", false);
    let want: Vec<_> = words.iter().map(|p| (p.as_path(), None)).collect();
    assert_eq!(core.proofs(), proved(&want));
}

#[test]
fn a_remove_checks_the_proof_before_the_cleanup_script() {
    let core = Core::on_github();
    core.cleanup("touch ../cleaned");
    let names = ["good", "moved", "detached", "stray"];
    let [good, moved, detached, stray] = names.map(|branch| core.work(branch));
    for branch in names {
        core.land(branch, false);
    }
    let cleaned = good.with_file_name("cleaned");
    let old = tip(&moved);
    commit(&moved, "after.txt", "after the list");
    git(&detached, &["switch", "-q", "--detach"]);
    git(&stray, &["switch", "-q", "--detach"]);
    commit(&stray, "only-here.txt", "on no branch");
    git(&stray, &["switch", "-q", "stray"]);
    core.refused(&moved, &old, "nothing was removed");
    core.refused(&detached, &tip(&detached), "nothing was removed");
    core.refused(
        &stray,
        &tip(&stray),
        "a commit that is on no branch; nothing was removed",
    );
    let short = &tip(&good)[..12];
    for text in ["", "HEAD", "good", short] {
        core.refused(&good, text, "invalid worktree request");
    }
    let list = json!({"op":"worktree","operation":"list","project":null,"path":null,"branch":null,"base":"HEAD","label":""});
    let listed = core.frame(json!({"request": list, "expected_tip": tip(&good)}));
    assert_eq!(listed["Err"], "invalid worktree request");
    assert!(!cleaned.exists(), "a refused remove ran the script");
    let done = core.remove(&good, &tip(&good));
    assert!(done["Ok"].is_object() && !good.exists(), "{done}");
    assert!(cleaned.exists());
    git(&core.repo, &["rev-parse", "--verify", "refs/heads/good"]);
}

#[test]
fn a_move_during_the_cleanup_script_keeps_the_folder() {
    let core = Core::on_github();
    let [moved, landed] = ["moved", "landed"].map(|branch| core.work(branch));
    core.land("moved", false);
    core.land("landed", false);
    core.cleanup("git switch -q --detach");
    core.refused(&moved, &tip(&moved), "nothing was removed");
    let head = git(&moved, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(head, "HEAD", "the script did not detach it");
    // Not the same folder: after a checkout it has no commit of its own, so no list proves it.
    core.cleanup("true");
    let done = core.remove(&landed, &tip(&landed));
    assert!(done["Ok"].is_object() && !landed.exists(), "{done}");
}

/// The commits of a squash merge are on no remote branch. Only the core's own proof excuses them, never a file.
#[test]
fn squash_merged_work_goes_only_while_the_core_can_prove_it() {
    let core = Core::on_github();
    let names = ["squashed", "secret", "forgotten"];
    let [squashed, secret, forgotten] = names.map(|branch| core.work(branch));
    for branch in names {
        core.land(branch, true);
    }
    fs::write(core.repo.join(".git/info/exclude"), ".env\n").unwrap();
    fs::write(secret.join(".env"), "KEY=1").unwrap();
    core.gh(json!([
        pull(12, &tip(&squashed)),
        pull(13, &tip(&secret)),
        pull(14, &tip(&forgotten))
    ]));
    core.live();
    let all = [
        (squashed.as_path(), Some(12)),
        (secret.as_path(), Some(13)),
        (forgotten.as_path(), Some(14)),
    ];
    assert_eq!(core.proofs_with(&squashed), proved(&all));
    core.cleanup("touch ../cleaned");
    let cleaned = squashed.with_file_name("cleaned");
    let kept = core.remove(&secret, &tip(&secret));
    assert_eq!(kept["Ok"]["loss"]["ignored_total"], 1, "{kept}");
    assert!(secret.join(".env").exists() && !cleaned.exists());
    let done = core.remove(&squashed, &tip(&squashed));
    assert!(done["Ok"].is_object() && !squashed.exists(), "{done}");
    assert!(cleaned.exists());
    core.window(json!({"op":"pr_live_set","on":false}));
    let kept = core.remove(&forgotten, &tip(&forgotten));
    assert_eq!(kept["Ok"]["loss"]["unpushed_total"], 1, "{kept}");
    assert!(forgotten.exists());
}

#[test]
fn a_remote_that_is_not_the_one_repository_is_never_used() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    let ssh = "git@github.com:acme/app.git";
    let mirror_main = "refs/remotes/mirror/main";
    let mirror_dev = "refs/remotes/mirror/develop";
    let mirror_head = "refs/remotes/mirror/HEAD";
    let mirror = ["remote", "add", "mirror", ssh];
    let no_mirror: &[&[&str]] = &[&["remote", "remove", "mirror"]];
    let head_back: &[&[&str]] = &[&["symbolic-ref", ORIGIN_HEAD, ORIGIN_MAIN]];
    type Commands<'a> = &'a [&'a [&'a str]];
    let cases: [(&str, bool, Commands, Commands); 7] = [
        (
            "two remotes of one repository",
            true,
            &[
                &mirror,
                &["update-ref", mirror_main, ORIGIN_MAIN],
                &["symbolic-ref", mirror_head, mirror_main],
            ],
            no_mirror,
        ),
        (
            "a remote on another host",
            true,
            &[&["remote", "add", "mirror", "https://gitlab.com/acme/app.git"]],
            no_mirror,
        ),
        (
            "a fork and its source",
            false,
            &[&["remote", "add", "mirror", "https://github.com/me/app.git"]],
            no_mirror,
        ),
        (
            "two default branches",
            false,
            &[
                &mirror,
                &["update-ref", mirror_dev, ORIGIN_MAIN],
                &["symbolic-ref", mirror_head, mirror_dev],
            ],
            no_mirror,
        ),
        (
            "no default branch recorded",
            false,
            &[&["symbolic-ref", "-d", ORIGIN_HEAD]],
            head_back,
        ),
        (
            "a default branch outside the remote",
            false,
            &[&["symbolic-ref", ORIGIN_HEAD, "refs/heads/landed"]],
            head_back,
        ),
        (
            "an address git rewrites to another place",
            false,
            &[&["config", "url./elsewhere/.insteadOf", "https://github.com/"]],
            &[&["config", "--unset", "url./elsewhere/.insteadOf"]],
        ),
    ];
    let one = proved(&[(&landed, None)]);
    for (name, counts, change, back) in cases {
        assert_eq!(core.proofs(), one, "before: {name}");
        change.iter().for_each(|args| drop(git(&core.repo, args)));
        let want = if counts { one.clone() } else { Proofs::new() };
        assert_eq!(core.proofs(), want, "{name}");
        back.iter().for_each(|args| drop(git(&core.repo, args)));
    }
    assert_eq!(core.proofs(), one);
}

/// After a restart the core knows no pull request: a managed folder without a proof is enough for the question.
#[test]
fn a_new_core_that_knows_no_pull_request_asks_once_and_proves_the_folder() {
    let core = Core::on_github();
    let squashed = core.work("squashed");
    core.land("squashed", true);
    core.gh(json!([pull(12, &tip(&squashed))]));
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    assert_eq!(
        core.proofs_with(&squashed),
        proved(&[(&squashed, Some(12))])
    );
    assert_eq!(core.asked().len(), 1);
}

#[test]
fn gh_is_asked_once_and_only_while_live_status_is_on_and_the_window_in_front() {
    let core = Core::on_github();
    let squashed = core.work("squashed");
    core.land("squashed", true);
    core.gh(json!([pull(12, &tip(&squashed))]));
    let quiet = |when: &str| {
        for _ in 0..3 {
            assert_eq!(core.proofs(), Proofs::new(), "{when}");
        }
        assert_eq!(core.asked(), Vec::<String>::new(), "{when}");
    };
    core.window(json!({"op":"pr_front","front":true}));
    quiet("live status off");
    core.window(json!({"op":"pr_front","front":false}));
    core.window(json!({"op":"pr_live_set","on":true}));
    quiet("the window is not in front");
    core.window(json!({"op":"pr_front","front":true}));
    let one = proved(&[(&squashed, Some(12))]);
    assert_eq!(core.proofs_with(&squashed), one);
    // A new folder to prove does not ask again within ten minutes.
    core.work("open");
    assert_eq!(core.proofs(), one);
    assert_eq!(core.asked(), [QUESTION]);
    // Turned off, the answer is forgotten.
    core.window(json!({"op":"pr_live_set","on":false}));
    assert_eq!(core.proofs(), Proofs::new());
    // Turned on again, the ten minutes still count.
    core.window(json!({"op":"pr_live_set","on":true}));
    for _ in 0..5 {
        assert_eq!(core.proofs(), Proofs::new());
    }
    assert_eq!(core.asked().len(), 1);
}

#[test]
fn the_question_makes_no_repository_known() {
    let core = Core::on_github();
    let squashed = core.work("squashed");
    core.land("squashed", true);
    core.gh(json!([pull(12, &tip(&squashed))]));
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    core.proofs_with(&squashed);
    let listed = core.frame(json!({"request": {"op":"pr_list"}}));
    assert_eq!(listed["Ok"]["prs"], json!([]), "{listed}");
    let url = "https://github.com/acme/app/pull/12";
    let head = tip(&squashed);
    for request in [
        json!({"op":"pr_view","url":url}),
        json!({"op":"pr_merge","url":url,"method":"squash","head":head}),
    ] {
        let v = core.frame(json!({"request": request}));
        let error = v["Err"].as_str().unwrap_or_default();
        assert!(error.starts_with("not a repository of a PR"), "{v}");
    }
    let log = fs::read_to_string(core.home.join("gh.log")).unwrap();
    assert_eq!(log.lines().count(), 1, "{log}");
}

/// The question names a repository by a plain owner and name.
#[test]
fn gh_is_asked_only_about_a_plain_owner_and_name() {
    let core = Core::on_github();
    core.work("open");
    core.gh(json!([]));
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    for url in [
        "https://github.com/acme/app?tab=readme",
        "git@github.com:git@other.example:x/app.git",
    ] {
        git(&core.repo, &["remote", "set-url", "origin", url]);
        core.proofs();
    }
    git(&core.repo, &["remote", "set-url", "origin", ACME]);
    wait_until("the question", Duration::from_secs(20), || {
        core.proofs();
        let asked = core.asked();
        let plain = asked.iter().any(|q| q.contains("acme/app|"));
        if plain { Ok(()) } else { Err(asked) }
    });
    assert_eq!(core.asked().len(), 1, "{:?}", core.asked());
}

/// The question names the repository; the branch is compared on this Mac.
#[test]
fn the_question_names_the_repository() {
    let core = Core::on_github();
    core.work("open");
    core.gh(json!([]));
    let next = "refs/remotes/origin/next";
    git(&core.repo, &["update-ref", next, &tip(&core.repo)]);
    git(&core.repo, &["symbolic-ref", ORIGIN_HEAD, next]);
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    wait_until("the question", Duration::from_secs(20), || {
        core.proofs();
        let asked = core.asked();
        if asked.is_empty() { Err(asked) } else { Ok(()) }
    });
    assert_eq!(core.asked(), [QUESTION]);
}

/// The core's log quotes a `gh` that fails: the host and a path stay, a token and the user part of an address do not.
#[test]
fn the_log_of_a_failed_question_has_no_token_and_no_password() {
    let core = Core::on_github();
    core.work("open");
    let token = ["ghp_", &"a1B2".repeat(9)].concat();
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  *'--state merged'*) echo 'fatal: https://ada:hunter2@github.com/acme/app.git with {token} from /etc/gh/hosts.yml' >&2; exit 1 ;;\nesac\n"
    );
    core.program("gh", &script);
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    let line = wait_until("the line in the log", Duration::from_secs(20), || {
        core.proofs();
        let log = fs::read_to_string(core.home.join("logs/core.log")).unwrap_or_default();
        let line = log.lines().find(|l| l.contains("merged pull requests of"));
        line.map(String::from).ok_or(log)
    });
    for kept in [
        "acme/app: gh failed: ",
        "github.com/acme/app.git",
        "/etc/gh/hosts.yml",
    ] {
        assert!(line.contains(kept), "{kept}: {line}");
    }
    for gone in [token.as_str(), "hunter2", "ada:"] {
        assert!(!line.contains(gone), "{gone}: {line}");
    }
}

#[test]
fn gh_is_asked_about_no_repository_but_the_one_of_the_proof() {
    let core = Core::on_github();
    core.work("open");
    core.gh(json!([]));
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    let mirror = |url: &str| drop(git(&core.repo, &["remote", "add", "mirror", url]));
    mirror("https://github.com/me/app.git");
    for _ in 0..3 {
        assert_eq!(core.proofs(), Proofs::new());
    }
    assert_eq!(core.asked(), Vec::<String>::new(), "a fork and its source");
    git(&core.repo, &["remote", "remove", "mirror"]);
    mirror("https://gitlab.com/other/app.git");
    wait_until("the question", Duration::from_secs(20), || {
        core.proofs();
        match core.asked().as_slice() {
            [one] if one.contains("|--repo|github.com/acme/app|") => Ok(()),
            asked => Err(asked.to_vec()),
        }
    });
}

/// The small × takes the project out of the added ones, but its row stays while it has a managed folder.
#[test]
fn a_project_that_keeps_its_row_after_a_remove_is_still_asked_about() {
    let core = Core::on_github();
    let squashed = core.work("squashed");
    core.land("squashed", true);
    core.gh(json!([pull(12, &tip(&squashed))]));
    for added in [true, false] {
        let edit = json!({"op":"add","project":core.repo,"added":added});
        let r = json!({"op":"tree_edit","edit":edit});
        let reply = call(&core.home, serde_json::from_value(r).unwrap()).unwrap();
        let tree = serde_json::to_value(reply).unwrap()["tree"].take();
        assert_eq!(tree["added"].is_array(), added, "{tree}");
    }
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    assert_eq!(
        core.proofs_with(&squashed),
        proved(&[(&squashed, Some(12))])
    );
    assert_eq!(core.asked().len(), 1);
}

/// The window has no row for a project whose last managed folder is gone and that has no session.
#[test]
fn gh_is_not_asked_about_a_project_without_a_managed_folder() {
    let core = Core::on_github();
    let gone = core.work("gone");
    core.gh(json!([]));
    fs::remove_dir_all(&gone).unwrap();
    core.window(json!({"op":"pr_live_set","on":true}));
    core.window(json!({"op":"pr_front","front":true}));
    for _ in 0..3 {
        assert_eq!(core.wt("list", json!({}))[0]["missing"], true);
    }
    core.wt("forget", json!({"path": gone}));
    assert_eq!(core.wt("list", json!({})), Vec::<Value>::new());
    assert_eq!(core.asked(), Vec::<String>::new());
    core.work("open");
    wait_until("the question", Duration::from_secs(20), || {
        core.proofs();
        match core.asked().len() {
            1 => Ok(()),
            n => Err(n),
        }
    });
}

#[test]
fn gh_is_not_asked_with_nothing_left_to_prove() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    let dirty = core.work("dirty");
    fs::write(dirty.join("wip.txt"), "x").unwrap();
    core.gh(json!([]));
    core.live();
    for _ in 0..3 {
        assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    }
    assert_eq!(core.asked(), Vec::<String>::new());
    core.work("open");
    wait_until("the question", Duration::from_secs(20), || {
        core.proofs();
        match core.asked().len() {
            1 => Ok(()),
            n => Err(n),
        }
    });
}

/// The automatic clean keeps its own rule: it compares with the checkout only, and takes no proof from GitHub.
#[test]
fn the_automatic_clean_does_not_use_the_new_proof() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    let local = core.work("local");
    git(
        &core.repo,
        &["merge", "-q", "--no-ff", "-m", "merged", "local"],
    );
    let mut cleaner = Cleaner::default();
    let mut look = |now| {
        pass(
            &core.home,
            &core.home.join("worktrees"),
            true,
            now,
            &[],
            &mut cleaner,
            &mut |_| Ok(()),
            &mut |_| {},
            &|| false,
        )
    };
    assert!(look(1_000_000_000).is_empty());
    let done = look(1_000_000_000 + DELAY_MS);
    assert_eq!(
        done.iter().map(|d| &d.path).collect::<Vec<_>>(),
        [&local],
        "only what the checkout has"
    );
    assert!(landed.exists());
    assert!(!merged(&core.repo, "landed"));
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
}

/// Breaker: no proof is asked for here, as in the panel's "No commits" group and "Clear finished". The commit is on no
/// branch, in no other log and in no loss list.
#[test]
fn breaker_a_remove_without_a_tip_keeps_a_commit_on_no_branch() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    git(&stray, &["switch", "-q", "--detach"]);
    commit(&stray, "only-here.txt", "on no branch");
    git(&stray, &["switch", "-q", "stray"]);
    assert_eq!(core.proofs(), Proofs::new());
    let request = json!({"op":"worktree","operation":"remove","project":null,"path":stray,"branch":null,"base":"HEAD","label":""});
    let v = core.frame(json!({"request": request}));
    assert!(stray.exists(), "the commit is gone with the folder: {v}");
}

/// Breaker: the user switched to a new branch after the list. The commit is the same; the folder is not finished.
#[test]
fn breaker_a_folder_on_another_branch_at_the_same_commit_stays() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    let listed = tip(&landed);
    git(&landed, &["switch", "-q", "-c", "next"]);
    assert_eq!(core.proofs(), Proofs::new());
    core.refused(&landed, &listed, "nothing was removed");
}

/// Breaker: Undo made the folder again, so its log has no own commit, but the old tip is accepted.
#[test]
fn breaker_a_restored_folder_is_not_removed_with_the_old_tip() {
    let core = Core::on_github();
    let undone = core.work("undone");
    core.land("undone", false);
    let listed = tip(&undone);
    let gone = core.remove(&undone, &listed);
    assert!(gone["Ok"].is_object() && !undone.exists(), "{gone}");
    core.wt("restore", json!({"path": undone, "branch": "undone"}));
    assert_eq!(core.proofs(), Proofs::new());
    core.refused(&undone, &listed, "nothing was removed");
}

/// Breaker: a rebase that leaves the only own commit out (`--skip`, a dropped line, `--onto`) puts the branch on the
/// default branch. The own commit never landed, so this is not merged work.
#[test]
fn breaker_a_rebase_that_drops_the_own_commit_is_not_merged() {
    let core = Core::on_github();
    let real = core.work("real");
    let dropped = core.work("dropped");
    core.land("real", false);
    git(&dropped, &["rebase", "-q", "--onto", ORIGIN_MAIN, "HEAD"]);
    assert_eq!(tip(&dropped), git(&core.repo, &["rev-parse", ORIGIN_MAIN]));
    assert_eq!(core.proofs(), proved(&[(&real, None)]));
}

/// Breaker: with a tip, only the core's own proof excuses commits, never a confirm in the same request.
#[test]
fn breaker_a_confirm_beside_the_tip_is_no_proof() {
    let core = Core::on_github();
    let open = core.work("open");
    let kept = core.remove(&open, &tip(&open));
    assert_eq!(kept["Ok"]["loss"]["unpushed_total"], 1, "{kept}");
    let request = json!({"op":"worktree","operation":"remove","project":null,"path":open,"branch":null,"base":"HEAD","label":"","confirm":kept["Ok"]["loss"]});
    let v = core.frame(json!({"request": request, "expected_tip": tip(&open)}));
    assert!(open.exists(), "removed without a proof: {v}");
}

/// Breaker: with this git setting `git status` names no new file, so the list, the loss and git's own remove miss it.
#[test]
fn breaker_new_files_that_git_status_hides_keep_the_folder() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    git(&core.repo, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(landed.join("notes.txt"), "never committed").unwrap();
    let v = core.remove(&landed, &tip(&landed));
    assert!(landed.join("notes.txt").exists(), "the file is gone: {v}");
}

/// Without a tip the question names the commit that only the folder's own log has, before the cleanup script; the user's
/// yes to exactly that removes it. A folder without a log of its own has nothing to name.
#[test]
fn a_commit_on_no_branch_goes_only_after_a_question_that_names_it() {
    let core = Core::on_github();
    let [stray, bare] = ["stray", "bare"].map(|branch| core.work(branch));
    core.land("stray", false);
    core.land("bare", false);
    git(&stray, &["switch", "-q", "--detach"]);
    commit(&stray, "only-here.txt", "on no branch");
    git(&stray, &["switch", "-q", "stray"]);
    fs::write(stray.join("wip.txt"), "x").unwrap();
    core.cleanup("touch ../cleaned");
    let cleaned = stray.with_file_name("cleaned");
    let asked = core.ask(&stray, &Value::Null);
    let loss = &asked["Ok"]["loss"];
    assert_eq!(loss["uncommitted_total"], 1, "{asked}");
    assert_eq!(loss["unpushed_total"], 1, "{asked}");
    assert!(loss["kept_on"].is_null(), "{asked}");
    let named = loss["unpushed"][0].as_str().unwrap();
    assert!(named.ends_with(" on no branch"), "{asked}");
    assert!(stray.exists() && !cleaned.exists());
    let done = core.ask(&stray, loss);
    assert!(done["Ok"].is_object() && !stray.exists(), "{done}");
    fs::remove_file(own_log(&bare)).unwrap();
    // Without its own log git shows the branch's: that is no proof for the folder.
    assert_eq!(core.proofs(), Proofs::new());
    let done = core.ask(&bare, &Value::Null);
    assert!(done["Ok"].is_object() && !bare.exists(), "{done}");
}

/// A log over git's 65,536 bytes of output is read whole. One that nobody can read whole is a refusal with that reason,
/// never "nothing is lost" and never "a commit on no branch".
#[test]
fn a_long_or_unreadable_log_never_loses_a_commit() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    lose(&stray, "stray");
    let file = own_log(&stray);
    let real = fs::read_to_string(&file).unwrap();
    let at = tip(&stray);
    let more = |lines: usize| {
        let line = format!("{at} {at} Fixture <f@example.invalid> 1700000000 +0000\tcheckout: x\n");
        real.clone() + &line.repeat(lines)
    };
    core.cleanup("touch ../cleaned");
    fs::write(&file, more(1900)).unwrap();
    let asked = core.ask(&stray, &Value::Null);
    assert_eq!(asked["Ok"]["loss"]["unpushed_total"], 1, "{asked}");
    let unread = |what: &str| {
        for v in [core.ask(&stray, &Value::Null), core.remove(&stray, &at)] {
            let error = v["Err"].as_str().unwrap_or_default();
            assert!(error.contains("cannot be read whole"), "{what}: {v}");
            assert!(!error.contains("no branch"), "{what}: {v}");
        }
        assert_eq!(core.proofs(), Proofs::new(), "{what}");
    };
    fs::write(&file, more(12_000)).unwrap();
    unread("over a megabyte");
    fs::write(&file, real.clone() + "cut in the middle").unwrap();
    unread("a line that is no entry");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    unread("no file");
    assert!(stray.exists() && !stray.with_file_name("cleaned").exists());
}

/// Only the file of the folder's own log proves it, never git's word about a log. Here git says yes, gives the branch's
/// log and says yes again: the log went away for the read and came back with a commit on no branch.
#[test]
fn gits_word_about_a_log_proves_no_folder() {
    let core = Core::on_github();
    let [stray, landed] = ["stray", "landed"].map(|branch| core.work(branch));
    core.land("stray", false);
    core.land("landed", false);
    assert_eq!(core.proofs(), proved(&[(&stray, None), (&landed, None)]));
    lose(&stray, "stray");
    fs::remove_file(own_log(&stray)).unwrap();
    let the_branchs = format!(
        "case \"$*\" in *' show '*) /usr/bin/git -C '{}' reflog show --format='%H %gs' refs/heads/stray ;; esac; exit 0",
        stray.display(),
    );
    core.git_for_logs("", &the_branchs);
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    core.cleanup("touch ../cleaned");
    core.refused(&stray, &tip(&stray), "nothing was removed");
    assert!(!stray.with_file_name("cleaned").exists());
}

/// Without the folder's own log git answers with the branch's, also when the log goes away between two questions.
#[test]
fn a_log_that_goes_away_between_two_questions_hides_no_commit() {
    let core = Core::on_github();
    let gone = core.work("gone");
    core.land("gone", false);
    lose(&gone, "gone");
    let (log, kept) = (own_log(&gone), core.home.join("kept-log"));
    // The file is away until the first question, there for it, and away again before the second.
    let one_question = format!(
        "if mv '{kept}' '{log}' 2>/dev/null; then /usr/bin/git \"$@\"; code=$?; rm '{log}'; exit $code; fi",
        kept = kept.display(),
        log = log.display(),
    );
    core.git_for_logs("", &one_question);
    fs::rename(&log, &kept).unwrap();
    let asked = core.ask(&gone, &Value::Null);
    let error = asked["Err"].as_str().unwrap_or_default();
    assert!(error.contains("cannot be read whole"), "{asked}");
    assert!(gone.exists() && !kept.exists() && !log.exists());
}

/// The opposite: git gave the branch's log, then the folder gets its own, with a commit on no branch.
#[test]
fn a_log_that_comes_after_the_read_hides_no_commit() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    lose(&stray, "stray");
    let (log, kept) = (own_log(&stray), core.home.join("kept-log"));
    let then_it_comes = format!(
        "/usr/bin/git \"$@\"; code=$?; mv '{}' '{}' 2>/dev/null; exit $code",
        kept.display(),
        log.display(),
    );
    core.git_for_logs("show", &then_it_comes);
    fs::rename(&log, &kept).unwrap();
    let asked = core.ask(&stray, &Value::Null);
    let error = asked["Err"].as_str().unwrap_or_default();
    assert!(error.contains("cannot be read whole"), "{asked}");
    // The log is there now, so the next question names the commit.
    let asked = core.ask(&stray, &Value::Null);
    assert_eq!(asked["Ok"]["loss"]["unpushed_total"], 1, "{asked}");
    assert!(stray.exists());
}

/// Only git's plain no (exit 1) says that there is no log. Any other end is no answer, so nothing is called safe.
#[test]
fn a_git_that_ends_without_an_answer_keeps_the_folder() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    lose(&stray, "stray");
    fs::remove_file(own_log(&stray)).unwrap();
    for end in ["exit 3", "kill -9 $$"] {
        core.git_for_logs("exists", end);
        for v in [
            core.ask(&stray, &Value::Null),
            core.remove(&stray, &tip(&stray)),
        ] {
            let error = v["Err"].as_str().unwrap_or_default();
            assert!(error.contains("cannot be read whole"), "{end}: {v}");
        }
        assert!(stray.exists(), "{end}");
        assert_eq!(core.proofs(), Proofs::new(), "{end}");
    }
}

/// With `all` a confirmation names each new file, so it never covers one that came later in the same new folder.
#[test]
fn a_finer_list_of_new_files_stays_finer() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    git(&core.repo, &["config", "status.showUntrackedFiles", "all"]);
    fs::create_dir(landed.join("notes")).unwrap();
    fs::write(landed.join("notes/a"), "a").unwrap();
    let first = core.ask(&landed, &Value::Null)["Ok"]["loss"].take();
    assert_eq!(first["uncommitted"], json!(["?? notes/a"]));
    fs::write(landed.join("notes/b"), "b").unwrap();
    let again = core.ask(&landed, &first);
    assert_eq!(again["Ok"]["loss"]["uncommitted_total"], 2, "{again}");
    assert!(landed.join("notes/b").exists());
}

/// A branch can be named like the end of a rebase's line; only the line of a pick itself is an own commit.
#[test]
fn a_branch_named_like_a_pick_is_no_own_commit() {
    let core = Core::on_github();
    let real = core.work("real");
    let [merged, pulled] = ["merged", "pulled"].map(|branch| core.create(branch, "HEAD"));
    let rebased = core.work("rebased");
    core.land("real", false);
    for name in ["next(pick)", "(pick)"] {
        git(&core.repo, &["branch", name, "real"]);
    }
    git(&merged, &["merge", "-q", "--ff-only", "next(pick)"]);
    git(&pulled, &["pull", "-q", "--ff-only", ".", "(pick)"]);
    assert_eq!([tip(&merged), tip(&pulled)], [tip(&real), tip(&real)]);
    // A commit that a pull put on top of others is still this folder's own.
    git(&rebased, &["pull", "-q", "--rebase", ".", "real"]);
    core.merge("rebased", false);
    let both = proved(&[(&real, None), (&rebased, None)]);
    assert_eq!(core.proofs(), both);
}

/// The folder leaves its branch after the first check, while the core looks for the proof: the script does not start.
#[test]
fn a_move_before_the_cleanup_script_stops_it() {
    let core = Core::on_github();
    let landed = core.work("landed");
    core.land("landed", false);
    core.cleanup("touch ../cleaned");
    let (shim, flag) = (core.home.join("bin/git"), core.home.join("move"));
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n  *'remote -v'*) if /bin/rm '{}' 2>/dev/null; then /usr/bin/git -C '{}' switch -q --detach; fi ;;\nesac\nexec /usr/bin/git \"$@\"\n",
        flag.display(),
        landed.display(),
    );
    fs::write(&shim, script).unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(core.proofs(), proved(&[(&landed, None)]));
    fs::write(&flag, "").unwrap();
    core.refused(&landed, &tip(&landed), "nothing was removed");
    assert!(!flag.exists(), "the folder did not move");
    assert!(!landed.with_file_name("cleaned").exists());
}

/// The question names every lost commit, up to 200. With one more nothing removes the folder, also no confirmation, until
/// a branch keeps some; then an old yes to other commits does not count.
#[test]
fn more_lost_commits_than_can_be_shown_are_a_refusal() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    core.cleanup("touch ../cleaned");
    let base = tip(&stray);
    let mut stream = String::new();
    for n in 0..200 {
        let words = format!("lost {n}");
        let from = if n == 0 {
            base.clone()
        } else {
            format!(":{n}")
        };
        let mark = n + 1;
        let ts = 1_700_000_000 + n;
        use std::fmt::Write;
        writeln!(
            stream,
            "commit refs/tmp/chain\nmark :{mark}\ncommitter Fixture <f@example.invalid> {ts} +0000\ndata {}\n{words}\nfrom {from}\n",
            words.len()
        )
        .unwrap();
    }
    let mut child = home::git_env::scrubbed("git")
        .arg("-C")
        .arg(&stray)
        .args(["fast-import", "--quiet"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success(), "git fast-import failed");
    git(&stray, &["checkout", "-q", "--detach", "refs/tmp/chain"]);
    git(&stray, &["update-ref", "-d", "refs/tmp/chain"]);
    let oldest = git(&stray, &["rev-parse", "HEAD~199"]);
    git(&stray, &["switch", "-q", "stray"]);
    let all_named = |v: &Value| {
        assert_eq!(v["Ok"]["loss"]["unpushed_total"], 200, "{v}");
        let shown = v["Ok"]["loss"]["unpushed"].as_array().unwrap().len();
        assert_eq!(shown, 200);
        v["Ok"]["loss"].clone()
    };
    let first = all_named(&core.ask(&stray, &Value::Null));
    lose(&stray, "stray");
    for confirm in [&Value::Null, &first] {
        let v = core.ask(&stray, confirm);
        let error = v["Err"].as_str().unwrap_or_default();
        assert!(error.contains("too many to show"), "{v}");
    }
    core.refused(&stray, &tip(&stray), "too many to show");
    git(&stray, &["branch", "kept", &oldest]);
    let second = all_named(&core.ask(&stray, &first));
    assert!(first != second && stray.exists());
    assert!(!stray.with_file_name("cleaned").exists());
    let done = core.ask(&stray, &second);
    assert!(done["Ok"].is_object() && !stray.exists(), "{done}");
}

/// Lost commits whose list is over git's 65,536 bytes of output are a refusal, never a shorter list.
#[test]
fn a_list_of_lost_commits_that_is_too_long_is_a_refusal() {
    let core = Core::on_github();
    let stray = core.work("stray");
    core.land("stray", false);
    git(&stray, &["switch", "-q", "--detach"]);
    let words = "x".repeat(70_000);
    git(&stray, &["commit", "-q", "--allow-empty", "-m", &words]);
    git(&stray, &["switch", "-q", "stray"]);
    let v = core.ask(&stray, &Value::Null);
    let error = v["Err"].as_str().unwrap_or_default();
    assert!(error.contains("cannot be read whole"), "{error}");
    assert!(stray.exists());
}
