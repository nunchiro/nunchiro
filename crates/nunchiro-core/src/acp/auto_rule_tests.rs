use super::*;
use serde_json::json;
use std::fs;

impl crate::acp::Acp {
    pub(crate) fn check_three_auto_cards(&self, asks: bool) {
        assert_eq!(self.client.gate.auto.load(Acquire), asks);
        for cmd in ["git push", "rm -rf .git", "echo hello > ../outside"] {
            let ask = json!({"toolCall":{"rawInput":{"command":cmd}}});
            let term = json!({"command":"sh","args":["-c",cmd]});
            let hit = self.auto_hit("session/request_permission", &ask, Some("execute"));
            assert_eq!(hit.is_some(), asks, "{cmd}");
            let hit = self.auto_hit("terminal/create", &term, None);
            assert_eq!(hit.is_some(), asks, "{cmd}");
        }
    }
}

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Folder {
    /// A project with `src`, `node_modules` and `out`, a link to the folder beside it.
    fn new(tag: &str) -> Self {
        let name = format!("nunchiro-auto-rule-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().canonicalize().unwrap().join(name);
        let _ = fs::remove_dir_all(&dir);
        for part in [
            "project/src",
            "project/node_modules",
            "project/.git",
            "beside",
        ] {
            fs::create_dir_all(dir.join(part)).unwrap();
        }
        std::os::unix::fs::symlink(dir.join("beside"), dir.join("project/out")).unwrap();
        Self(dir)
    }
    fn root(&self) -> PathBuf {
        self.0.join("project")
    }
    fn asks(&self, call: Value) -> Option<String> {
        let kind = call["kind"].as_str().map(String::from);
        request(&call, kind.as_deref(), &self.root())
    }
    fn runs(&self, command: &str) -> Option<String> {
        self.asks(json!({"title": "Shell", "kind": "execute", "rawInput": {"command": command}}))
    }
}

#[test]
fn ordinary_commands_need_no_card() {
    let f = Folder::new("plain");
    for command in [
        "npm install && echo \"exit: $?\"",
        "npm run build 2>&1 | tail -20",
        "cargo test --workspace -- --nocapture",
        "cargo install --path . --locked",
        "git status --short && git diff --stat",
        "git add -A && git commit -m 'fix: remove the old rm call'",
        "git commit -m 'git push comes later'",
        "git stash push -m wip",
        "git log --oneline -5 > /dev/null 2>&1",
        "git fetch origin && git rebase origin/main",
        "git -C /tmp status",
        "rm -rf node_modules",
        "rm -f src/old.rs src/older.rs",
        "mkdir -p target/tmp && touch target/tmp/a",
        "cd src && mkdir -p deep && touch deep/b.rs",
        "cp /etc/hosts src/hosts",
        "cp -r src target/copy",
        "mv src/a.rs src/b.rs",
        "mv src/deep/a.rs .",
        "ln -s ../src target/link",
        "find . -name '*.ts' -not -path './node_modules/*'",
        "find . -name '*.ts' -exec grep -l foo {} \\;",
        "echo hello > notes.txt",
        "echo \"$(date)\" >> src/log.txt",
        "for f in a b; do cat \"$f\"; done",
        "grep -rn 'rm -rf' src",
        "ls | xargs -n 1 wc -l",
        "timeout 60 npm run dev > dev.log 2>&1 &",
        "env NODE_ENV=test node index.js",
        "sh -c 'cd src && ls'",
        "ls 2>/dev/null; true",
        "git rm --cached src/a.rs",
        "git clean -n",
        "command -v rsync",
        "command -v rm /tmp/x",
        "command -pV git push",
        "command -v git && echo \"$?\"",
        "git",
        "timeout 60 echo rm /tmp/x",
        "env FOO=1 cargo test -- rm /tmp/x",
        "nice -n 5 cargo build",
        "sudo -u me ls /tmp",
        "git --version",
        "git --no-pager log -3",
        "git -c core.pager=cat stash list",
        "git worktree add wt -b feat",
        "git worktree list",
        "git clone https://example.invalid/a.git",
    ] {
        assert_eq!(f.runs(command), None, "{command}");
    }
}

#[test]
fn each_act_of_the_table_needs_a_card() {
    let f = Folder::new("acts");
    for command in [
        "git push",
        "git --namespace foo push",
        "git --exec-path /x push",
        "git --config-env A=B push",
        "git --not-known x push",
        "git not-known",
        "git \"$ACT\"",
        "git -C/tmp commit -m x",
        "git worktree add ../outside -b feat",
        "git worktree move wt ../outside",
        "git clone . /tmp/outside",
        "nice -n 5 git push",
        "timeout -s KILL 60 git push",
        "timeout --signal KILL 60 git push",
        "xargs -n 1 git push",
        "sudo --user me -- git push",
        "env -S 'git push'",
        "env -S 'ls -l'",
        "env -iS 'git push'",
        "env -u A -S 'git push'",
        "env --split-string='git push'",
        "env --split-string 'git push'",
        "command git push",
        "ls | xargs git",
        "git `echo push`",
        "git subtree add --prefix a origin b",
        "env -C /tmp rm a",
        "git -C src push origin main",
        "git -c user.name=x push",
        "git send-pack origin",
        "git subtree push --prefix a origin b",
        "git lfs push origin main",
        "/usr/bin/git push",
        "sudo git push",
        "sudo -u me git push",
        "env -u A B=1 git push",
        "echo origin | xargs git push",
        "sh -c 'git push'",
        "bash -lc \"cd src && git push\"",
        "eval git push",
        "cargo test && git push",
        "if true; then git push; fi",
        "echo \"$(git push)\"",
        "git \\\n push",
        "g=1; git p\"us\"h \"$g\"",
        "rm -rf /tmp/x",
        "rm -rf .",
        "rm -rf *",
        "rm -rf \"$DIR\"",
        "rm -rf ~/x",
        "rm -rf ../beside",
        "rm -rf .git",
        "rm .gemini/settings.json",
        "rm out/a",
        "cd nowhere; rm -rf ../x",
        "cd .. && rm -rf beside",
        "cd - && rm a",
        "ls | xargs rm",
        "xargs -I{} rm {}",
        "rmdir /tmp/x",
        "unlink /tmp/x",
        "shred -n 3 /tmp/x",
        "trash /tmp/x",
        "find . -delete",
        "find . -name a -exec rm {} \\;",
        "find /tmp -exec sh -c 'rm $1' {} \\;",
        "git clean -fd",
        "git rm /tmp/x",
        "git worktree remove ../beside",
        "git -C ../beside commit -m x",
        "GIT_DIR=/tmp/x git commit -m x",
        "git --work-tree=/tmp checkout .",
        "echo a > /tmp/x",
        "echo \"$A\" >> /tmp/x",
        "echo a > ../x",
        "echo a > \"$HOME/x\"",
        "echo a > 'my dir/../../x'",
        "cat <<'EOF' > /tmp/x\na\nEOF",
        "cd /tmp && echo \"$A\" > x",
        "echo a &> /tmp/x",
        "echo a | tee /tmp/x",
        "cp src/a /tmp",
        "cp src/a out/a",
        "cp -t /tmp src/a",
        "cp -rt/tmp src/a",
        "cp --target-directory=/tmp src/a",
        "cp src/a /tmp -S .bak",
        "mv /etc/hosts src",
        "mv src/a ../a",
        "mv .git src/x",
        "ln -s src /tmp/x",
        "install -d /tmp/x src/y",
        "install -m 755 src/a /tmp/x",
        "mkdir /tmp/x",
        "touch ../x",
        "rsync -a src/ /tmp/x",
        "rsync -a src/ host:/x",
        "rsync -a --delete src/ target/",
    ] {
        assert!(f.runs(command).is_some(), "{command}");
        let terminal = json!({"command": "/bin/bash", "args": ["-c", command]});
        assert!(super::terminal(&terminal, &f.root()).is_some(), "{command}");
    }
}

/// Named limits: a line that cannot be read exactly asks too often, never too seldom.
#[test]
fn an_unreadable_line_with_a_word_of_the_table_asks() {
    let f = Folder::new("rough");
    for command in [
        "mkdir -p src/x && echo \"$?\"",
        "echo \"$A\" && git commit -m \"x; rm y\"",
        "cat <<'EOF' > a.md\nrm is a word here\nEOF",
    ] {
        assert!(f.runs(command).is_some(), "{command}");
    }
}

#[test]
fn a_literal_edit_with_brackets_stays_inside_the_project() {
    let f = Folder::new("brackets");
    let edit = |path: &str| json!({"kind": "edit", "rawInput": {"file_path": path}});
    assert!(f.asks(edit("src/routes/[slug]/page.tsx")).is_none());
    assert!(f.asks(edit("out/[slug]/page.tsx")).is_some());
    assert!(f.runs("rm src/[ab]").is_some());
}

#[test]
fn every_part_of_a_request_is_read() {
    let f = Folder::new("parts");
    let edit =
        |path: &str| json!({"title": "Edit", "kind": "edit", "rawInput": {"file_path": path}});
    let listed = |raw: Value| json!({"title": "Shell", "kind": "execute", "rawInput": raw});
    let diff = |path: &str| json!([{"type": "diff", "path": path, "newText": "a"}]);
    for (call, asks) in [
        (json!({"title": "git push"}), true),
        (json!({"title": "git push", "kind": "execute"}), true),
        (json!({"title": "git push", "kind": "read"}), false),
        // No readable command: the title says nothing about what runs.
        (
            json!({"title": "Run shell command", "kind": "execute"}),
            true,
        ),
        (json!({"title": "", "kind": "execute"}), true),
        (json!({"title": "Run shell command"}), true),
        (json!({"title": "Tool", "kind": "other"}), false),
        // A list stays a list.
        (
            listed(json!({"command": "sh", "args": ["-c", "git push"]})),
            true,
        ),
        (
            listed(json!({"command": "bash", "args": ["-c", "rm -rf /tmp/x"]})),
            true,
        ),
        (
            listed(json!({"command": ["bash", "-lc", "git push"]})),
            true,
        ),
        (listed(json!({"argv": ["rm", "-rf", "/tmp/x"]})), true),
        (
            listed(json!({"command": "git push", "args": ["origin"]})),
            true,
        ),
        (
            listed(json!({"command": "cd /tmp && rm", "args": ["a"]})),
            true,
        ),
        (
            listed(json!({"script": "bash", "args": ["-c", "git push"]})),
            true,
        ),
        (
            listed(json!({"command": "git", "args": ["commit", "-m", "x; git push"]})),
            false,
        ),
        (
            listed(json!({"command": "sh", "args": ["-c", "cargo test"]})),
            false,
        ),
        (listed(json!({"command": "ls", "args": []})), false),
        (
            json!({"title": "git push", "kind": "execute", "rawInput": {"command": "ls"}}),
            false,
        ),
        (edit("src/a.rs"), false),
        (edit("/tmp/a.rs"), true),
        (edit("out/a.rs"), true),
        (json!({"title": "Edit", "kind": "edit"}), true),
        (
            json!({"title": "Edit", "kind": "edit", "content": diff("src/a")}),
            false,
        ),
        (
            json!({"title": "Edit", "kind": "edit", "content": diff("/tmp/a")}),
            true,
        ),
        (
            json!({"title": "Run", "kind": "execute", "content": diff("/tmp/a")}),
            true,
        ),
        (
            json!({"title": "Edit", "kind": "edit", "locations": [{"path": "/tmp/a"}]}),
            true,
        ),
        (
            json!({"title": "Read", "kind": "read", "rawInput": {"path": "/tmp/a"}}),
            false,
        ),
        (
            json!({"title": "Tool", "rawInput": {"path": "/tmp/a"}}),
            true,
        ),
        (
            json!({"title": "Tool", "rawInput": {"edits": [{"new_path": "/tmp/a"}]}}),
            true,
        ),
        (
            json!({"title": "Delete", "kind": "delete", "rawInput": {"path": "src/a"}}),
            false,
        ),
        (
            json!({"title": "Delete", "kind": "delete", "rawInput": {"path": ".git/x"}}),
            true,
        ),
        (
            json!({"title": "Move", "kind": "move", "rawInput": {"source": "src/a", "destination": "/tmp/a"}}),
            true,
        ),
        (
            json!({"title": "Run", "kind": "execute", "rawInput": {"command": "rm a", "Cwd": "/tmp"}}),
            true,
        ),
        (
            json!({"title": "Run", "kind": "execute", "rawInput": {"command": "rm a", "Cwd": "src"}}),
            false,
        ),
    ] {
        assert_eq!(f.asks(call.clone()).is_some(), asks, "{call}");
    }
    let late = json!({"title": "Edit"});
    assert!(request(&late, Some("edit"), &f.root()).is_some());
}

#[test]
fn a_terminal_is_read_with_its_folder_and_variables() {
    let f = Folder::new("terminal");
    let run = |v: Value| terminal(&v, &f.root()).is_some();
    assert!(!run(
        json!({"command": "rm", "args": ["-rf", "node_modules"]})
    ));
    assert!(!run(
        json!({"command": "git", "args": ["commit", "-m", "git push"]})
    ));
    assert!(run(json!({"command": "rm", "args": ["a"], "cwd": "/tmp"})));
    assert!(run(json!({"command": "git", "args": ["push"]})));
    let set = json!([{"name": "GIT_DIR", "value": "/tmp/x"}]);
    assert!(run(
        json!({"command": "git", "args": ["commit"], "env": set})
    ));
}

#[test]
fn the_card_names_what_decided() {
    let f = Folder::new("card");
    let hit = f.runs("cd src && rm ../../beside/a").unwrap();
    assert!(hit.ends_with("/beside/a"), "{hit}");
    assert_eq!(
        shown("Allow: git push".into(), Some("git push")),
        "Allow: git push"
    );
    assert_eq!(
        shown("Allow: Shell".into(), Some("/tmp/a")),
        "Allow: Shell — /tmp/a"
    );
}

/// The folder of a whole home is no project: nothing in it is inside.
#[test]
fn a_broad_folder_holds_nothing() {
    let call = json!({"title": "Shell", "kind": "execute", "rawInput": {"command": "touch a"}});
    assert!(request(&call, Some("execute"), Path::new("/")).is_some());
}
