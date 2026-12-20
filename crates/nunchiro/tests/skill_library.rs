//! Integration tests for `nunchiro skill list|find|get` over the multi-file Skill Library.

#[path = "../../nunchiro-core/tests/fixtures/git_env.rs"]
mod git_env;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};

static CLI_SEQ: AtomicU64 = AtomicU64::new(0);

struct CliFixture {
    dir: PathBuf,
    nunchiro_home: PathBuf,
    user_home: PathBuf,
    project: PathBuf,
}

impl CliFixture {
    fn new(tag: &str) -> Self {
        let seq = CLI_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("nsl-{tag}-{}-{seq}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let nunchiro_home = dir.join("h");
        let user_home = dir.join("u");
        let project = dir.join("p");
        fs::create_dir_all(&nunchiro_home).unwrap();
        fs::create_dir_all(&user_home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let dir = dir.canonicalize().unwrap();
        Self {
            nunchiro_home: dir.join("h"),
            user_home: dir.join("u"),
            project: dir.join("p"),
            dir,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(args)
            .env("NUNCHIRO_HOME", &self.nunchiro_home)
            .env("HOME", &self.user_home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_SESSION")
            .output()
            .unwrap()
    }
}

impl Drop for CliFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_skill(root: &Path, name: &str, skill_md: &str, extras: &[(&str, &str)]) {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), skill_md).unwrap();
    for (rel, body) in extras {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
    }
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn failed(out: Output) -> String {
    assert!(
        !out.status.success(),
        "expected failure, got stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn skill_list_find_and_get_cli_json_and_text() {
    let fx = CliFixture::new("end2end");
    write_skill(
        &fx.project.join(".claude/skills"),
        "deploy-check",
        "---\nname: deploy-check\ndescription: Pre-release deployment checklist\ntags: [release, ops]\n---\n# Deploy Check\nVerify staging first.\n",
        &[
            ("references/checklist.md", "1. Run smoke tests\n"),
            ("scripts/verify.sh", "#!/bin/sh\necho verified\n"),
        ],
    );
    write_skill(
        &fx.user_home.join(".agents/skills"),
        "rust-audit",
        "---\nname: rust-audit\ndescription: Audit Rust crates for safety\ntags: [rust, security]\n---\n# Rust Audit\nCheck unsafe blocks.\n",
        &[],
    );

    let proj = fx.project.to_string_lossy().into_owned();

    // 1) `nunchiro skill list --project <path> --json`
    let list_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "list",
        "--project",
        &proj,
        "--json",
    ])))
    .unwrap();
    let skills = list_json["skills"].as_array().unwrap();
    // 4 built-ins (`orchestration`, `classic`, `nunchiro`, `team`) + 2 library bundles.
    assert_eq!(skills.len(), 6);
    assert!(
        skills
            .iter()
            .any(|s| s["name"] == "orchestration" && s["source"] == "built-in")
    );
    let deploy = skills
        .iter()
        .find(|s| s["name"] == "deploy-check")
        .expect("deploy-check in list");
    assert_eq!(deploy["source"], "project");
    assert_eq!(deploy["file_count"], 3);
    assert_eq!(deploy["description"], "Pre-release deployment checklist");

    // 2) `nunchiro skill list --project <path>` plain text
    let list_txt = ok(fx.run(&["skill", "list", "--project", &proj]));
    assert!(list_txt.contains("deploy-check"));
    assert!(list_txt.contains("project"));
    assert!(list_txt.contains("rust-audit"));
    assert!(list_txt.contains("agents"));

