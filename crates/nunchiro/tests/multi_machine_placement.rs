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
    bin: PathBuf,
    core: Option<Child>,
}

impl CoreProc {
    fn spawn(home: PathBuf, shim: &str, settings: Option<Value>, remote: Option<&PathBuf>) -> Self {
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
            bin: PathBuf::from(env!("CARGO_BIN_EXE_nunchiro")),
            core: None,
        };
        proc.start_core();
        proc
    }

    fn start_core(&mut self) {
        let mut command = home::git_env::scrubbed(&self.bin);
        if let Some(remote) = &self.remote_home {
            command
                .env("NUNCHIRO_FAKE_REMOTE_HOME", remote)
                .env("NUNCHIRO_BIN", &self.bin);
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
            .arg("serve")
            .env("NUNCHIRO_HOME", &self.home)
            .env("NUNCHIRO_SSH", self.home.join("ssh"))
            .env("NUNCHIRO_TEST_MEMORY_PRESSURE", "1")
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdout(Stdio::null());
        self.core = Some(command.spawn().unwrap());
        home::wait_for("core to bind socket", Duration::from_secs(30), || {
            std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).is_ok()
        });
    }

    fn cli(&self, args: &[&str]) -> std::process::Output {
        let mut command = home::git_env::scrubbed(&self.bin);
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
            .env("NUNCHIRO_BIN", &self.bin);
        if let Some(remote) = &self.remote_home {
            command.env("NUNCHIRO_FAKE_REMOTE_HOME", remote);
        }
        command
            .args(args)
            .env("NUNCHIRO_HOME", &self.home)
            .env("NUNCHIRO_TEST_MEMORY_PRESSURE", "1")
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .output()
            .unwrap()
    }

    fn call(&self, request: Value) -> Result<Value, String> {
        use std::io::{BufRead, BufReader, Write};
        let owner = fs::read_to_string(self.home.join("core.token")).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        writeln!(s, "{}", json!({"token": owner, "request": request})).unwrap();
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

impl Drop for CoreProc {
    fn drop(&mut self) {
        let _ = self.cli(&["serve", "stop", "--yes"]);
        if let Some(mut child) = self.core.take() {
            home::wait_for("core to stop", Duration::from_secs(5), || {
                child.try_wait().unwrap().is_some()
            });
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn relay_shim() -> &'static str {
    r#"
cmd=""
for a in "$@"; do cmd="$a"; done
case "$cmd" in
  *--stream*)
    exec env NUNCHIRO_HOME="$NUNCHIRO_FAKE_REMOTE_HOME" "$NUNCHIRO_BIN" machine relay --stream
    ;;
  *)
    exec env NUNCHIRO_HOME="$NUNCHIRO_FAKE_REMOTE_HOME" "$NUNCHIRO_BIN" machine relay
    ;;
esac
"#
}

fn assert_ok(out: &std::process::Output) -> String {
    assert!(
        out.status.success(),
        "cmd failed: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = home::short(tag);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn link_peer_and_map(
    hub: &CoreProc,
    alias: &str,
    local_proj: &Path,
    remote_proj: &Path,
    access: &str,
) {
    assert_ok(&hub.cli(&["machines", "link", alias, "--access", access]));
    assert_ok(&hub.cli(&[
        "projects",
        "folders",
        local_proj.to_str().unwrap(),
        "--set",
        &format!("{alias}={}", remote_proj.display()),
    ]));
    // Clear built-in on_battery/disk_low narrowing rules on the peer policy so host power/disk
    // state on laptop runners never demotes the peer below local in deterministic placement tests.
    let meta_path = hub.home.join("machine-meta.v2.json");
    let mut meta: Value = serde_json::from_str(&fs::read_to_string(&meta_path).unwrap()).unwrap();
    meta["machines"][alias]["policy"]["when"] = json!([]);
    fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap()).unwrap();
}

#[test]
fn place_explain_cli_dry_run_starts_nothing_and_explains_candidates() {
    let hub_home = temp_home("explain-hub");
    let peer_home = temp_home("explain-peer");
    let local_proj = hub_home.join("repo");
    let remote_proj = peer_home.join("repo");
    fs::create_dir_all(&local_proj).unwrap();
    fs::create_dir_all(&remote_proj).unwrap();

    let peer = CoreProc::spawn(peer_home.clone(), "exit 1", None, None);
    let hub = CoreProc::spawn(hub_home.clone(), relay_shim(), None, Some(&peer.home));
    link_peer_and_map(&hub, "studio", &local_proj, &remote_proj, "auto");

    // Set studio placement=prefer so auto picks studio.
    assert_ok(&hub.cli(&["machines", "set", "studio", "--placement", "prefer"]));

    let out = assert_ok(&hub.cli(&[
        "place",
        "explain",
        "--project",
        local_proj.to_str().unwrap(),
        "--machine",
        "auto",
        "--json",
    ]));
    let json: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["decision"]["rule"], "balanced");
    assert_eq!(json["decision"]["machine"]["kind"], "alias");
    assert_eq!(json["decision"]["machine"]["alias"], "studio");
    assert!(json["candidates"].as_array().unwrap().len() >= 2);

    // Dry run must NOT start any session on hub or peer.
    let list = hub.call(json!({"op": "list"})).unwrap();
    assert_eq!(list["sessions"].as_array().unwrap().len(), 0);

    // Explain with local-only class `hands` naming `studio` refuses with `local_only`.
    let hands_out = assert_ok(&hub.cli(&[
        "place",
        "explain",
        "--project",
        local_proj.to_str().unwrap(),
        "--machine",
        "studio",
        "--class",
        "hands",
        "--json",
    ]));
    let hands_json: Value = serde_json::from_str(&hands_out).unwrap();
    assert!(hands_json["decision"].is_null());
    assert_eq!(hands_json["refusal"]["code"], "local_only");

    // Explain with unmet capability refuses with `no_ready_machine`.
    let unmet_out = assert_ok(&hub.cli(&[
        "place",
        "explain",
        "--project",
        local_proj.to_str().unwrap(),
        "--machine",
        "auto",
        "--needs",
        "gpu:h100",
        "--json",
    ]));
    let unmet_json: Value = serde_json::from_str(&unmet_out).unwrap();
    assert_eq!(unmet_json["refusal"]["code"], "no_ready_machine");
    assert!(
        unmet_json["reason_texts"]
            .get("needs_unmet")
            .and_then(Value::as_str)
            .is_some()
    );
}

