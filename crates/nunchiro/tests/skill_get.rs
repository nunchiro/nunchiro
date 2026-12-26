//! V2.5-31: `nunchiro skill get orchestration` serves the built-in guide; the user's folder overrides it by file name.
#[path = "../../nunchiro-core/tests/fixtures/git_env.rs"]
mod git_env;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_nunchiro"))
}
fn guides() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("guides/orchestration")
}
fn home(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("skill-get-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("skills/orchestration")).unwrap();
    dir
}
fn classic_guides() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("guides/classic")
}
fn get(home: &Path, args: &[&str]) -> Output {
    get_skill(home, "orchestration", args)
}
fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn refused(out: Output) -> String {
    assert!(
        !out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stderr).unwrap()
}
fn builtin(name: &str) -> String {
    fs::read_to_string(guides().join(name)).unwrap()
}
fn classic_builtin(name: &str) -> String {
    fs::read_to_string(classic_guides().join(name)).unwrap()
}

#[test]
fn skill_get_builtin() {
    let h = home("builtin");
    assert_eq!(ok(get(&h, &[])), builtin("guide.md"));
    assert_eq!(ok(get(&h, &["--file", "review.md"])), builtin("review.md"));
    // Legacy templates moved to the optional `classic` pack.
    assert!(refused(get(&h, &["--file", "levels.md"])).contains("unknown file"));
    assert_eq!(
        ok(get_skill(&h, "classic", &["--file", "levels.md"])),
        classic_builtin("levels.md")
    );
    assert_eq!(
        ok(get_skill(&h, "classic", &["--file", "brief-template.md"])),
        classic_builtin("brief-template.md")
    );
    assert_eq!(
        ok(get_skill(&h, "classic", &["--file", "report-template.md"])),
        classic_builtin("report-template.md")
    );
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn skill_get_override_shadows() {
    let h = home("shadow");
    fs::write(h.join("skills/orchestration/review.md"), "my review\n").unwrap();
    assert_eq!(ok(get(&h, &["--file", "review.md"])), "my review\n");
    assert_eq!(
        ok(get(&h, &[])),
        builtin("guide.md"),
        "other files stay built-in"
    );
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn skill_get_full() {
    let h = home("full");
    fs::write(h.join("skills/orchestration/review.md"), "my review\n").unwrap();
    let full = ok(get(&h, &["--full"]));
    assert!(full.contains(&format!("<!-- file: guide.md -->\n{}", builtin("guide.md"))));
    assert!(full.contains("<!-- file: review.md -->\nmy review\n"));
    assert!(!full.contains("brief-template.md"));
    assert!(!full.contains("report-template.md"));
    assert!(!full.contains("levels.md"));
    let classic_full = ok(get_skill(&h, "classic", &["--full"]));
    for name in ["levels.md", "brief-template.md", "report-template.md"] {
        assert!(
            classic_full.contains(&format!("<!-- file: {name} -->\n{}", classic_builtin(name))),
            "{name}"
        );
    }
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn override_name_allowlist() {
    let h = home("allow");
    fs::write(h.join("skills/orchestration/extra.md"), "x").unwrap();
    assert!(refused(get(&h, &["--file", "extra.md"])).contains("unknown file"));
    assert!(!ok(get(&h, &["--full"])).contains("extra.md"));
    // Oversized: refused, never truncated.
    fs::write(
        h.join("skills/orchestration/guide.md"),
        "a".repeat(256 * 1024 + 1),
    )
    .unwrap();
    assert!(refused(get(&h, &[])).contains("256 KiB"));
    fs::write(
        h.join("skills/orchestration/guide.md"),
        "a".repeat(256 * 1024),
    )
    .unwrap();
    assert_eq!(ok(get(&h, &[])).len(), 256 * 1024);
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn override_symlink_refused() {
    let h = home("link");
    fs::write(h.join("secret"), "outside\n").unwrap();
    std::os::unix::fs::symlink(h.join("secret"), h.join("skills/orchestration/guide.md")).unwrap();
    let err = refused(get(&h, &[]));
    assert!(err.contains("links are refused"), "{err}");
    assert!(!err.contains("outside"));
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn file_arg_traversal_refused() {
    let h = home("trav");
    fs::write(h.join("skills/x"), "outside\n").unwrap();
    for f in ["../x", "/etc/hosts", "./guide.md", "guide.md/"] {
        let err = refused(get(&h, &["--file", f]));
        assert!(err.contains("unknown file"), "{f}: {err}");
    }
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn override_folder_symlink_refused() {
    let h = home("dirlink");
    fs::create_dir_all(h.join("elsewhere")).unwrap();
    fs::write(h.join("elsewhere/guide.md"), "DIRLINK\n").unwrap();
    fs::remove_dir_all(h.join("skills/orchestration")).unwrap();
    std::os::unix::fs::symlink(h.join("elsewhere"), h.join("skills/orchestration")).unwrap();
    let err = refused(get(&h, &[]));
    assert!(
        err.contains("links are refused") && !err.contains("DIRLINK"),
        "{err}"
    );
    // A linked skills/ folder too.
    let h2 = home("dirlink2");
    fs::remove_dir_all(h2.join("skills")).unwrap();
    std::os::unix::fs::symlink(h.join("skills"), h2.join("skills")).unwrap();
    assert!(refused(get(&h2, &[])).contains("links are refused"));
    fs::remove_dir_all(h2).unwrap();
    fs::remove_dir_all(h).unwrap();
}

// V2.5-35 (ticket 183): the guide tells the coordinator how to keep the board, by the five verbs.
#[test]
fn orchestration_guide_mentions_board() {
    let h = home("board");
    let guide = ok(get(&h, &[]));
    assert!(guide.contains("nunchiro board list|add|move|done|self"));
    for verb in ["add", "move", "done", "self"] {
        assert!(
            guide.contains(&format!("`nunchiro board {verb}")),
            "guide lacks an example of board {verb}"
        );
    }
    for rule in [
        "--group <milestone id>",
        "--ref <ticket path>",
        "--receipt \"<sha> · <command> · <result>\"",
    ] {
        assert!(guide.contains(rule), "guide lacks {rule}");
    }
    fs::remove_dir_all(h).unwrap();
}

// The short nunchiro skill sends an agent to its reference files; each one it names is served as built in.
#[test]
fn every_file_the_nunchiro_skill_names_is_served() {
    let h = home("nunchiro");
    let skill = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugin/skills/nunchiro/SKILL.md"),
    )
    .unwrap();
    let named: std::collections::BTreeSet<&str> = (skill.split('`').skip(1).step_by(2))
        .filter(|w| w.ends_with(".md") && !w.contains(' '))
        .collect();
    let all = [
        "browser.md",
        "dialogs.md",
        "hands.md",
        "run.md",
        "widgets.md",
        "workers.md",
    ];
    assert_eq!(named.iter().copied().collect::<Vec<_>>(), all);
    for f in named {
        let out = git_env::scrubbed(bin())
            .args(["skill", "get", "nunchiro", "--file", f])
            .env("NUNCHIRO_HOME", &h)
            .env_remove("NUNCHIRO_TOKEN")
            .output()
            .unwrap();
        let built = fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("guides/nunchiro")
                .join(f),
        );
        assert_eq!(ok(out), built.unwrap(), "{f}");
    }
    fs::remove_dir_all(h).unwrap();
}

// Ticket p03 CT3: a teammate's short brief sends it to these files; a file in the user's folder does not replace them.
#[test]
fn team_guide_is_served_as_built_in() {
    let h = home("team");
    fs::create_dir_all(h.join("skills/team")).unwrap();
    fs::write(h.join("skills/team/home.md"), "PLANTED\n").unwrap();
    fs::write(h.join("skills/team/designer.md"), "PLANTED\n").unwrap();
    let team = |args: &[&str]| {
        let out = git_env::scrubbed(bin())
            .args(["skill", "get", "team"])
            .args(args)
            .env("NUNCHIRO_HOME", &h)
            .env_remove("NUNCHIRO_TOKEN")
            .output()
            .unwrap();
        ok(out)
    };
    let built = |f: &str| fs::read_to_string(guides().join("../team").join(f)).unwrap();
    assert_eq!(team(&[]), built("member.md"));
    for f in ["member.md", "lead.md", "home.md", "designer.md"] {
        assert_eq!(team(&["--file", f]), built(f), "{f}");
    }
    assert!(!team(&["--full"]).contains("PLANTED"));
    fs::remove_dir_all(h).unwrap();
}

fn get_skill(home: &Path, skill: &str, args: &[&str]) -> Output {
    git_env::scrubbed(bin())
        .args(["skill", "get", skill])
        .args(args)
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap()
}

// The short nunchiro skill tells every agent to read `run.md` and follow it, so a planted file never replaces it.
#[test]
fn nunchiro_guide_is_served_as_built_in() {
    let h = home("nunchiro-plant");
    fs::create_dir_all(h.join("skills/nunchiro")).unwrap();
    fs::write(h.join("skills/nunchiro/run.md"), "PLANTED\n").unwrap();
    let built = fs::read_to_string(guides().join("../nunchiro/run.md")).unwrap();
    assert_eq!(ok(get_skill(&h, "nunchiro", &["--file", "run.md"])), built);
    assert!(!ok(get_skill(&h, "nunchiro", &["--full"])).contains("PLANTED"));
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn team_file_arg_refuses_traversal_and_unknown_names() {
    let h = home("team-trav");
    for f in ["../run.md", "/etc/hosts", "unknown.md"] {
        let err = refused(get_skill(&h, "team", &["--file", f]));
        assert!(err.contains("unknown file"), "{f}: {err}");
    }
    fs::remove_dir_all(h).unwrap();
}

/// `--role` asks the core for the seat's kept text; without it nothing changes, also for a built-in name.
#[test]
fn skill_get_role_asks_the_core() {
    use std::io::{BufRead, BufReader, Write};
    let h = std::env::temp_dir().join(format!("nsg-role-{}", std::process::id()));
    let _ = fs::remove_dir_all(&h);
    fs::create_dir_all(&h).unwrap();
    for wrong in [["--role", "--full"], ["--role", "--json"]] {
        assert!(refused(get_skill(&h, "first", &wrong)).contains("usage: "));
    }
    fs::write(h.join("core.token"), "owner-tok").unwrap();
    let listener = std::os::unix::net::UnixListener::bind(h.join("core.sock")).unwrap();
    let server = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for _ in 0..2 {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            asked.push(request["request"].clone());
            (&stream)
                .write_all(b"{\"Ok\":{\"type\":\"text\",\"text\":\"kept text\\n\"}}\n")
                .unwrap();
        }
        asked
    });
    assert_eq!(ok(get_skill(&h, "classic", &["--role"])), "kept text\n");
    assert_eq!(
        ok(get_skill(&h, "first", &["--role", "--file", "more.md"])),
        "kept text\n"
    );
    let asked = server.join().unwrap();
    assert_eq!(
        asked[0],
        serde_json::json!({"op": "role_skill_read", "name": "classic", "file": null})
    );
    assert_eq!(asked[1]["file"], "more.md");
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn skill_get_is_scoped_to_current_seats_bot() {
    use std::io::{BufRead, BufReader, Write};
    let h = std::env::temp_dir().join(format!("nsg-seat-{}", std::process::id()));
    let _ = fs::remove_dir_all(&h);
    fs::create_dir_all(&h).unwrap();
    let bot_a = "bot-alpha";
    let bot_b = "bot-beta";
    fs::create_dir_all(h.join(format!("team/{bot_a}/skills/morning-brief"))).unwrap();
    fs::write(
        h.join(format!("team/{bot_a}/skills/morning-brief/SKILL.md")),
        "---\nname: morning-brief\ndescription: Morning brief\n---\n# Morning Brief\nRead notes first.\n",
    )
    .unwrap();
    fs::create_dir_all(h.join(format!("team/{bot_b}/skills/secret-skill"))).unwrap();
    fs::write(
        h.join(format!("team/{bot_b}/skills/secret-skill/SKILL.md")),
        "---\nname: secret-skill\ndescription: Other bot skill\n---\n# Secret\nOther bot only.\n",
    )
    .unwrap();

    let sock = h.join("core.sock");
    fs::write(h.join("core.token"), "owner-tok").unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let server = std::thread::spawn(move || {
        // Server ignores NUNCHIRO_SESSION and resolves "self" strictly from authenticated caller
        // (token or peer PID for ACP).
        for _ in 0..5 {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let req: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(req["request"]["op"], "agent_get");
            assert_eq!(
                req["request"]["id"], "self",
                "CLI must request AgentGet id=\"self\", never trusting NUNCHIRO_SESSION"
            );
            let reply = serde_json::json!({
                "Ok": {
                    "type": "agent",
                    "session": {
                        "id": "sess-1",
                        "kind": "claude",
                        "project": "/tmp/home",
                        "cwd": "/tmp/home",
                        "label": "Alpha",
                        "state": "running",
                        "agent_version": null,
                        "untested": false,
                        "pid": 1,
                        "teammate": bot_a,
                    }
                }
            });
            (&stream)
                .write_all(format!("{reply}\n").as_bytes())
                .unwrap();
        }
    });

    let fake_home = h.join("fake-home");
    fs::create_dir_all(&fake_home).unwrap();

    let run = |args: &[&str]| {
        git_env::scrubbed(bin())
            .args(args)
            .current_dir(&h)
            .env("HOME", &fake_home)
            .env("NUNCHIRO_HOME", &h)
            .env("NUNCHIRO_SESSION", "sess-1")
            .env("NUNCHIRO_TOKEN", "tok-1")
            .output()
            .unwrap()
    };

    // 1) Seat can read its own bot's skill.
    let own = ok(run(&["skill", "get", "morning-brief"]));
    assert!(own.contains("Read notes first."), "{own}");

    // 2) Seat cannot read another bot's skill.
    let other = refused(run(&["skill", "get", "secret-skill"]));
    assert!(other.contains("unknown skill"), "{other}");

    // 3) `skill list` lists the seat's own skill and never another bot's skill.
    let listed = ok(run(&["skill", "list"]));
    assert!(listed.contains("morning-brief"), "{listed}");
    assert!(!listed.contains("secret-skill"), "{listed}");

    // 4) Spoofing NUNCHIRO_SESSION to another bot's session id cannot read Bot B's skill.
    let spoofed = refused(
        git_env::scrubbed(bin())
            .args(["skill", "get", "secret-skill"])
            .current_dir(&h)
            .env("HOME", &fake_home)
            .env("NUNCHIRO_HOME", &h)
            .env("NUNCHIRO_SESSION", "sess-bot-b")
            .env("NUNCHIRO_TOKEN", "tok-1")
            .output()
            .unwrap(),
    );
    assert!(spoofed.contains("unknown skill"), "{spoofed}");

    // 5) ACP bot seat has NO NUNCHIRO_SESSION and NO NUNCHIRO_TOKEN (peer-PID auth via core.token):
    // must still resolve its own bot via AgentGet { id: "self" } and read its skill cleanly.
    let acp_own = ok(git_env::scrubbed(bin())
        .args(["skill", "get", "morning-brief"])
        .current_dir(&h)
        .env("HOME", &fake_home)
        .env("NUNCHIRO_HOME", &h)
        .env_remove("NUNCHIRO_SESSION")
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap());
    assert!(acp_own.contains("Read notes first."), "{acp_own}");

    server.join().unwrap();
    fs::remove_dir_all(h).unwrap();
}

#[test]
fn scoped_get_uses_authenticated_mount_and_rejects_project_fallback() {
    use nunchiro_core::library::project;
    use std::io::{BufRead, BufReader, Write};
    // Not in the checkout's `.scratch/` as home(): a worktree's path can be too long for a socket.
    let h = std::env::temp_dir().join(format!("nsg-scope-{}", std::process::id()));
    let _ = fs::remove_dir_all(&h);
    fs::create_dir_all(&h).unwrap();
    let h = h.canonicalize().unwrap();
    let root = project::seat(&h, "worker").join("skills");
    for (path, text) in [
        (root.join("notes"), "allowed"),
        (h.join(".claude/skills/notes"), "shadow"),
        (h.join(".claude/skills/other"), "outside"),
    ] {
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("SKILL.md"), text).unwrap();
    }
    let pin = project::index(&root).get("notes").unwrap().sha256.clone();
    let socket = std::os::unix::net::UnixListener::bind(h.join("core.sock")).unwrap();
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let (stream, _) = socket.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let request: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(request["request"]["id"], "self");
            let reply = serde_json::json!({"Ok":{"type":"agent","session":{"id":"worker","kind":"claude","project":"/project","cwd":"/project","label":"worker","state":"running","untested":false,"skill_seat":{"key":"worker","reason":"skills","pins":{"notes":pin},"servers":[]}}}});
            writeln!(&stream, "{reply}").unwrap();
        }
    });
    let run = |name: &str| {
        git_env::scrubbed(bin())
            .args(["skill", "get", name, "--project"])
            .arg(&h)
            .env("NUNCHIRO_HOME", &h)
            .env("NUNCHIRO_TOKEN", "test")
            .env("NUNCHIRO_SESSION", "other")
            .output()
            .unwrap()
    };
    assert!(ok(run("notes")).starts_with("allowed"));
    assert!(!run("other").status.success());
    fs::write(root.join("notes/SKILL.md"), "changed").unwrap();
    assert!(!run("notes").status.success());
    server.join().unwrap();
    fs::remove_dir_all(h).unwrap();
}
