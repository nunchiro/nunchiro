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
    peer_bin: Option<PathBuf>,
    core: Option<Child>,
}

impl CoreProc {
    fn spawn_in(
        home: PathBuf,
        shim: &str,
        settings: Option<Value>,
        remote: Option<&PathBuf>,
    ) -> Self {
        Self::spawn_with_bins(
            PathBuf::from(env!("CARGO_BIN_EXE_nunchiro")),
            None,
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
        Self::spawn_with_bins(bin, None, home, shim, settings, remote)
    }

    fn spawn_with_bins(
        bin: PathBuf,
        peer_bin: Option<PathBuf>,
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
            peer_bin,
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
                .env("NUNCHIRO_BIN", self.peer_bin.as_ref().unwrap_or(&self.bin));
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
        "owner"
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
        if token == &session_token {
            // Read-only Request::Links is allowed for a local session caller.
            let links = h.call(Some(token), json!({"op": "links"})).unwrap();
            assert!(links["links"].is_array());
        } else {
            // Outside tokens (even full scope) cannot enumerate fleet links (window-only).
            assert!(
                h.call(Some(token), json!({"op": "links"})).is_err(),
                "outside token must be refused for Request::Links"
            );
        }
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

    // Resolve real older binary:
    // - If NUNCHIRO_OLD_BIN is set -> FAIL HARD if invalid/missing/not older (never silently skip!).
    // - Else when CI is unset -> check pinned pre-SP2c binary or ~/.local/bin/nunchiro.
    let explicit_old = std::env::var_os("NUNCHIRO_OLD_BIN").map(PathBuf::from);
    let is_older_bin = |bin: &Path| -> Result<bool, String> {
        if !bin.exists() {
            return Err(format!(
                "NUNCHIRO_OLD_BIN does not exist: {}",
                bin.display()
            ));
        }
        let out = home::git_env::scrubbed(bin)
            .arg("--help")
            .output()
            .map_err(|e| format!("failed to execute {}: {e}", bin.display()))?;
        if !out.status.success() {
            return Err(format!(
                "{} --help exited with {}",
                bin.display(),
                out.status
            ));
        }
        Ok(!String::from_utf8_lossy(&out.stdout).contains("nunchiro machines "))
    };
    let old_bin = if let Some(bin) = explicit_old {
        let older = is_older_bin(&bin).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            older,
            "NUNCHIRO_OLD_BIN={} is not an older pre-SP2c binary",
            bin.display()
        );
        Some(bin)
    } else if std::env::var_os("CI").is_none() {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".local/bin/nunchiro"))
            .filter(|p| is_older_bin(p).unwrap_or(false))
    } else {
        eprintln!("CI without NUNCHIRO_OLD_BIN: running deterministic v1-store checks only");
        None
    };

    if let Some(old_bin) = old_bin {
        // Part 1: Older binary as ORIGIN reading shared_home:
        //   - vps and narrowed must NOT appear, remote details/set refused, studio cap 8 preserved.
        //   - Old-origin writes (add_machine + machine_meta_set) survive new-core reload without widening ReadOnly!
        let old_origin =
            CoreProc::spawn_with_bin(old_bin.clone(), shared_home.clone(), "exit 1", None, None);
        let listed = old_origin
            .call(None, json!({"op": "machine_list"}))
            .unwrap();
        let rows = listed["machines"].as_array().unwrap();
        let names: Vec<&str> = rows.iter().filter_map(|m| m["machine"].as_str()).collect();
        assert!(!names.contains(&"vps"), "old origin widened vps: {names:?}");
        assert!(
            !names.contains(&"narrowed"),
            "old origin widened narrowed: {names:?}"
        );
        let studio_row = rows
            .iter()
            .find(|m| m["machine"] == "studio")
            .expect("old origin lost studio");
        assert_eq!(studio_row["max_workers"], 8, "old origin lost studio cap 8");
        assert!(
            old_origin
                .call(None, json!({"op": "machine_details", "alias": "vps"}))
                .is_err(),
            "old origin must not list vps"
        );
        assert!(
            old_origin
                .call(None, json!({"op": "machine_details", "alias": "narrowed"}))
                .is_err(),
            "old origin must not list narrowed"
        );

        // Old-origin writes followed by new-core reload round-trip.
        old_origin
            .call(
                None,
                json!({
                    "op": "add_machine",
                    "alias": "oldbox",
                    "host": "oldbox.local",
                    "user": null,
                    "port": null,
                    "replace": false
                }),
            )
            .unwrap();
        old_origin
            .call(
                None,
                json!({
                    "op": "machine_meta_set",
                    "target": {"kind": "alias", "alias": "studio"},
                    "role_note": "Edited on old",
                    "max_workers": 6
                }),
            )
            .unwrap();
        old_origin.stop_without_removing();

        // Reload shared_home on the NEW core: vps & narrowed stay ReadOnly, oldbox & studio edits survive!
        let new_reloaded = CoreProc::spawn_in(shared_home.clone(), "exit 1", None, None);
        let reloaded = new_reloaded
            .call(None, json!({"op": "machine_list"}))
            .unwrap();
        let reloaded_rows = reloaded["machines"].as_array().unwrap();
        for ro in ["vps", "narrowed"] {
            let row = reloaded_rows
                .iter()
                .find(|m| m["machine"] == ro)
                .unwrap_or_else(|| panic!("new core lost read-only machine {ro}"));
            assert_eq!(row["access"], "read-only", "{ro} widened after reload");
            assert!(!v1_stores_contain(&shared_home, ro));
        }
        let oldbox = reloaded_rows
            .iter()
            .find(|m| m["machine"] == "oldbox")
            .expect("old-origin added machine must survive reload");
        assert_eq!(oldbox["access"], "approval-required");
        let studio_reloaded = reloaded_rows
            .iter()
            .find(|m| m["machine"] == "studio")
            .expect("studio must survive reload");
        assert_eq!(studio_reloaded["role_note"], "Edited on old");
        assert_eq!(studio_reloaded["max_workers"], 6);
        drop(new_reloaded);

        // Part 2: Older binary as PEER behind a ReadOnly link from the new origin core:
        //   - Allowed read (`List`) succeeds with a real reply from `old_peer` over `relay_shim`!
        //   - Non-read mutations (`Close` and `Start`) are refused with `read_only_link:` BEFORE touching `old_peer`.
        let peer_home = home::short("pol-oldp");
        let old_peer =
            CoreProc::spawn_with_bin(old_bin.clone(), peer_home.clone(), "exit 1", None, None);
        let new_origin = CoreProc::spawn_with_bins(
            PathBuf::from(env!("CARGO_BIN_EXE_nunchiro")),
            Some(old_bin),
            home::short("pol-newo"),
            relay_shim(),
            None,
            Some(&peer_home),
        );
        assert_ok(&new_origin.cli(&["machines", "link", "oldpeer", "--access", "read-only"]));
        let list_reply = new_origin
            .call(
                None,
                json!({
                    "op": "remote",
                    "machine": "oldpeer",
                    "request": {"op": "list"}
                }),
            )
            .expect("allowed read (List) against real old peer must succeed");
        assert!(
            list_reply["sessions"].is_array(),
            "expected real List reply from old peer: {list_reply}"
        );
        for req in [
            json!({"op": "close", "id": "nonexistent"}),
            json!({"op": "start", "session": {"kind": "shell", "project": peer_home, "args": ["/bin/sh", "-c", "exit 0"]}}),
        ] {
            let err = new_origin
                .call(
                    None,
                    json!({
                        "op": "remote",
                        "machine": "oldpeer",
                        "request": req
                    }),
                )
                .unwrap_err();
            assert!(
                err.starts_with("read_only_link: "),
                "expected read_only_link refusal against old peer, got: {err}"
            );
        }
        drop(new_origin);
        drop(old_peer);
        return;
    }

    let _ = fs::remove_dir_all(&shared_home);
}