#[test]
fn agent_start_machine_auto_places_remotely_and_attaches_placed_reply() {
    let hub_home = temp_home("auto-hub");
    let peer_home = temp_home("auto-peer");
    let local_proj = hub_home.join("repo");
    let remote_proj = peer_home.join("repo");
    fs::create_dir_all(&local_proj).unwrap();
    fs::create_dir_all(&remote_proj).unwrap();

    let peer = CoreProc::spawn(peer_home.clone(), "exit 1", None, None);
    let hub = CoreProc::spawn(hub_home.clone(), relay_shim(), None, Some(&peer.home));
    link_peer_and_map(&hub, "studio", &local_proj, &remote_proj, "auto");
    assert_ok(&hub.cli(&["machines", "set", "studio", "--placement", "prefer"]));

    let reply = hub
        .call(json!({
            "op": "place_start",
            "machine": "auto",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "auto-w1",
                    "args": []
                }
            }
        }))
        .unwrap();
    assert_eq!(reply["type"], "started");
    assert_eq!(reply["session"]["machine"], "studio");
    assert_eq!(reply["placed"]["machine"], "studio");
    assert_eq!(reply["placed"]["rule"], "balanced");
    assert!(reply["placed"]["because"].as_array().unwrap().len() >= 2);
    assert_eq!(reply["placed"]["tried"].as_array().unwrap().len(), 0);

    // Home project start naming `studio` fails closed with `local_only`.
    let home_dir = hub_home.join("team").join("home");
    fs::create_dir_all(&home_dir).unwrap();
    let local_only_err = hub
        .call(json!({
            "op": "place_start",
            "machine": "studio",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": home_dir,
                    "label": "home-bot",
                    "args": []
                }
            }
        }))
        .unwrap_err();
    assert!(
        local_only_err.starts_with("local_only: "),
        "expected local_only refusal, got: {local_only_err}"
    );
}

