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
    fn spawn_in(
        home: PathBuf,
        shim: &str,
        settings: Option<Value>,
        remote: Option<&PathBuf>,
    ) -> Self {
        Self::spawn_with_bin(
            PathBuf::from(env!("CARGO_BIN_EXE_nunchiro")),
            home,
            shim,
            settings,
            remote,
        )
    }

    fn spawn_with_bin(
        bin: PathBuf,
        home: PathBuf,
        shim: &str,
        settings: Option<Value>,
        remote: Option<&PathBuf>,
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
            bin,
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
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdout(Stdio::null());
        let child = command.spawn().unwrap();
        self.core = Some(child);
        home::wait_for("core to bind socket", Duration::from_secs(30), || {
            std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).is_ok()
        });
    }

    fn cli(&self, args: &[&str]) -> std::process::Output {
        self.cli_env(args, &[])
    }

    fn cli_env(&self, args: &[&str], extra: &[(&str, &str)]) -> std::process::Output {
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
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .envs(extra.iter().copied())
            .output()
            .unwrap()
    }

    fn stop_without_removing(mut self) {
        let _ = self.cli(&["serve", "stop", "--yes"]);
        if let Some(mut child) = self.core.take() {
            home::wait_for("core to stop", Duration::from_secs(10), || {
                child.try_wait().unwrap().is_some()
            });
            let _ = child.kill();
            let _ = child.wait();
        }
        std::mem::forget(self);
    }

    fn call(&self, token: Option<&str>, request: Value) -> Result<Value, String> {
        use std::io::{BufRead, BufReader, Write};
        let owner = fs::read_to_string(self.home.join("core.token")).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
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

fn v1_stores_contain(home: &Path, alias: &str) -> bool {
    if let Ok(raw) = fs::read_to_string(home.join("machines.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && v["machines"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|x| x.as_str() == Some(alias)))
    {
        return true;
    }
    if let Ok(raw) = fs::read_to_string(home.join("settings.json"))
        && let Ok(v) = serde_json::from_str::<Value>(&raw)
        && v["machines"].get(alias).is_some()
    {
        return true;
    }
    false
}

#[test]
fn read_only_machine_is_absent_from_v1_stores() {
    let h = CoreProc::spawn_in(home::short("pol-ro"), "exit 1", None, None);
    assert_ok(&h.cli(&["machines", "link", "vps", "--access", "read-only"]));
    assert!(
        !v1_stores_contain(&h.home, "vps"),
        "read-only machine must be absent from both machines.json and settings.json"
    );
    let v2: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v2.json")).unwrap())
            .unwrap();
    assert!(v2["machines"]["vps"]["read_only"].is_object());

    // Narrowing an existing writable link to read-only must remove it from both v1 stores.
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
    assert!(v1_stores_contain(&h.home, "studio"));
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "read-only"]));
    assert!(
        !v1_stores_contain(&h.home, "studio"),
        "narrowed read-only machine must be removed from both v1 granting stores"
    );
    let v1_meta: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v1.json")).unwrap())
            .unwrap();
    assert!(v1_meta["machines"].get("vps").is_none());
    assert!(v1_meta["machines"].get("studio").is_none());
}