fn start_token_session(
    h: &CoreProc,
    kind: &str,
    project: &Path,
    extra_args: &[&str],
) -> (String, String) {
    let tok_file = h.home.join(format!(
        "tok-{}.txt",
        project.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = fs::remove_file(&tok_file);
    let session = if kind == "shell" {
        let script = format!("printf '%s' \"$NUNCHIRO_TOKEN\" > {:?}; exec cat", tok_file);
        json!({
            "kind": "shell",
            "project": project,
            "args": ["/bin/sh", "-c", script]
        })
    } else {
        json!({
            "kind": kind,
            "project": project,
            "args": extra_args
        })
    };
    let started = h
        .call(None, json!({"op": "start", "session": session}))
        .unwrap();
    let sid = started["session"]["id"].as_str().unwrap().to_string();
    let token = if kind == "shell" {
        home::wait_for("shell session token", Duration::from_secs(10), || {
            fs::read_to_string(&tok_file)
                .ok()
                .is_some_and(|s| !s.trim().is_empty())
        });
        fs::read_to_string(&tok_file).unwrap().trim().to_string()
    } else {
        let mut found = String::new();
        home::wait_for("claude session token", Duration::from_secs(10), || {
            let Ok(out) = h.call(
                None,
                json!({"op": "agent_read", "id": sid, "source": "screen", "lines": 40}),
            ) else {
                return false;
            };
            let text = out["text"].as_str().unwrap_or("");
            if let Some(line) = text.lines().find_map(|l| l.strip_prefix("TOKEN:"))
                && !line.trim().is_empty()
            {
                found = line.trim().to_string();
                return true;
            }
            false
        });
        found
    };
    (sid, token)
}

#[test]
fn propose_raises_needs_you_card_and_writes_nothing_until_approved() {
    let h = CoreProc::spawn_in(home::short("pol-prop"), "exit 1", None, None);
    let proj = h.home.join("proj");
    fs::create_dir_all(&proj).unwrap();

    // 1. ALL outside tokens (read, trigger, supervised, full) MUST be refused!
    for scope in ["read", "trigger", "supervised", "full"] {
        let tok_reply = h
            .call(
                None,
                json!({"op": "token_create", "scope": scope, "project": proj}),
            )
            .unwrap();
        let outside_tok = tok_reply["secret"].as_str().unwrap();
        let err = h
            .call(
                Some(outside_tok),
                json!({
                    "op": "machine_policy",
                    "action": {
                        "op": "propose",
                        "target": {"kind": "this_mac"},
                        "max_workers": 6,
                        "reason": "Outside token attempt"
                    }
                }),
            )
            .unwrap_err();
        assert!(
            err.contains("token") || err.contains("scope") || err.contains("not allowed"),
            "outside {scope} token must be refused with explicit token/scope error, got: {err}"
        );
    }

    // 2. Non-Lead worker session MUST be refused!
    let (_worker_id, worker_token) = start_token_session(&h, "shell", &proj, &[]);
    let worker_err = h
        .call(
            Some(&worker_token),
            json!({
                "op": "machine_policy",
                "action": {
                    "op": "propose",
                    "target": {"kind": "this_mac"},
                    "max_workers": 6,
                    "reason": "Worker attempt"
                }
            }),
        )
        .unwrap_err();
    assert!(
        worker_err.contains("lead"),
        "non-lead worker must be refused: {worker_err}"
    );

    // 3. Locked Home/Chief seat MUST be refused (ticket 1002 seat lock)!
    let home_folder = h.home.join("team/home");
    fs::create_dir_all(&home_folder).unwrap();
    let (_home_id, home_token) =
        start_token_session(&h, "claude", &home_folder, &["--fixture-print-token"]);
    let locked_err = h
        .call(
            Some(&home_token),
            json!({
                "op": "machine_policy",
                "action": {
                    "op": "propose",
                    "target": {"kind": "this_mac"},
                    "max_workers": 6,
                    "reason": "Locked home seat attempt"
                }
            }),
        )
        .unwrap_err();
    assert!(
        locked_err.contains("seat lock") || locked_err.contains("chief of staff"),
        "locked home seat must be refused: {locked_err}"
    );

    // 4. Real running Project Lead seat (named coordinator for `proj`):
    let (lead_id, lead_token) =
        start_token_session(&h, "claude", &proj, &["--fixture-print-token"]);
    h.call(
        None,
        json!({
            "op": "task",
            "operation": "coordinator",
            "project": proj,
            "text": lead_id
        }),
    )
    .unwrap();

    // Carbon S3: Lead cannot bundle fleet_runs_on inside a machine proposal.
    let fleet_err = h
        .call(
            Some(&lead_token),
            json!({
                "op": "machine_policy",
                "action": {
                    "op": "propose",
                    "target": {"kind": "this_mac"},
                    "fleet_runs_on": "any",
                    "reason": "Try fleet toggle"
                }
            }),
        )
        .unwrap_err();
    assert!(
        fleet_err.contains("fleet-wide"),
        "fleet_runs_on must be refused in propose: {fleet_err}"
    );

    // Valid Lead proposal succeeds, writes NOTHING until approved!
    let out = h.cli_env(
        &[
            "machines",
            "propose",
            "this",
            "--max-workers",
            "6",
            "--placement",
            "avoid",
            "--role-note",
            "Laptop\u{E0041}quiet",
            "--reason",
            "Heavy local builds",
        ],
        &[("NUNCHIRO_TOKEN", &lead_token)],
    );
    let stdout = assert_ok(&out);
    assert!(stdout.contains("proposed"), "{stdout}");

    // Nothing written to machine-meta.v2.json yet!
    assert!(
        !h.home.join("machine-meta.v2.json").exists(),
        "propose must not write policy before owner approval"
    );

    // Exactly one Needs you card exists in snapshot, with invisible Unicode stripped.
    let snap = h.call(None, json!({"op": "snapshot"})).unwrap();
    let owner_items = snap["owner_decisions"].as_array().unwrap();
    let card = owner_items
        .iter()
        .find(|d| d["owner"]["type"] == "machine_policy")
        .expect("expected machine_policy Needs you card");
    assert_eq!(card["owner"]["patch"]["role_note"], "Laptopquiet");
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
    assert_eq!(v2["this_machine"]["role_note"], "Laptopquiet");

    // R2 MUST-FIX 1a: U+00A0 / private-use chars in role_note must NEVER expand via `{:?}`
    // and hide later fields (max_workers, placement) from the owner card summary.
    let nbsp_note = format!("a{}b", "\u{00A0}".repeat(78));
    let nbsp_reply = h
        .call(
            Some(&lead_token),
            json!({
                "op": "machine_policy",
                "action": {
                    "op": "propose",
                    "target": {"kind": "this_mac"},
                    "role_note": nbsp_note,
                    "max_workers": 12,
                    "placement": "normal",
                    "reason": "Keep all fields visible"
                }
            }),
        )
        .unwrap();
    let nbsp_item = nbsp_reply["item"].as_str().unwrap();
    let snap2 = h.call(None, json!({"op": "snapshot"})).unwrap();
    let nbsp_card = snap2["owner_decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"].as_str() == Some(nbsp_item))
        .expect("expected nbsp proposal card");
    let nbsp_summary = nbsp_card["owner"]["summary"].as_str().unwrap();
    assert!(
        nbsp_summary.contains("max_workers=12") && nbsp_summary.contains("placement=normal"),
        "card summary must show all proposed fields without truncation: {nbsp_summary}"
    );
    assert!(
        !nbsp_summary.contains("\\u{"),
        "role_note must not be Debug-escaped: {nbsp_summary}"
    );

    // R2 MUST-FIX 1b: Overlong proposal (max role_note + max labels_add) MUST be refused,
    // NEVER silently truncated on the card while applying the full patch.
    let big_labels: Vec<String> = (0..16)
        .map(|i| format!("gpu-cluster-node-label-item-{i:02}"))
        .collect();
    let too_long_err = h
        .call(
            Some(&lead_token),
            json!({
                "op": "machine_policy",
                "action": {
                    "op": "propose",
                    "target": {"kind": "this_mac"},
                    "role_note": "x".repeat(80),
                    "labels_add": big_labels,
                    "max_workers": 64,
                    "reason": "Too big for one card"
                }
            }),
        )
        .unwrap_err();
    assert!(
        too_long_err.contains("exceeds") || too_long_err.contains("summary"),
        "overlong proposal must be refused, not truncated: {too_long_err}"
    );
}

#[test]
fn unlink_read_only_with_running_peer_sessions_succeeds() {
    let peer_home = home::short("pol-urp");
    let peer = CoreProc::spawn_in(peer_home.clone(), "exit 1", None, None);
    let proj = peer_home.join("repo");
    fs::create_dir_all(&proj).unwrap();
    let started = peer
        .call(
            None,
            json!({
                "op": "start",
                "session": {
                    "kind": "shell",
                    "project": proj,
                    "args": ["/bin/sh", "-c", "exec cat"]
                }
            }),
        )
        .unwrap();
    let peer_sid = started["session"]["id"].as_str().unwrap().to_string();

    let origin = CoreProc::spawn_in(home::short("pol-uro"), relay_shim(), None, Some(&peer_home));
    assert_ok(&origin.cli(&["machines", "link", "vps", "--access", "read-only"]));

    // Populate the origin's remote session cache so it observes the peer's Running session.
    home::wait_for(
        "read-only peer running session cached",
        Duration::from_secs(10),
        || {
            let Ok(snap) = origin.call(None, json!({"op": "snapshot"})) else {
                return false;
            };
            snap["sessions"].as_array().is_some_and(|arr| {
                arr.iter().any(|row| {
                    row["machine"].as_str() == Some("vps")
                        && row["state"].as_str() == Some("running")
                })
            })
        },
    );

    // Spec §5.11: `machines unlink` MUST succeed while sessions run on the peer,
    // and sessions on the peer MUST keep running after unlink.
    assert_ok(&origin.cli(&["machines", "unlink", "vps"]));

    let list = peer.call(None, json!({"op": "list"})).unwrap();
    assert!(
        list["sessions"].as_array().is_some_and(|arr| {
            arr.iter().any(|row| {
                row["id"].as_str() == Some(peer_sid.as_str())
                    && row["state"].as_str() == Some("running")
            })
        }),
        "peer session must keep running after unlink: {list}"
    );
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