#[test]
fn pinned_offline_machine_refuses_not_falls_back_end_to_end() {
    let hub_home = temp_home("pinned-hub");
    let peer_home = temp_home("pinned-peer");
    let local_proj = hub_home.join("repo");
    let remote_proj = peer_home.join("repo");
    fs::create_dir_all(&local_proj).unwrap();
    fs::create_dir_all(&remote_proj).unwrap();

    // Link studio while online, map folder, pin project runs-on to studio, then stop peer (goes offline!).
    let peer = CoreProc::spawn(peer_home.clone(), "exit 1", None, None);
    let hub = CoreProc::spawn(hub_home.clone(), relay_shim(), None, Some(&peer.home));
    link_peer_and_map(&hub, "studio", &local_proj, &remote_proj, "auto");
    assert_ok(&hub.cli(&[
        "projects",
        "runs-on",
        local_proj.to_str().unwrap(),
        "studio",
    ]));
    drop(peer);
    // Replace SSH shim with immediate connection refused so studio is offline.
    fs::write(
        hub_home.join("ssh"),
        "#!/bin/sh\necho 'ssh: connect to host studio port 22: Connection refused' >&2\nexit 255\n",
    )
    .unwrap();

    let err = hub
        .call(json!({
            "op": "place_start",
            "machine": null,
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "pinned-w1",
                    "args": []
                }
            }
        }))
        .unwrap_err();
    assert!(
        err.starts_with("offline: "),
        "pinned offline project must refuse with offline:, got: {err}"
    );
    let list = hub.call(json!({"op": "list"})).unwrap();
    assert_eq!(
        list["sessions"].as_array().unwrap().len(),
        0,
        "must NEVER silently fall back to This Mac"
    );
}

#[test]
fn lost_reply_after_dispatch_reconciles_same_machine_receipt_end_to_end() {
    let hub_home = temp_home("reconcile-hub");
    let peer_home = temp_home("reconcile-peer");
    let local_proj = hub_home.join("repo");
    let remote_proj = peer_home.join("repo");
    fs::create_dir_all(&local_proj).unwrap();
    fs::create_dir_all(&remote_proj).unwrap();

    let marker = hub_home.join("dropped-once");
    // Fake SSH shim: for the very first `Start` (non-Health, non-stream) call, forward to the peer
    // so the peer ACTUALLY starts the session and records the receipt, then DROP the stdout reply
    // and exit 255! The hub must see `start_outcome_unknown` and reconcile on the SAME peer using
    // the same receipt (second call succeeds and returns the exact same session ID without spawning a 2nd!).
    let drop_once_shim = format!(
        r#"
cmd=""
for a in "$@"; do cmd="$a"; done
case "$cmd" in
  *--stream*)
    exec env NUNCHIRO_HOME="$NUNCHIRO_FAKE_REMOTE_HOME" "$NUNCHIRO_BIN" machine relay --stream
    ;;
  *)
    req="$(cat)"
    case "$req" in
      *'"op":"start"'*|*'"op":"admit"'*|*'"op":"machine_start"'*)
        if [ ! -f "{marker}" ]; then
          touch "{marker}"
          printf '%s\n' "$req" | env NUNCHIRO_HOME="$NUNCHIRO_FAKE_REMOTE_HOME" "$NUNCHIRO_BIN" machine relay >/dev/null
          echo "connection reset by peer after send" >&2
          exit 255
        fi
        ;;
    esac
    printf '%s\n' "$req" | exec env NUNCHIRO_HOME="$NUNCHIRO_FAKE_REMOTE_HOME" "$NUNCHIRO_BIN" machine relay
    ;;
esac
"#,
        marker = marker.display()
    );

    let peer = CoreProc::spawn(peer_home.clone(), "exit 1", None, None);
    let hub = CoreProc::spawn(hub_home.clone(), &drop_once_shim, None, Some(&peer.home));
    link_peer_and_map(&hub, "studio", &local_proj, &remote_proj, "auto");
    assert_ok(&hub.cli(&["machines", "set", "studio", "--placement", "prefer"]));

    let reply = hub
        .call(json!({
            "op": "place_start",
            "machine": "auto",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "reconcile-w1",
                    "args": []
                }
            }
        }))
        .unwrap();
    assert!(
        marker.exists(),
        "shim must have triggered the dropped-reply path"
    );
    assert_eq!(reply["type"], "started");
    assert_eq!(reply["session"]["machine"], "studio");
    assert_eq!(reply["placed"]["machine"], "studio");
    assert_eq!(
        reply["placed"]["tried"].as_array().unwrap().len(),
        0,
        "reconciliation on the same machine must NOT record a fallback retry"
    );

    // Exactly 1 session exists on peer and 0 local sessions on hub!
    let peer_list = peer.call(json!({"op": "list"})).unwrap();
    assert_eq!(
        peer_list["sessions"].as_array().unwrap().len(),
        1,
        "launch receipt reconciliation must return the existing session, never spawn a duplicate"
    );
}