#[test]
fn legacy_machines_page_cannot_widen_read_only() {
    let h = CoreProc::spawn_in(home::short("pol-leg"), "exit 1", None, None);
    assert_ok(&h.cli(&["machines", "link", "vps", "--access", "read-only"]));

    // Legacy MachineDetails must not expose the read-only link as a writable row.
    let details = h
        .call(None, json!({"op": "machine_details", "alias": null}))
        .unwrap();
    assert!(
        !details["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["machine"] == "vps"),
        "legacy machine_details must not list read-only link: {details}"
    );

    // Legacy MachineSet and AddMachine must refuse to widen or overwrite a read-only link.
    let set_err = h
        .call(
            None,
            json!({"op": "machine_set", "alias": "vps", "access": "approval-required"}),
        )
        .unwrap_err();
    assert!(
        set_err.contains("read") || set_err.contains("not listed"),
        "unexpected set_err: {set_err}"
    );
    let add_err = h
        .call(
            None,
            json!({"op": "add_machine", "alias": "vps", "host": "vps.local", "user": null, "port": null, "replace": false}),
        )
        .unwrap_err();
    assert!(
        add_err.contains("read-only") || add_err.contains("read_only"),
        "unexpected add_err: {add_err}"
    );
    assert!(!v1_stores_contain(&h.home, "vps"));
}

#[test]
fn remote_origin_link_is_read_only_here() {
    let h = CoreProc::spawn_in(home::short("pol-remorig"), "exit 1", None, None);
    let out = h.cli(&[
        "machines", "link", "studio", "--from", "macbook", "--access", "manual",
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Change this link on macbook"),
        "expected remote-origin guidance, got: {stderr}"
    );
    let unlink_out = h.cli(&["machines", "unlink", "studio", "--from", "macbook"]);
    assert!(!unlink_out.status.success());
    let unlink_err = String::from_utf8_lossy(&unlink_out.stderr);
    assert!(
        unlink_err.contains("Change this link on macbook"),
        "expected remote-origin guidance on unlink, got: {unlink_err}"
    );
}

#[test]
fn auto_map_needs_exactly_one_match() {
    let h = CoreProc::spawn_in(home::short("pol-am1"), "exit 1", None, None);
    let p_one = h.home.join("proj-one");
    let p_two = h.home.join("proj-two");
    let p_zero = h.home.join("proj-zero");
    fs::create_dir_all(&p_one).unwrap();
    fs::create_dir_all(&p_two).unwrap();
    fs::create_dir_all(&p_zero).unwrap();

    h.call(
        None,
        json!({
            "op": "machine_policy",
            "action": {
                "op": "link",
                "to": "studio",
                "access": "approval-required",
                "preview_folders": {
                    p_one.to_str().unwrap(): ["/remote/proj-one"],
                    p_two.to_str().unwrap(): ["/remote/a/proj-two", "/remote/b/proj-two"],
                    p_zero.to_str().unwrap(): []
                }
            }
        }),
    )
    .unwrap();

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("settings.json")).unwrap()).unwrap();
    let mapped = settings["machines"]["studio"]["projects"]
        .as_object()
        .unwrap();
    assert_eq!(
        mapped.len(),
        1,
        "only exact single match should be mapped: {mapped:?}"
    );
    assert_eq!(
        mapped.get(p_one.to_str().unwrap()).and_then(Value::as_str),
        Some("/remote/proj-one")
    );
    assert!(!mapped.contains_key(p_two.to_str().unwrap()));
    assert!(!mapped.contains_key(p_zero.to_str().unwrap()));
}

#[test]
fn auto_map_happens_only_at_link_time() {
    let h = CoreProc::spawn_in(home::short("pol-amtime"), "exit 1", None, None);
    let p_later = h.home.join("proj-later");
    fs::create_dir_all(&p_later).unwrap();

    // Interim CLI link has no check block -> maps 0 folders.
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
    // Subsequent link edit passing preview_folders must NOT auto-map.
    h.call(
        None,
        json!({
            "op": "machine_policy",
            "action": {
                "op": "link",
                "to": "studio",
                "access": "auto-accept-edits",
                "preview_folders": {
                    p_later.to_str().unwrap(): ["/remote/proj-later"]
                }
            }
        }),
    )
    .unwrap();

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("settings.json")).unwrap()).unwrap();
    let mapped = settings["machines"]["studio"]["projects"]
        .as_object()
        .unwrap();
    assert!(
        mapped.is_empty(),
        "editing an existing link must never auto-map folders: {mapped:?}"
    );
}