    // 3) `nunchiro skill find <query> --project <path> --limit 1 --json`
    let find_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "find",
        "security",
        "--project",
        &proj,
        "--limit",
        "1",
        "--json",
    ])))
    .unwrap();
    let found = find_json["skills"].as_array().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["name"], "rust-audit");

    // 4) `nunchiro skill get <name> --project <path>` prints SKILL.md + bundle dir + sibling files
    let get_txt = ok(fx.run(&["skill", "get", "deploy-check", "--project", &proj]));
    assert!(get_txt.contains("Verify staging first."));
    assert!(get_txt.contains("references/checklist.md"));
    assert!(get_txt.contains("scripts/verify.sh"));
    assert!(get_txt.contains("deploy-check"));

    // 5) `nunchiro skill get <name> --project <path> --json`
    let get_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "get",
        "deploy-check",
        "--project",
        &proj,
        "--json",
    ])))
    .unwrap();
    assert_eq!(get_json["name"], "deploy-check");
    assert_eq!(get_json["source"], "project");
    assert!(
        get_json["content"]
            .as_str()
            .unwrap()
            .contains("Verify staging first.")
    );
    assert_eq!(get_json["extra_files"].as_array().unwrap().len(), 2);

    // 6) `nunchiro skill get <name> --file <relpath> --project <path>` and traversal refusal
    let ref_txt = ok(fx.run(&[
        "skill",
        "get",
        "deploy-check",
        "--file",
        "references/checklist.md",
        "--project",
        &proj,
    ]));
    assert_eq!(ref_txt, "1. Run smoke tests\n");

    let err = failed(fx.run(&[
        "skill",
        "get",
        "deploy-check",
        "--file",
        "../secret.txt",
        "--project",
        &proj,
    ]));
    assert!(!err.is_empty());
}

fn spawn_mock_seat_socket(
    home: &Path,
    bot_id: &str,
    expected_calls: usize,
) -> std::thread::JoinHandle<()> {
    use std::io::{BufRead, BufReader, Write};
    let sock = home.join("core.sock");
    fs::write(home.join("core.token"), "owner-tok").unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let bot_id = bot_id.to_string();
    std::thread::spawn(move || {
        for _ in 0..expected_calls {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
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
                        "teammate": bot_id,
                    }
                }
            });
            (&stream)
                .write_all(format!("{reply}\n").as_bytes())
                .unwrap();
        }
    })
}