#[test]
fn end_to_end_resume_remote_stays_on_peer_and_resume_lead_refuses_local_only() {
    let hub_home = temp_home("e2e-res-hub");
    let peer_home = temp_home("e2e-res-peer");
    let local_proj = hub_home.join("repo");
    let remote_proj = peer_home.join("repo");
    fs::create_dir_all(&local_proj).unwrap();
    fs::create_dir_all(&remote_proj).unwrap();

    let peer = CoreProc::spawn(peer_home.clone(), "exit 1", None, None);
    let hub = CoreProc::spawn(hub_home.clone(), relay_shim(), None, Some(&peer.home));
    link_peer_and_map(&hub, "studio", &local_proj, &remote_proj, "auto");

    // 1. Start a remote session on `studio` and capture its `agent_session_id`.
    let started_rem = hub
        .call(json!({
            "op": "place_start",
            "machine": "studio",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "rem-orig",
                    "args": []
                }
            }
        }))
        .unwrap();
    assert_eq!(started_rem["session"]["machine"], "studio");
    let rem_agent_id = started_rem["session"]["agent_session_id"]
        .as_str()
        .expect("remote session must have agent_session_id")
        .to_string();

    // 2. Start a local session and name it project coordinator (`Lead`), capture its `agent_session_id`.
    let started_lead = hub
        .call(json!({
            "op": "place_start",
            "machine": "local",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "lead-orig",
                    "args": []
                }
            }
        }))
        .unwrap();
    let lead_id = started_lead["session"]["id"].as_str().unwrap().to_string();
    let lead_agent_id = started_lead["session"]["agent_session_id"]
        .as_str()
        .expect("lead session must have agent_session_id")
        .to_string();
    let canon_local = fs::canonicalize(&local_proj).unwrap();
    nunchiro_core::ledger::Ledger::open(&hub_home)
        .set_rule(&canon_local, |p| {
            p.coordinator = Some(lead_id.clone());
            Ok(())
        })
        .unwrap();

    // 3. Resuming the Lead conversation targeting `studio` MUST refuse with `local_only:`.
    let lead_resume_err = hub
        .call(json!({
            "op": "place_start",
            "machine": "studio",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "lead-resumed",
                    "args": [],
                    "resume": lead_agent_id
                }
            }
        }))
        .unwrap_err();
    assert!(
        lead_resume_err.starts_with("local_only: "),
        "resuming Lead conversation on peer must refuse local_only:, got: {lead_resume_err}"
    );

    // 4. Stop `studio` (goes offline), then resume remote conversation under `--machine auto`:
    //    MUST stay bound to `studio` and refuse `offline:`, NEVER move to This Mac!
    drop(peer);
    fs::write(
        hub_home.join("ssh"),
        "#!/bin/sh\necho 'ssh: connect to host studio port 22: Connection refused' >&2\nexit 255\n",
    )
    .unwrap();
    let rem_resume_err = hub
        .call(json!({
            "op": "place_start",
            "machine": "auto",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "rem-resumed",
                    "args": [],
                    "resume": rem_agent_id
                }
            }
        }))
        .unwrap_err();
    assert!(
        rem_resume_err.starts_with("offline: "),
        "resuming offline remote session under auto must refuse offline:, got: {rem_resume_err}"
    );

    // 5. Pin project `runs-on this`, start with `--machine auto` -> stays Local with rule `project_pinned`!
    assert_ok(&hub.cli(&["projects", "runs-on", local_proj.to_str().unwrap(), "this"]));
    let pinned_local = hub
        .call(json!({
            "op": "place_start",
            "machine": "auto",
            "needs": [],
            "start": {
                "op": "start",
                "session": {
                    "kind": "claude",
                    "project": local_proj,
                    "label": "pinned-this",
                    "args": []
                }
            }
        }))
        .unwrap();
    assert_eq!(pinned_local["placed"]["machine"], "local");
    assert_eq!(pinned_local["placed"]["rule"], "project_pinned");
}