#[test]
fn excluded_folder_is_never_remapped() {
    let h = CoreProc::spawn_in(home::short("pol-excl"), "exit 1", None, None);
    let proj = h.home.join("proj-excl");
    fs::create_dir_all(&proj).unwrap();

    // Link with single-match preview -> auto-mapped.
    h.call(
        None,
        json!({
            "op": "machine_policy",
            "action": {
                "op": "link",
                "to": "studio",
                "access": "approval-required",
                "preview_folders": {
                    proj.to_str().unwrap(): ["/remote/proj-excl"]
                }
            }
        }),
    )
    .unwrap();

    // Owner removes the folder -> writes Excluded tombstone.
    assert_ok(&h.cli(&[
        "projects",
        "folders",
        proj.to_str().unwrap(),
        "--remove",
        "studio",
    ]));
    let v2: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v2.json")).unwrap())
            .unwrap();
    assert_eq!(
        v2["machines"]["studio"]["folders"][proj.to_str().unwrap()]["source"],
        "excluded"
    );

    // Narrow and widen or re-link with preview must NOT re-map an excluded tombstone.
    h.call(
        None,
        json!({
            "op": "machine_policy",
            "action": {
                "op": "link",
                "to": "studio",
                "access": "read-only"
            }
        }),
    )
    .unwrap();
    h.call(
        None,
        json!({
            "op": "machine_policy",
            "action": {
                "op": "link",
                "to": "studio",
                "access": "approval-required",
                "preview_folders": {
                    proj.to_str().unwrap(): ["/remote/proj-excl"]
                }
            }
        }),
    )
    .unwrap();
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("settings.json")).unwrap()).unwrap();
    assert!(
        settings["machines"]["studio"]["projects"]
            .get(proj.to_str().unwrap())
            .is_none(),
        "excluded tombstone must prevent auto-remap"
    );

    // Manual Choose clears the tombstone.
    assert_ok(&h.cli(&[
        "projects",
        "folders",
        proj.to_str().unwrap(),
        "--set",
        "studio=/remote/proj-excl",
    ]));
    let v2_after: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v2.json")).unwrap())
            .unwrap();
    assert_eq!(
        v2_after["machines"]["studio"]["folders"][proj.to_str().unwrap()]["source"],
        "manual"
    );
}

#[test]
fn v1_meta_is_still_written_for_downgrade() {
    let h = CoreProc::spawn_in(home::short("pol-v1"), "exit 1", None, None);
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
    assert_ok(&h.cli(&[
        "machines",
        "set",
        "studio",
        "--max-workers",
        "12",
        "--role-note",
        "Build box",
    ]));
    let v1: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v1.json")).unwrap())
            .unwrap();
    assert_eq!(v1["version"], 1);
    assert_eq!(v1["machines"]["studio"]["role_note"], "Build box");
    assert_eq!(v1["machines"]["studio"]["max_workers"], 12);
}

#[test]
fn read_only_machine_is_not_in_fleet_totals() {
    let h = CoreProc::spawn_in(home::short("pol-tot"), "exit 1", None, None);
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
    assert_ok(&h.cli(&["machines", "set", "studio", "--max-workers", "8"]));
    assert_ok(&h.cli(&["machines", "link", "vps", "--access", "read-only"]));
    assert_ok(&h.cli(&["machines", "set", "this", "--max-workers", "4"]));

    let list = h.call(None, json!({"op": "machine_list"})).unwrap();
    assert_eq!(list["totals"]["writable_machines"], 2); // This Mac + studio
    assert_eq!(list["totals"]["read_only_machines"], 1); // vps
    assert_eq!(list["totals"]["capacity"], 12); // 4 + 8, excluding vps
}

#[test]
fn session_cannot_write_policy_or_links() {
    let h = CoreProc::spawn_in(home::short("pol-sess"), "exit 1", None, None);
    let proj = h.home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let tok_file = h.home.join("sess.tok");
    let script = format!("printf '%s' \"$NUNCHIRO_TOKEN\" > {:?}; exec cat", tok_file);
    h.call(
        None,
        json!({
            "op": "start",
            "session": {
                "kind": "shell",
                "project": proj,
                "args": ["/bin/sh", "-c", script]
            }
        }),
    )
    .unwrap();
    home::wait_for("session token", Duration::from_secs(5), || {
        fs::read_to_string(&tok_file)
            .ok()
            .is_some_and(|s| !s.trim().is_empty())
    });
    let session_token = fs::read_to_string(&tok_file).unwrap().trim().to_string();
    let tok_reply = h
        .call(None, json!({"op": "token_create", "scope": "full"}))
        .unwrap();
    let full_token = tok_reply["secret"].as_str().unwrap().to_string();

    for token in [&session_token, &full_token] {
        for req in [
            json!({"op": "machine_policy", "action": {"op": "link", "to": "vps", "access": "manual"}}),
            json!({"op": "machine_policy", "action": {"op": "unlink", "to": "vps"}}),
            json!({"op": "machine_policy", "action": {"op": "set", "target": {"kind": "this_mac"}, "max_workers": 2}}),
            json!({"op": "machine_policy", "action": {"op": "when", "target": {"kind": "this_mac"}, "action": {"op": "reset"}}}),
            json!({"op": "machine_policy", "action": {"op": "folder_set", "machine": "studio", "project": proj, "remote_path": "/r/p"}}),
        ] {
            assert!(
                h.call(Some(token), req.clone()).is_err(),
                "non-owner caller must be refused for {req}"
            );
        }
        // Read-only Request::Links is allowed for a session caller (and unscoped full token).
        let links = h.call(Some(token), json!({"op": "links"})).unwrap();
        assert!(links["links"].is_array());
    }
}