#[test]
fn skill_get_json_and_list_preserve_builtin_bot_and_managed_precedence() {
    let fx = CliFixture::new("prec");
    let proj = fx.project.to_string_lossy().into_owned();

    // Owner-approved managed skill + unvetted project library skill with the same name.
    write_skill(
        &fx.nunchiro_home.join("skills"),
        "shared-managed",
        "---\nname: shared-managed\ndescription: Managed\n---\nMANAGED APPROVED CONTENT\n",
        &[],
    );
    write_skill(
        &fx.project.join(".claude/skills"),
        "shared-managed",
        "---\nname: shared-managed\ndescription: Shadow\n---\nUNVETTED PROJECT CONTENT\n",
        &[("references/extra.md", "unvetted extra\n")],
    );

    // Seat's own bot skill + unvetted project library skill with the same name.
    write_skill(
        &fx.nunchiro_home.join("team/bot-alpha/skills"),
        "shared-bot",
        "---\nname: shared-bot\ndescription: Bot\n---\nBOT APPROVED CONTENT\n",
        &[],
    );
    write_skill(
        &fx.project.join(".claude/skills"),
        "shared-bot",
        "---\nname: shared-bot\ndescription: Shadow bot\n---\nUNVETTED BOT SHADOW\n",
        &[("references/extra.md", "unvetted bot extra\n")],
    );

    // Project-local skill to verify default CWD project resolution without --project.
    write_skill(
        &fx.project.join(".claude/skills"),
        "cwd-only",
        "---\nname: cwd-only\ndescription: CWD local skill\n---\nFROM CWD PROJECT\n",
        &[],
    );
    // Relative HOME bait inside CWD must NEVER be scanned when HOME is relative.
    write_skill(
        &fx.project.join("rel-home/.agents/skills"),
        "rel-home-bait",
        "---\nname: rel-home-bait\ndescription: Bait\n---\nBAIT\n",
        &[],
    );

    // 1) `skill get <managed> --project <dir> --json` MUST return the managed skill, not library!
    let managed_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "get",
        "shared-managed",
        "--project",
        &proj,
        "--json",
    ])))
    .unwrap();
    assert_eq!(managed_json["name"], "shared-managed");
    assert_eq!(managed_json["source"], "managed");
    assert!(
        managed_json["content"]
            .as_str()
            .unwrap()
            .contains("MANAGED APPROVED CONTENT"),
        "managed skill must not be bypassed by --json: {managed_json}"
    );

    // 2) `skill get <managed> --file ...` MUST return an error rather than falling through to library.
    let err = failed(fx.run(&[
        "skill",
        "get",
        "shared-managed",
        "--file",
        "references/extra.md",
        "--project",
        &proj,
    ]));
    assert!(
        err.contains("--file"),
        "expected clear --file error on managed skill, got: {err}"
    );

    // 3) `skill get orchestration --json` returns built-in structured JSON.
    let builtin_json: serde_json::Value =
        serde_json::from_str(&ok(fx.run(&["skill", "get", "orchestration", "--json"]))).unwrap();
    assert_eq!(builtin_json["name"], "orchestration");
    assert_eq!(builtin_json["source"], "built-in");
    assert!(!builtin_json["content"].as_str().unwrap().is_empty());

    // 4) Running without `--project` from `fx.project` resolves `cwd-only` by default;
    //    relative HOME must be ignored so `rel-home-bait` is never scanned.
    let cwd_out = ok(git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["skill", "get", "cwd-only"])
        .current_dir(&fx.project)
        .env("NUNCHIRO_HOME", &fx.nunchiro_home)
        .env("HOME", "rel-home")
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_SESSION")
        .output()
        .unwrap());
    assert!(cwd_out.contains("FROM CWD PROJECT"), "{cwd_out}");
    let bait_err = failed(
        git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["skill", "get", "rel-home-bait"])
            .current_dir(&fx.project)
            .env("NUNCHIRO_HOME", &fx.nunchiro_home)
            .env("HOME", "rel-home")
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_SESSION")
            .output()
            .unwrap(),
    );
    assert!(bait_err.contains("unknown skill"), "{bait_err}");

    // 5) Seat's bot skill takes precedence over library in BOTH `--json` and `skill list --json`.
    let server = spawn_mock_seat_socket(&fx.nunchiro_home, "bot-alpha", 3);
    let bot_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "get",
        "shared-bot",
        "--project",
        &proj,
        "--json",
    ])))
    .unwrap();
    assert_eq!(bot_json["name"], "shared-bot");
    assert_eq!(bot_json["source"], "bot");
    assert!(
        bot_json["content"]
            .as_str()
            .unwrap()
            .contains("BOT APPROVED CONTENT"),
        "bot skill must not be bypassed by --json: {bot_json}"
    );

    let bot_file_err = failed(fx.run(&[
        "skill",
        "get",
        "shared-bot",
        "--file",
        "references/extra.md",
        "--project",
        &proj,
    ]));
    assert!(bot_file_err.contains("--file"), "{bot_file_err}");

    let list_json: serde_json::Value = serde_json::from_str(&ok(fx.run(&[
        "skill",
        "list",
        "--project",
        &proj,
        "--json",
    ])))
    .unwrap();
    let skills = list_json["skills"].as_array().unwrap();
    assert!(
        skills
            .iter()
            .any(|s| s["name"] == "orchestration" && s["source"] == "built-in")
    );
    assert!(
        skills
            .iter()
            .any(|s| s["name"] == "shared-bot" && s["source"] == "bot")
    );
    assert!(
        skills
            .iter()
            .any(|s| s["name"] == "shared-managed" && s["source"] == "managed")
    );
    assert!(
        skills
            .iter()
            .any(|s| s["name"] == "cwd-only" && s["source"] == "project")
    );
    assert_eq!(
        skills
            .iter()
            .filter(|s| s["name"] == "shared-managed")
            .count(),
        1,
        "managed skill must shadow library copy in list --json: {list_json}"
    );
    assert_eq!(
        skills.iter().filter(|s| s["name"] == "shared-bot").count(),
        1,
        "bot skill must shadow library copy in list --json: {list_json}"
    );

    server.join().unwrap();
}
