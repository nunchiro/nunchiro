#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::Duration,
};

struct CoreProc {
    home: PathBuf,
    remote_home: Option<PathBuf>,
    core: Option<Child>,
}

impl CoreProc {
    fn spawn_in(
        home: PathBuf,
        shim: &str,
        settings: Option<Value>,
        remote: Option<&PathBuf>,
        env: &[(&str, &str)],
    ) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let ssh = home.join("ssh");
        fs::write(&ssh, format!("#!/bin/sh\n{shim}\n")).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
        if let Some(settings) = settings {
            fs::write(home.join("settings.json"), settings.to_string()).unwrap();
        }
        let mut proc = Self {
            home,
            remote_home: remote.cloned(),
            core: None,
        };
        proc.start_core(env);
        proc
    }

    fn start_core(&mut self, env: &[(&str, &str)]) {
        let mut command = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        if let Some(remote) = &self.remote_home {
            command
                .env("NUNCHIRO_FAKE_REMOTE_HOME", remote)
                .env("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro"));
        }
        command
            .env("CLAUDE_CONFIG_DIR", self.home.join("claude-data"))
            .env("CODEX_HOME", self.home.join("codex-data"))
            .env("ZDOTDIR", &self.home)
            .env(
                "PATH",
                format!(
                    "{}/tests/fixtures/agent-cli:{}",
                    env!("CARGO_MANIFEST_DIR"),
                    std::env::var("PATH").unwrap()
                ),
            )
            .envs(env.iter().copied())
            .arg("serve")
            .env("NUNCHIRO_HOME", &self.home)
            .env("NUNCHIRO_SSH", self.home.join("ssh"))
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdout(Stdio::null());
        let child = command.spawn().unwrap();
        self.core = Some(child);
        home::wait_for("core to bind socket", Duration::from_secs(30), || {
            std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).is_ok()
        });
    }

    fn restart_core(&mut self) {
        let _ = self.call(None, json!({"op": "exit"}));
        if let Some(mut child) = self.core.take() {
            home::wait_until("core to exit", Duration::from_secs(10), || {
                match child.try_wait().unwrap() {
                    Some(_) => Ok(()),
                    None => Err("still running"),
                }
            });
            let _ = child.kill();
            let _ = child.wait();
        }
        self.start_core(&[]);
    }

    fn cli(&self, args: &[&str]) -> std::process::Output {
        self.cli_env(args, &[])
    }

    fn cli_env(&self, args: &[&str], extra: &[(&str, &str)]) -> std::process::Output {
        let mut command = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        command
            .env("CLAUDE_CONFIG_DIR", self.home.join("claude-data"))
            .env("CODEX_HOME", self.home.join("codex-data"))
            .env("ZDOTDIR", &self.home)
            .env(
                "PATH",
                format!(
                    "{}/tests/fixtures/agent-cli:{}",
                    env!("CARGO_MANIFEST_DIR"),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env("NUNCHIRO_SSH", self.home.join("ssh"))
            .env("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro"));
        if let Some(remote) = &self.remote_home {
            command.env("NUNCHIRO_FAKE_REMOTE_HOME", remote);
        }
        command
            .args(args)
            .env("NUNCHIRO_HOME", &self.home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .envs(extra.iter().copied())
            .output()
            .unwrap()
    }

    fn call(&self, token: Option<&str>, request: Value) -> Result<Value, String> {
        use std::io::{BufRead, BufReader, Write};
        let owner = fs::read_to_string(self.home.join("core.token")).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
        writeln!(
            s,
            "{}",
            json!({"token": token.unwrap_or(&owner), "request": request})
        )
        .unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

impl Drop for CoreProc {
    fn drop(&mut self) {
        let _ = self.cli(&["serve", "stop", "--yes"]);
        if let Some(mut child) = self.core.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

struct Pair {
    local: CoreProc,
    remote: CoreProc,
    local_project: PathBuf,
    remote_project: PathBuf,
}

impl Pair {
    fn new(access: &str) -> Self {
        let remote_home = home::short("mcore-rem");
        let remote = CoreProc::spawn_in(remote_home, "exit 255", None, None, &[]);
        let remote_project = remote.home.join("remote-repo");
        fs::create_dir_all(&remote_project).unwrap();
        let local_home = home::short("mcore-loc");
        let local_project = local_home.join("home-repo");
        fs::create_dir_all(&local_project).unwrap();
        let local_project = fs::canonicalize(&local_project).unwrap();
        let remote_project = fs::canonicalize(&remote_project).unwrap();
        let settings = json!({
            "machines": {
                "other": {
                    "access": access,
                    "projects": {
                        local_project.to_str().unwrap(): remote_project.to_str().unwrap()
                    }
                }
            }
        });
        let shim = format!(
            "exec '{}' \"$@\"",
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../scripts/scenario/fake-ssh")
                .display()
        );
        let local = CoreProc::spawn_in(local_home, &shim, Some(settings), Some(&remote.home), &[]);
        Self {
            local,
            remote,
            local_project,
            remote_project,
        }
    }

    fn start_remote_shell(&self, label: &str) -> Value {
        let reply = self
            .local
            .call(
                None,
                json!({
                    "op": "remote",
                    "machine": "other",
                    "request": {
                        "op": "start",
                        "session": {
                            "kind": "shell",
                            "project": self.remote_project,
                            "label": label,
                            "args": ["/bin/sh", "-c", "echo REMOTE_READY; exec cat"]
                        }
                    }
                }),
            )
            .unwrap();
        reply["session"].clone()
    }
}

fn init_fake_git_origin(dir: &Path, url: &str) {
    let git_dir = dir.join(".git");
    fs::create_dir_all(&git_dir).unwrap();
    fs::write(
        git_dir.join("config"),
        format!("[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = {url}\n"),
    )
    .unwrap();
}

#[test]
fn health_is_allowed_on_every_link_level() {
    for access in [
        "approval-required",
        "auto-accept-edits",
        "auto",
        "full-access",
    ] {
        let p = Pair::new(access);
        let reply = p
            .local
            .call(
                None,
                json!({
                    "op": "remote",
                    "machine": "other",
                    "request": { "op": "health" }
                }),
            )
            .unwrap_or_else(|e| panic!("health failed on access {access}: {e}"));
        let snap = &reply["health"];
        assert_eq!(snap["v"], 1, "access {access}: {reply}");
        assert!(
            snap["machine"]["id"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        assert!(snap["hw"]["cores"].as_u64().is_some_and(|c| c >= 1));
        assert!(snap["capacity"]["limit"].as_u64().is_some_and(|l| l >= 1));
        assert!(
            snap["capacity"]["suggested"]
                .as_u64()
                .is_some_and(|s| s >= 4)
        );
        assert!(snap["heavy"]["slots"].as_u64().is_some_and(|s| s >= 1));
        assert!(snap["health"]["memory"]["level"].as_str().is_some());
        assert!(snap["provides"].is_array());
        assert!(snap["accepts"]["new_workers"].is_boolean());
        // Health must not leak the peer's NUNCHIRO_HOME path anywhere in the JSON.
        let serialized = serde_json::to_string(&reply).unwrap();
        assert!(
            !serialized.contains(p.remote.home.to_str().unwrap()),
            "health leaked peer home path: {serialized}"
        );
    }
}

#[test]
fn follow_up_routes_by_session_id() {
    let p = Pair::new("approval-required");
    let session = p.start_remote_shell("routed-worker");
    let id = session["id"].as_str().unwrap().to_string();

    // Wait for initial output, then read WITHOUT --machine.
    home::wait_until(
        "agent read without --machine to show REMOTE_READY",
        Duration::from_secs(10),
        || {
            let out = p.local.cli(&["agent", "read", &id]);
            if out.status.success() && String::from_utf8_lossy(&out.stdout).contains("REMOTE_READY")
            {
                Ok(())
            } else {
                Err(format!(
                    "stdout={} stderr={}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ))
            }
        },
    );

    // Prompt/send WITHOUT --machine.
    let send_out = p.local.cli(&["agent", "send", &id, "PING_ROUTE"]);
    assert!(
        send_out.status.success(),
        "agent send without --machine failed: {}",
        String::from_utf8_lossy(&send_out.stderr)
    );

    // Wait WITHOUT --machine.
    let wait_out = p
        .local
        .cli(&["agent", "wait", &id, "--until", "idle", "--timeout", "5000"]);
    assert!(
        wait_out.status.success(),
        "agent wait without --machine failed: {}",
        String::from_utf8_lossy(&wait_out.stderr)
    );

    // Close WITHOUT --machine.
    let close_out = p.local.cli(&["agent", "close", &id]);
    assert!(
        close_out.status.success(),
        "agent close without --machine failed: {}",
        String::from_utf8_lossy(&close_out.stderr)
    );
}

#[test]
fn route_survives_core_restart() {
    let mut p = Pair::new("approval-required");
    let session = p.start_remote_shell("restart-worker");
    let id = session["id"].as_str().unwrap().to_string();

    // Durable route file exists on disk.
    let routes_path = p.local.home.join("remote-routes.v1.json");
    assert!(
        routes_path.is_file(),
        "expected {} to exist",
        routes_path.display()
    );

    // Restart Home core (in-memory remote.cache and remote.children are cleared).
    p.local.restart_core();

    // Immediately read by session_id without --machine; route must survive restart.
    let out = p.local.cli(&["agent", "read", &id]);
    assert!(
        out.status.success(),
        "agent read after core restart failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn unlink_invalidates_routes() {
    let p = Pair::new("approval-required");
    let session = p.start_remote_shell("unlink-worker");
    let id = session["id"].as_str().unwrap().to_string();

    // Close remote session so ForgetMachine is permitted, then unlink "other".
    let close_out = p.local.cli(&["session", "close", &id]);
    assert!(
        close_out.status.success(),
        "close failed: {}",
        String::from_utf8_lossy(&close_out.stderr)
    );
    let forget = p
        .local
        .call(None, json!({"op": "forget_machine", "alias": "other"}));
    assert!(forget.is_ok(), "forget_machine failed: {forget:?}");

    // Route must no longer exist in remote-routes.v1.json.
    let routes_raw = fs::read_to_string(p.local.home.join("remote-routes.v1.json")).unwrap();
    assert!(
        !routes_raw.contains(&id),
        "stale route remained after unlink: {routes_raw}"
    );

    // Re-adding the same alias "other" must NEVER re-attach the old route.
    let readd = p.local.call(
        None,
        json!({"op": "add_machine", "alias": "other", "host": "127.0.0.1"}),
    );
    assert!(readd.is_ok(), "re-add failed: {readd:?}");
    let read_err = p.local.call(None, json!({"op": "agent_get", "id": id}));
    assert!(
        read_err.is_err(),
        "route unexpectedly re-attached after unlink and alias reuse: {read_err:?}"
    );
}

#[test]
fn explicit_machine_mismatch_names_routed_machine() {
    let p = Pair::new("approval-required");
    let session = p.start_remote_shell("mismatch-worker");
    let id = session["id"].as_str().unwrap().to_string();

    // Calling with a different --machine must reply `session <id> is on other`.
    let err = p
        .local
        .call(
            None,
            json!({
                "op": "remote",
                "machine": "wrong-box",
                "request": { "op": "agent_read", "id": id, "source": "screen", "lines": 20 }
            }),
        )
        .unwrap_err();
    assert_eq!(err, format!("session {id} is on other"));
}

#[test]
fn remote_start_with_item_links_local_ledger() {
    let p = Pair::new("approval-required");
    let out = p.local.cli(&[
        "--machine",
        "other",
        "agent",
        "start",
        "item-worker",
        "--kind",
        "shell",
        "--project",
        p.local_project.to_str().unwrap(),
        "--item",
        "new:remote item outcome",
        "--",
        "/bin/sh",
        "-c",
        "echo ITEM_OK; exec cat",
    ]);
    assert!(
        out.status.success(),
        "remote agent start --item failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(reply["session"]["machine"], "other");
    assert!(
        reply["item"].as_str().is_some_and(|s| !s.is_empty()),
        "expected item id in reply: {reply}"
    );
}

#[test]
fn folder_probe_never_maps_without_confirm() {
    let remote_home = home::short("mcore-fprem");
    let fake_user_home = remote_home.join("fake-user-home");
    let candidate = fake_user_home.join("Projects").join("discovered-app");
    fs::create_dir_all(&candidate).unwrap();
    init_fake_git_origin(&candidate, "git@GitHub.COM:example-org/discovered-app.git");

    let remote = CoreProc::spawn_in(
        remote_home,
        "exit 255",
        None,
        None,
        &[("HOME", fake_user_home.to_str().unwrap())],
    );
    let remote_project = remote.home.join("remote-repo");
    fs::create_dir_all(&remote_project).unwrap();
    let local_home = home::short("mcore-fploc");
    let local_project = local_home.join("home-repo");
    fs::create_dir_all(&local_project).unwrap();
    let local_project = fs::canonicalize(&local_project).unwrap();
    let remote_project = fs::canonicalize(&remote_project).unwrap();
    let settings = json!({
        "machines": {
            "other": {
                "access": "approval-required",
                "projects": {
                    local_project.to_str().unwrap(): remote_project.to_str().unwrap()
                }
            }
        }
    });
    let shim = format!(
        "exec '{}' \"$@\"",
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/scenario/fake-ssh")
            .display()
    );
    let local = CoreProc::spawn_in(local_home, &shim, Some(settings), Some(&remote.home), &[]);

    let local_unmapped = local.home.join("discovered-app");
    fs::create_dir_all(&local_unmapped).unwrap();
    init_fake_git_origin(
        &local_unmapped,
        "https://github.com/example-org/discovered-app.git",
    );

    // Probe directly with Request::FolderProbe over Remote.
    let probe = local
        .call(
            None,
            json!({
                "op": "remote",
                "machine": "other",
                "request": {
                    "op": "folder_probe",
                    "repos": ["github.com/example-org/discovered-app"],
                    "hints": ["Projects/discovered-app"]
                }
            }),
        )
        .unwrap();
    let found = probe["probe"]["matches"]["github.com/example-org/discovered-app"]
        .as_array()
        .unwrap();
    assert_eq!(found.len(), 1, "{probe}");
    assert_eq!(
        found[0].as_str().unwrap(),
        fs::canonicalize(&candidate).unwrap().to_str().unwrap()
    );

    // Run CLI `nunchiro projects folders <local_unmapped> --find --json`.
    let out = local.cli(&[
        "projects",
        "folders",
        local_unmapped.to_str().unwrap(),
        "--find",
        "--json",
    ]);
    assert!(
        out.status.success(),
        "projects folders --find failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let cli_json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let entry = &cli_json["projects"][0]["machines"]["other"];
    assert_eq!(entry["state"], "found", "{cli_json}");
    assert_eq!(entry["mapped"], false, "{cli_json}");

    // Confirm settings.json was NEVER auto-mapped for local_unmapped.
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(local.home.join("settings.json")).unwrap())
            .unwrap();
    let projects_map = settings["machines"]["other"]["projects"]
        .as_object()
        .unwrap();
    assert!(
        !projects_map.contains_key(local_unmapped.to_str().unwrap()),
        "FolderProbe must NEVER auto-map without explicit owner confirm: {projects_map:?}"
    );
    drop(local);
    drop(remote);
}

/// Pin the current reported remote path in `Session.project` and `Session.cwd` so existing web callers
/// (`+` New Session and `tree.ts`) stay unbroken; Home-path remapping ships together with the web callers.
#[test]
fn remote_session_keeps_remote_project() {
    let p = Pair::new("approval-required");
    let session = p.start_remote_shell("tree-seam-worker");
    let id = session["id"].as_str().unwrap().to_string();

    let snap = p.local.call(None, json!({"op": "snapshot"})).unwrap();
    let row = snap["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("remote session {id} missing from Home snapshot: {snap}"));

    assert_eq!(row["machine"], "other");
    assert_eq!(
        row["project"].as_str().unwrap(),
        p.remote_project.to_str().unwrap(),
        "Home snapshot keeps the remote path in Session.project until web callers remap it"
    );
    assert_eq!(
        row["cwd"].as_str().unwrap(),
        p.remote_project.to_str().unwrap(),
        "Home snapshot keeps the remote path in Session.cwd"
    );
}

#[test]
fn session_token_read_only_health_and_folder_probe() {
    let p = Pair::new("approval-required");

    // Start a local shell session that prints its NUNCHIRO_TOKEN to stdout so we can call the socket as a session caller.
    let started = p
        .local
        .call(
            None,
            json!({
                "op": "start",
                "session": {
                    "kind": "shell",
                    "project": p.local_project,
                    "label": "token-caller",
                    "args": ["/bin/sh", "-c", "printf 'TOK=%s\\n' \"$NUNCHIRO_TOKEN\"; exec cat"]
                }
            }),
        )
        .unwrap();
    let sid = started["session"]["id"].as_str().unwrap().to_string();
    let session_token =
        home::wait_until("local shell session token", Duration::from_secs(10), || {
            let out = p.local.cli(&["agent", "read", &sid]);
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.lines()
                .find_map(|l| l.trim().strip_prefix("TOK="))
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .ok_or(text)
        });

    // Valid local session token passes `check_read_only_caller` for both Health and FolderProbe.
    let health = p
        .local
        .call(Some(&session_token), json!({ "op": "health" }))
        .unwrap();
    assert_eq!(health["health"]["v"], 1, "{health}");

    let probe = p
        .local
        .call(
            Some(&session_token),
            json!({
                "op": "folder_probe",
                "repos": ["github.com/example-org/nonexistent"],
                "hints": []
            }),
        )
        .unwrap();
    assert!(probe["probe"]["matches"].is_object(), "{probe}");

    // Bogus token is refused by `check_read_only_caller` on both ops.
    for req in [
        json!({ "op": "health" }),
        json!({ "op": "folder_probe", "repos": [], "hints": [] }),
    ] {
        let err = p.local.call(Some("not-a-valid-token"), req).unwrap_err();
        assert!(
            err.contains("unauthorized"),
            "expected unauthorized for bogus token, got: {err}"
        );
    }

    // Read-scoped outside token is refused by `check_read_only_caller` -> `check_agent` -> `check_token`.
    let created = p
        .local
        .call(None, json!({ "op": "token_create", "scope": "read" }))
        .unwrap();
    let read_secret = created["secret"].as_str().unwrap();
    for req in [
        json!({ "op": "health" }),
        json!({ "op": "folder_probe", "repos": [], "hints": [] }),
    ] {
        let err = p.local.call(Some(read_secret), req).unwrap_err();
        assert!(
            err.contains("operation not granted"),
            "expected read-token refusal, got: {err}"
        );
    }
}