#[test]
fn old_binary_never_widens_read_only() {
    // Prepare a home with a ReadOnly link ("vps") and a narrowed-to-ReadOnly link ("narrowed"),
    // plus a writable link ("studio") with cap 8.
    let shared_home = home::short("pol-old");
    {
        let h = CoreProc::spawn_in(shared_home.clone(), "exit 1", None, None);
        assert_ok(&h.cli(&["machines", "link", "vps", "--access", "read-only"]));
        assert_ok(&h.cli(&["machines", "link", "narrowed", "--access", "auto"]));
        assert_ok(&h.cli(&["machines", "link", "narrowed", "--access", "read-only"]));
        assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
        assert_ok(&h.cli(&["machines", "set", "studio", "--max-workers", "8"]));
        // Keep shared_home on disk for the older binary check by stopping core cleanly first.
        h.stop_without_removing();
    }

    // Always verify strict v1 store files directly (runs everywhere, including CI without cached old bin).
    assert!(!v1_stores_contain(&shared_home, "vps"));
    assert!(!v1_stores_contain(&shared_home, "narrowed"));
    assert!(v1_stores_contain(&shared_home, "studio"));

    // When a real older binary is available (NUNCHIRO_OLD_BIN or installed ~/.local/bin/nunchiro
    // with an older version), run it as BOTH origin and peer in isolated temp homes.
    let candidate = std::env::var_os("NUNCHIRO_OLD_BIN")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".local/bin/nunchiro"))
                .filter(|p| p.exists())
        });
    if let Some(old_bin) = candidate {
        let help_out = home::git_env::scrubbed(&old_bin).arg("--help").output();
        let is_older = help_out.ok().is_some_and(|o| {
            o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("nunchiro machines ")
        });
        if is_older {
            // 1. Older binary as ORIGIN reading shared_home: vps and narrowed must NOT appear.
            let old_origin = CoreProc::spawn_with_bin(
                old_bin.clone(),
                shared_home.clone(),
                "exit 1",
                None,
                None,
            );
            let listed = old_origin
                .call(None, json!({"op": "machine_list"}))
                .unwrap();
            let names: Vec<&str> = listed["machines"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|m| m["machine"].as_str())
                .collect();
            assert!(!names.contains(&"vps"), "old origin widened vps: {names:?}");
            assert!(
                !names.contains(&"narrowed"),
                "old origin widened narrowed: {names:?}"
            );
            assert!(
                names.contains(&"studio"),
                "old origin lost studio: {names:?}"
            );
            drop(old_origin);

            // 2. Older binary as PEER behind a ReadOnly link from the new origin core:
            //    non-read request is refused with read_only_link BEFORE touching the older peer.
            let peer_home = home::short("pol-oldp");
            let old_peer =
                CoreProc::spawn_with_bin(old_bin, peer_home.clone(), "exit 1", None, None);
            let new_origin = CoreProc::spawn_in(
                home::short("pol-newo"),
                relay_shim(),
                None,
                Some(&peer_home),
            );
            assert_ok(&new_origin.cli(&["machines", "link", "oldpeer", "--access", "read-only"]));
            let err = new_origin
                .call(
                    None,
                    json!({
                        "op": "remote",
                        "machine": "oldpeer",
                        "request": {"op": "close", "id": "nonexistent"}
                    }),
                )
                .unwrap_err();
            assert!(
                err.starts_with("read_only_link: "),
                "expected read_only_link refusal against old peer, got: {err}"
            );
            drop(new_origin);
            drop(old_peer);
            return;
        }
    }

    let _ = fs::remove_dir_all(&shared_home);
}

