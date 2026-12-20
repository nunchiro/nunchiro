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
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-skill-cli-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let nunchiro_home = dir.join("nunchiro-home");
        let user_home = dir.join("user-home");
        let project = dir.join("project");
        fs::create_dir_all(&nunchiro_home).unwrap();
        fs::create_dir_all(&user_home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let dir = dir.canonicalize().unwrap();
        Self {
            nunchiro_home: dir.join("nunchiro-home"),
            user_home: dir.join("user-home"),
            project: dir.join("project"),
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
    assert_eq!(skills.len(), 2);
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