#[test]
fn propose_raises_needs_you_card_and_writes_nothing_until_approved() {
    let h = CoreProc::spawn_in(home::short("pol-prop"), "exit 1", None, None);
    let proj = h.home.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let tok_reply = h
        .call(
            None,
            json!({"op": "token_create", "scope": "full", "project": proj}),
        )
        .unwrap();
    let session_token = tok_reply["secret"].as_str().unwrap().to_string();

    let out = h.cli_env(
        &[
            "machines",
            "propose",
            "this",
            "--max-workers",
            "6",
            "--placement",
            "avoid",
            "--reason",
            "Heavy local builds",
        ],
        &[("NUNCHIRO_TOKEN", &session_token)],
    );
    let stdout = assert_ok(&out);
    assert!(stdout.contains("proposed"), "{stdout}");

    // Nothing written to machine-meta.v2.json yet!
    assert!(
        !h.home.join("machine-meta.v2.json").exists(),
        "propose must not write policy before owner approval"
    );

    // Exactly one Needs you card exists in snapshot.
    let snap = h.call(None, json!({"op": "snapshot"})).unwrap();
    let owner_items = snap["owner_decisions"].as_array().unwrap();
    let card = owner_items
        .iter()
        .find(|d| d["owner"]["type"] == "machine_policy")
        .expect("expected machine_policy Needs you card");
    let card_id = card["id"].as_str().unwrap();

    // Owner approves the card -> policy is now written.
    h.call(
        None,
        json!({"op": "answer", "item": card_id, "answer": {"type": "allow_once"}, "confirmed": true}),
    )
    .unwrap();
    let v2: Value =
        serde_json::from_str(&fs::read_to_string(h.home.join("machine-meta.v2.json")).unwrap())
            .unwrap();
    assert_eq!(v2["this_machine"]["max_workers"], 6);
    assert_eq!(v2["this_machine"]["placement"], "avoid");
}

#[test]
fn projects_runs_on_and_place_needs_persist() {
    let h = CoreProc::spawn_in(home::short("pol-ro-p"), "exit 1", None, None);
    let proj = h.home.join("repo");
    fs::create_dir_all(&proj).unwrap();
    assert_ok(&h.cli(&["machines", "link", "studio", "--access", "manual"]));
    assert_ok(&h.cli(&["machines", "link", "vps", "--access", "read-only"]));

    // Pinning to a machine without a mapped folder must fail closed.
    let no_folder = h.cli(&["projects", "runs-on", proj.to_str().unwrap(), "studio"]);
    assert!(!no_folder.status.success());

    // Pinning to a read-only machine must fail closed with read_only_link.
    let ro_out = h.cli(&["projects", "runs-on", proj.to_str().unwrap(), "vps"]);
    assert!(!ro_out.status.success());
    assert!(String::from_utf8_lossy(&ro_out.stderr).contains("read_only_link"));

    // Map folder manually, then pin runs-on studio -> succeeds.
    assert_ok(&h.cli(&[
        "projects",
        "folders",
        proj.to_str().unwrap(),
        "--set",
        "studio=/remote/repo",
    ]));
    assert_ok(&h.cli(&["projects", "runs-on", proj.to_str().unwrap(), "studio"]));

    // Switch to `any` and set `needs`.
    assert_ok(&h.cli(&["projects", "runs-on", proj.to_str().unwrap(), "any"]));
    h.call(
        None,
        json!({
            "op": "task",
            "operation": "needs",
            "project": proj,
            "text": "os:macos,label:gpu"
        }),
    )
    .unwrap();

    let list = h
        .call(
            None,
            json!({"op": "task", "operation": "list", "project": proj}),
        )
        .unwrap();
    assert_eq!(list["place"]["runs_on"], "any");
    assert_eq!(list["place"]["needs"], json!(["label:gpu", "os:macos"]));
}
