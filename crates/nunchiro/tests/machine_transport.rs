#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
struct Harness {
    remote_home: Option<PathBuf>,
    home: PathBuf,
    core: Child,
}
impl Harness {
    fn new(shim: &str) -> Self {
        Self::configured(shim, None, None)
    }
    fn configured(shim: &str, settings: Option<Value>, remote: Option<&PathBuf>) -> Self {
        Self::with_env(shim, settings, remote, &[])
    }
    fn with_env(
        shim: &str,
        settings: Option<Value>,
        remote: Option<&PathBuf>,
        env: &[(&str, &str)],
    ) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let home = home::short("machine");
        let ssh = home.join("ssh");
        fs::write(&ssh, format!("#!/bin/sh\n{shim}\n")).unwrap();
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
        if let Some(settings) = settings {
            fs::write(home.join("settings.json"), settings.to_string()).unwrap();
        }
        let mut command = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        if let Some(remote) = remote {
            command
                .env("NUNCHIRO_FAKE_REMOTE_HOME", remote)
                .env("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro"));
        }
        command
            .env("CLAUDE_CONFIG_DIR", home.join("claude-data"))
            .env("CODEX_HOME", home.join("codex-data"))
            .env("ZDOTDIR", &home)
            .env(
                "PATH",
                format!(
                    "{}/tests/fixtures/agent-cli:{}",
                    env!("CARGO_MANIFEST_DIR"),
                    std::env::var("PATH").unwrap()
                ),
            );
        command.envs(env.iter().copied());
        let core = command
            .arg("serve")
            .env("NUNCHIRO_HOME", &home)
            .env("NUNCHIRO_SSH", ssh)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let h = Self {
            home,
            core,
            remote_home: remote.cloned(),
        };
        let until = Instant::now() + Duration::from_secs(30);
        while std::os::unix::net::UnixStream::connect(h.home.join("core.sock")).is_err() {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(20));
        }
        h
    }
    fn cli(&self, args: &[&str]) -> std::process::Output {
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
            .output()
            .unwrap()
    }
    fn call(&self, token: Option<&str>, request: Value) -> Result<Value, String> {
        use std::io::{BufRead, BufReader, Write};
        let owner = fs::read_to_string(self.home.join("core.token")).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(self.home.join("core.sock")).unwrap();
        let op = match request["op"].as_str() {
            Some("remote") => request["request"]["op"].as_str(),
            op => op,
        };
        // Match production START_REPLY_WAIT for starts so remote starts after a restart do not WouldBlock under load,
        // while keeping the 15 s REPLY_WAIT on ordinary requests so slow snapshot/read/close regressions still fail.
        let timeout = if op == Some("start") {
            Duration::from_secs(120)
        } else {
            Duration::from_secs(15)
        };
        s.set_read_timeout(Some(timeout)).unwrap();
        writeln!(
            s,
            "{}",
            json!({"token":token.unwrap_or(&owner),"request":request})
        )
        .unwrap();
        let mut reader = BufReader::new(s);
        let mut line = String::new();
        loop {
            match reader.read_line(&mut line) {
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => panic!("core socket read failed for {request}: {e}"),
            }
        }
        serde_json::from_str(&line).unwrap()
    }
}
impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.cli(&["serve", "stop", "--yes"]);
        let until = Instant::now() + Duration::from_secs(5);
        while self.core.try_wait().unwrap().is_none() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.core.kill();
        let _ = self.core.wait();
        let _ = fs::remove_dir_all(&self.home);
        // Where a core on its own home makes its worktrees: beside the home.
        let mut beside = self.home.clone().into_os_string();
        beside.push("-worktrees");
        let _ = fs::remove_dir_all(beside);
    }
}
#[test]
fn ssh_unreachable_is_clear_and_local_core_keeps_serving() {
    let h = Harness::new("echo 'connection refused' >&2; exit 255");
    let out = h.cli(&["machine", "status", "missing"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["machines"][0]["status"], "unreachable");
    assert!(
        v["machines"][0]["error"]
            .as_str()
            .unwrap()
            .contains("connection refused")
    );
    assert!(h.cli(&["snapshot", "--json"]).status.success());
}
#[test]
fn machine_status_reports_version_mismatch() {
    let h = Harness::new("echo 'version mismatch: remote nunchiro 9.9.9' >&2; exit 42");
    let out = h.cli(&["machine", "status", "old"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["machines"][0]["status"], "version_mismatch");
}

/// The scenario's fake ssh behind switches in this Mac's home: `down` (no connection), `fail-list` and `hold-list` (a
/// request for the list fails, or waits), `lose-start` (a start is applied and its reply lost), and `host-<name>`: the
/// home of the core that a saved host name reaches.
fn switched_shim() -> String {
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/scenario/fake-ssh");
    r#"d=$(dirname "$0")
if [ -e "$d/down" ]; then echo 'connection refused' >&2; exit 255; fi
while :; do
    case "$2" in
    HostName=*) NUNCHIRO_FAKE_REMOTE_HOME=$(cat "$d/host-${2#HostName=}"); shift 2 ;;
    User=* | Port=*) shift 2 ;;
    *) break ;;
    esac
done
case "$*" in *--stream*) exec 'FAKE' "$@" ;; esac
r=$(mktemp "$d/sent.XXXXXX")
cat > "$r"
if grep -q '"op":"list"' "$r"; then
    echo list >> "$d/asked"
    if [ -e "$d/fail-list" ]; then echo 'connection refused' >&2; exit 255; fi
    while [ -e "$d/hold-list" ]; do sleep 0.02; done
fi
if [ -e "$d/lose-start" ] && grep -q '"op":"start"' "$r"; then
    'FAKE' "$@" < "$r" > /dev/null
    echo 'connection lost' >&2
    exit 255
fi
exec 'FAKE' "$@" < "$r""#
        .replace("'FAKE'", &format!("'{}'", fake.display()))
}
struct Pair {
    local: Harness,
    remote: Harness,
    project: PathBuf,
}
impl Pair {
    fn new() -> Self {
        Self::remote_env(&[])
    }
    /// A pair whose other Mac's core runs with `env`.
    fn remote_env(env: &[(&str, &str)]) -> Self {
        let remote = Harness::with_env("exit 255", None, None, env);
        let project = remote.home.join("한국 프로젝트");
        fs::create_dir(&project).unwrap();
        // The other Mac's Codex lists the project: a Codex seat there takes its first message at once.
        home::codex_lists(&remote.home.join("codex-data"), &project);
        let local_project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap();
        let settings =
            json!({"machines":{"other":{"projects":{local_project.to_str().unwrap():project}}}});
        let local = Harness::configured(&switched_shim(), Some(settings), Some(&remote.home));
        Self {
            local,
            remote,
            project,
        }
    }
    /// A switch of `switched_shim`, on while its file is there.
    fn switch(&self, name: &str, on: bool) {
        let file = self.local.home.join(name);
        if on {
            fs::write(file, "").unwrap();
        } else {
            fs::remove_file(file).unwrap();
        }
    }
    /// How often this Mac asked the other one which workers a Lead owns.
    fn asked(&self) -> usize {
        fs::read_to_string(self.local.home.join("asked")).map_or(0, |s| s.lines().count())
    }
    fn coordinator(&self) -> String {
        self.coordinator_of(json!({"kind":"shell","project":env!("CARGO_MANIFEST_DIR"),"args":["/bin/sh","-c","printf 'TOKEN:%s\\n' \"$NUNCHIRO_TOKEN\"; exec cat"]}))
    }
    /// A Claude coordinator, whose tool calls reach the core: it read nothing from outside, so its yes may be forwarded.
    /// (A shell's reads the core cannot see, so a shell coordinator forwards no yes to a peer.)
    fn claude_coordinator(&self) -> String {
        self.coordinator_of(json!({"kind":"claude","project":env!("CARGO_MANIFEST_DIR"),"args":["--fixture-print-token"]}))
    }
    fn coordinator_of(&self, session: Value) -> String {
        let session = self
            .local
            .call(None, json!({"op":"start","session":session}))
            .unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let r = self
                .local
                .call(None, json!({"op":"read","id":session["session"]["id"]}))
                .unwrap();
            let data: Vec<u8> = serde_json::from_value(r["data"].clone()).unwrap();
            if let Some(token) = String::from_utf8_lossy(&data)
                .lines()
                .find_map(|l| l.split_once("TOKEN:").map(|(_, t)| t))
            {
                return token.trim().into();
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn call(&self, token: Option<&str>, request: Value) -> Result<Value, String> {
        self.local.call(
            token,
            json!({"op":"remote","machine":"other","request":request}),
        )
    }
    fn start(&self, token: Option<&str>) -> Value {
        self.call(token,json!({"op":"start","session":{"kind":"shell","project":self.project,"label":"원격 작업","args":["/bin/cat"]}})).unwrap()["session"].clone()
    }
}
#[test]
fn coordinator_starts_in_mapped_path_and_records_remote_child() {
    let p = Pair::new();
    let token = p.coordinator();
    let child = p.start(Some(&token));
    assert_eq!(child["machine"], "other");
    assert_eq!(child["project"], p.project.to_str().unwrap());
    assert!(
        p.call(Some(&token), json!({"op":"read","id":child["id"]}))
            .is_ok()
    );
    let rows = p.call(Some(&token), json!({"op":"snapshot"})).unwrap();
    assert_eq!(rows["sessions"].as_array().unwrap().len(), 1);
}

#[test]
fn unmapped_remote_project_is_refused() {
    let p = Pair::new();
    let token = p.coordinator();
    let error=p.call(Some(&token),json!({"op":"start","session":{"kind":"shell","project":"/unmapped","args":["/bin/cat"]}})).unwrap_err();
    assert!(error.contains("mapping"), "{error}");
    let error=p.local.call(Some(&token),json!({"op":"remote","machine":"unknown","request":{"op":"start","session":{"kind":"shell","project":p.project}}})).unwrap_err();
    assert!(error.contains("not mapped"), "{error}");
}
#[test]
fn another_coordinators_remote_worker_refuses_prompt_read_and_stop() {
    let p = Pair::new();
    let a = p.coordinator();
    let b = p.coordinator();
    let child = p.start(Some(&a));
    for op in ["agent_prompt", "agent_read", "close"] {
        let e = p
            .call(
                Some(&b),
                json!({"op":op,"id":child["id"],"text":"intrusion","source":"screen","lines":10}),
            )
            .unwrap_err();
        assert!(e.contains("outside remote session grants"), "{op}: {e}");
    }
    // A worker started by the owner in another project is also unreachable.
    let other=p.remote.call(None,json!({"op":"start","session":{"kind":"shell","project":p.remote.home,"args":["/bin/cat"]}})).unwrap();
    for op in ["agent_prompt", "agent_read", "close"] {
        assert!(p.call(Some(&a),json!({"op":op,"id":other["session"]["id"],"text":"intrusion","source":"screen","lines":10})).is_err());
    }
}
#[test]
fn forged_remote_id_and_owner_only_operations_are_refused() {
    let p = Pair::new();
    let token = p.coordinator();
    for op in [
        "agent_prompt",
        "agent_read",
        "close",
        "stop",
        "quit_settings",
        "forwarded",
    ] {
        assert!(p.call(Some(&token),json!({"op":op,"id":"forged","text":"bad","source":"screen","lines":1,"patch":{},"caller":{"id":"forged","project":p.project},"request":{"op":"list"}})).is_err(),"{op}");
    }
    assert!(p.local.call(Some(&token),json!({"op":"forwarded","caller":{"id":"forged","project":p.project},"request":{"op":"list"}})).is_err());
}
#[test]
fn tokenless_owner_machine_cli_and_korean_names_work_without_ssh_config() {
    let p = Pair::new();
    let out = p.local.cli(&[
        "--machine",
        "other",
        "session",
        "start",
        "--kind",
        "shell",
        "--project",
        p.project.to_str().unwrap(),
        "--label",
        "한국 작업",
        "--",
        "/bin/cat",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["session"]["label"], "한국 작업");
    assert_eq!(value["session"]["machine"], "other");
    let out = p.local.cli(&["machine", "status", "other"]);
    assert!(out.status.success());
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["machines"][0]["status"], "reachable");
}
#[test]
fn two_remote_starts_at_once_keep_distinct_child_grants() {
    let p = Pair::new();
    let token = p.coordinator();
    let (a, b) = thread::scope(|s| {
        let a = s.spawn(|| p.start(Some(&token)));
        let b = s.spawn(|| p.start(Some(&token)));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_ne!(a["id"], b["id"]);
    for child in [a, b] {
        assert!(
            p.call(Some(&token), json!({"op":"read","id":child["id"]}))
                .is_ok()
        );
    }
}
const OUTSIDE: &str = "outside remote session grants";
/// The Lead has its worker: a get, a read, a prompt that arrives once, and a close.
fn uses_its_worker(p: &Pair, lead: &str, id: &str) {
    let get = p.call(Some(lead), json!({"op":"agent_get","id":id}));
    assert!(get.is_ok(), "agent get: {get:?}");
    let read = json!({"op":"agent_read","id":id,"source":"screen","lines":20});
    p.call(Some(lead), read.clone()).unwrap();
    let text = format!("still-{}", &id[..8]);
    p.call(Some(lead), json!({"op":"agent_prompt","id":id,"text":text}))
        .unwrap();
    home::wait_for("the prompt on the screen", Duration::from_secs(10), || {
        p.call(Some(lead), read.clone())
            .is_ok_and(|r| r.to_string().contains(&text))
    });
    p.call(Some(lead), json!({"op":"close","id":id})).unwrap();
    let rows = p.remote.call(None, json!({"op":"list"})).unwrap();
    let row = (rows["sessions"].as_array().unwrap().iter()).find(|s| s["id"] == id);
    assert_eq!(row.unwrap()["state"], "closed", "{rows}");
}
// The Lead's own core is replaced: the Lead lives on in its holder and keeps its worker; nobody else gets it.
#[test]
fn a_lead_keeps_its_worker_when_its_own_core_restarts() {
    let p = Pair::new();
    let lead = p.coordinator();
    let other = p.coordinator();
    let id = p.start(Some(&lead))["id"].as_str().unwrap().to_string();
    let theirs = p.start(Some(&other))["id"].as_str().unwrap().to_string();
    let owners = p.start(None)["id"].as_str().unwrap().to_string();
    restart(&p.local);
    let next = p.coordinator();
    let get = |token: &str, id: &str| p.call(Some(token), json!({"op":"agent_get","id":id}));
    for (token, id) in [
        (&other, &id),
        (&next, &id),
        (&lead, &theirs),
        (&lead, &owners),
    ] {
        assert_eq!(get(token, id), Err(OUTSIDE.into()));
    }
    assert_eq!(get(&lead, "guessed"), Err(OUTSIDE.into()));
    let rows = p.call(Some(&next), json!({"op":"snapshot"})).unwrap();
    assert_eq!(rows["sessions"], json!([]), "{rows}");
    let rows = p.call(Some(&lead), json!({"op":"snapshot"})).unwrap();
    assert_eq!(rows["sessions"].as_array().unwrap().len(), 1, "{rows}");
    // By id alone: the stored route finds the machine, the answer of that machine gives the right.
    let by_id = json!({"op":"agent_get","id":id});
    let got = p.local.call(Some(&lead), by_id.clone());
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(p.local.call(Some(&other), by_id), Err(OUTSIDE.into()));
    uses_its_worker(&p, &lead, &id);
}
/// A Lead's worker on the other Mac, started in a new worktree of a repository there.
fn worktree_worker(p: &Pair, token: &str) -> Value {
    for args in [
        &["init"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ],
    ] {
        let out = home::git_env::scrubbed("git")
            .arg("-C")
            .arg(&p.project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let worker = p
        .call(
            Some(token),
            json!({"op":"start","session":{"kind":"shell","project":p.project,"label":"w","args":["/bin/cat"],"worktree":true}}),
        )
        .unwrap()["session"]
        .clone();
    assert_ne!(worker["cwd"], worker["project"], "{worker}");
    worker
}
/// The core exits, its stored live records lose the names of its Leads, and the next core starts.
fn restart_without_names(h: &Harness) {
    h.call(None, json!({"op":"exit"})).unwrap();
    home::wait_for("the core to exit", Duration::from_secs(30), || {
        !h.home.join("core.sock").exists()
    });
    let file = h.home.join("sessions.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    for live in stored["live"].as_object_mut().unwrap().values_mut() {
        live.as_object_mut().unwrap().remove("remote_name");
    }
    fs::write(&file, stored.to_string()).unwrap();
    assert!(h.cli(&["snapshot", "--json"]).status.success()); // it starts a core where none runs
}
fn restart(h: &Harness) {
    let out = h.cli(&["serve", "restart"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
// The other Mac's core is replaced while the Lead's core runs on: the Lead keeps its worker, and nobody else gets it.
#[test]
fn a_lead_keeps_its_worktree_worker_when_the_other_macs_core_restarts() {
    let p = Pair::new();
    let lead = p.coordinator();
    let other = p.coordinator();
    let worker = worktree_worker(&p, &lead);
    let id = worker["id"].as_str().unwrap();
    restart(&p.remote);
    let get = p.call(Some(&lead), json!({"op":"agent_get","id":id}));
    assert!(get.is_ok(), "agent get: {get:?}");
    let rows = p.call(Some(&lead), json!({"op":"snapshot"})).unwrap();
    assert_eq!(rows["sessions"][0]["id"], id, "{rows}");
    let read = json!({"op":"agent_read","id":id,"source":"screen","lines":10});
    p.call(Some(&lead), read.clone()).unwrap();
    p.call(
        Some(&lead),
        json!({"op":"agent_prompt","id":id,"text":"still-here"}),
    )
    .unwrap();
    home::wait_for("the prompt on the screen", Duration::from_secs(10), || {
        p.call(Some(&lead), read.clone())
            .is_ok_and(|r| r.to_string().contains("still-here"))
    });
    // Another Lead of the same Mac and a guessed id stay outside: the Lead's own core refuses them (the other Mac's
    // side of it is in the core's remote policy tests).
    let outside = Err("outside remote session grants".to_string());
    assert_eq!(p.call(Some(&other), read.clone()), outside);
    let rows = p.call(Some(&other), json!({"op":"snapshot"})).unwrap();
    assert_eq!(rows["sessions"], json!([]), "{rows}");
    assert_eq!(
        p.call(Some(&lead), json!({"op":"agent_get","id":"guessed"})),
        outside
    );
    p.call(Some(&lead), json!({"op":"close","id":id})).unwrap();
    let rows = p.remote.call(None, json!({"op":"list"})).unwrap();
    let row = (rows["sessions"].as_array().unwrap().iter()).find(|s| s["id"] == id);
    assert_eq!(row.unwrap()["state"], "closed", "{rows}");
}
// Both cores replaced, in both orders, and the link down at the first request after it.
#[test]
fn a_lead_keeps_its_worker_when_both_cores_restart() {
    for local_first in [false, true] {
        let p = Pair::new();
        let lead = p.coordinator();
        let worker = worktree_worker(&p, &lead);
        let id = worker["id"].as_str().unwrap();
        if local_first {
            restart(&p.local);
            restart(&p.remote);
        } else {
            restart(&p.remote);
            restart(&p.local);
        }
        p.switch("down", true);
        let error = p
            .call(Some(&lead), json!({"op":"agent_get","id":id}))
            .unwrap_err();
        assert!(error.starts_with("machine other: SSH "), "{error}");
        let rows = p.local.call(Some(&lead), json!({"op":"snapshot"})).unwrap();
        assert!(!rows.to_string().contains(id), "{rows}");
        p.switch("down", false);
        uses_its_worker(&p, &lead, id);
    }
}
fn with_receipt(project: &PathBuf, receipt: &str) -> Value {
    json!({"op":"start","receipt":receipt,"session":{"kind":"shell","project":project,"label":"w","args":["/bin/cat"]}})
}
fn started_with(h: &Harness, receipt: &str) -> Vec<String> {
    h.call(None, json!({"op":"list"})).unwrap()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["start_receipt"] == receipt)
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect()
}
// The same run repeats its start after its core restarted: the first worker comes back. The reply alone gives no right.
#[test]
fn a_repeated_start_by_the_same_run_returns_its_worker() {
    let p = Pair::new();
    let lead = p.coordinator();
    let start = |receipt| p.call(Some(&lead), with_receipt(&p.project, receipt));
    let id = start("r-1").unwrap()["session"]["id"].clone();
    let closed = start("r-2").unwrap()["session"]["id"].clone();
    p.remote
        .call(None, json!({"op":"close","id":closed}))
        .unwrap();
    restart(&p.local);
    assert_eq!(start("r-1").unwrap()["session"]["id"], id);
    assert_eq!(started_with(&p.remote, "r-1"), [id.as_str().unwrap()]);
    // A closed worker comes back as a row, never as a right.
    assert_eq!(start("r-2").unwrap()["session"]["id"], closed);
    assert_eq!(
        p.call(Some(&lead), json!({"op":"agent_get","id":closed})),
        Err(OUTSIDE.into())
    );
    uses_its_worker(&p, &lead, id.as_str().unwrap());
}
/// The rows the Lead's own core shows it, without `--machine`.
fn lead_rows(p: &Pair, lead: &str) -> String {
    let rows = p.local.call(Some(lead), json!({"op":"snapshot"})).unwrap();
    rows["sessions"].to_string()
}
// The Lead's list without `--machine` never waits for ssh: the core asks in the background once the rows are pushed.
#[test]
fn a_restarted_core_lists_a_leads_remote_question() {
    let p = Pair::new();
    let lead = p.coordinator();
    let other = p.coordinator();
    let worker = p.call(Some(&lead), json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let item = remote_item(&p, &worker);
    restart(&p.local);
    assert!(!lead_rows(&p, &lead).contains(&item));
    p.local.call(None, json!({"op":"snapshot"})).unwrap(); // the owner's window opens the link
    home::wait_for("the question in the list", Duration::from_secs(15), || {
        lead_rows(&p, &lead).contains(&item)
    });
    assert!(!lead_rows(&p, &other).contains(worker["id"].as_str().unwrap()));
    // By the item alone, without `--machine`.
    let deny = json!({"op":"answer","item":item,"answer":{"type":"deny"},"confirmed":true});
    assert!(p.local.call(Some(&other), deny.clone()).is_err());
    let answered = p.local.call(Some(&lead), deny);
    assert!(answered.is_ok(), "{answered:?}");
}
// The answer to a card is the Lead's first command after the restart: it asks first, and without an answer to that it
// is not sent.
#[test]
fn an_answer_to_a_card_asks_first_after_a_restart() {
    let p = Pair::new();
    let lead = p.coordinator();
    let worker = p.call(Some(&lead), json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let item = remote_item(&p, &worker);
    p.switch("fail-list", true);
    restart(&p.local);
    assert_eq!(remote_item(&p, &worker), item); // the owner's window opens the link
    let deny = json!({"op":"answer","item":item,"answer":{"type":"deny"},"confirmed":true});
    let error = p.call(Some(&lead), deny.clone()).unwrap_err();
    assert!(error.starts_with("machine other: SSH "), "{error}");
    let pending = || {
        let rows = p.remote.call(None, json!({"op":"list"})).unwrap();
        rows["sessions"].to_string().contains(&item)
    };
    assert!(pending(), "the answer was sent");
    p.switch("fail-list", false);
    let answered = p.call(Some(&lead), deny);
    assert!(answered.is_ok(), "{answered:?}");
    assert!(!pending());
}
// A failed background question is repeated with a pause, without a new push, and one at a time.
#[test]
fn a_failed_background_question_is_repeated_without_a_new_push() {
    let p = Pair::new();
    let lead = p.coordinator();
    let id = p.start(Some(&lead))["id"].as_str().unwrap().to_string();
    restart(&p.local);
    p.switch("fail-list", true);
    p.local.call(None, json!({"op":"snapshot"})).unwrap();
    home::wait_for("a second try", Duration::from_secs(20), || p.asked() >= 2);
    assert!(!lead_rows(&p, &lead).contains(&id));
    assert!(p.asked() <= 3, "{} questions, no pause", p.asked());
    p.switch("fail-list", false);
    home::wait_for("the row", Duration::from_secs(20), || {
        lead_rows(&p, &lead).contains(&id)
    });
    let asked = p.asked();
    thread::sleep(Duration::from_secs(2));
    assert_eq!(p.asked(), asked, "asked again after the right was there");
}
// A resumed Lead is another run with another name: the workers of the run before stay out of its reach.
#[test]
fn a_resumed_lead_gets_no_worker_of_the_run_before() {
    let p = Pair::new();
    let lead = p.claude_coordinator();
    let first = p.start(Some(&lead));
    let id = first["id"].as_str().unwrap();
    let rows = p.local.call(None, json!({"op":"list"})).unwrap();
    let row = &rows["sessions"][0];
    let conversation = row["agent_session_id"].as_str().unwrap();
    p.local
        .call(None, json!({"op":"close","id":row["id"]}))
        .unwrap();
    let resumed = p.coordinator_of(json!({"kind":"claude","project":env!("CARGO_MANIFEST_DIR"),"args":["--fixture-print-token"],"resume":conversation}));
    let get = json!({"op":"agent_get","id":id});
    for restarted in [false, true] {
        if restarted {
            restart(&p.local);
        }
        assert_eq!(p.call(Some(&resumed), get.clone()), Err(OUTSIDE.into()));
        assert_eq!(
            p.call(Some(&lead), get.clone()),
            Err("unauthorized".into()),
            "the closed run's token"
        );
        let own = p.start(Some(&resumed));
        assert_ne!(own["parent"], first["parent"]);
        uses_its_worker(&p, &resumed, own["id"].as_str().unwrap());
    }
}
// The alias reaches another Mac now: a repeated start is refused, also after a restart, and starts nothing there.
#[test]
fn a_repeated_start_after_the_alias_got_another_host_is_refused() {
    let p = Pair::new();
    let third = Harness::new("exit 255");
    for (host, home) in [("second", &p.remote.home), ("third", &third.home)] {
        let file = p.local.home.join(format!("host-{host}"));
        fs::write(file, home.to_str().unwrap()).unwrap();
    }
    let host = |host: &str| {
        let edit = json!({"op":"add_machine","alias":"other","host":host,"replace":true});
        p.local.call(None, edit).unwrap();
    };
    host("second");
    let lead = p.coordinator();
    let start = |receipt| p.call(Some(&lead), with_receipt(&p.project, receipt));
    p.switch("lose-start", true);
    assert!(start("r-1").is_err());
    p.switch("lose-start", false);
    assert_eq!(started_with(&p.remote, "r-1").len(), 1);
    host("third");
    for restarted in [false, true] {
        if restarted {
            restart(&p.local);
        }
        let error = start("r-1").unwrap_err();
        assert!(error.starts_with("start_receipt_stale: "), "{error}");
        assert!(error.contains("it may be another Mac"), "{error}");
    }
    assert!(started_with(&third, "r-1").is_empty());
    // The Lead reaches nothing on the new Mac, and a new receipt is no repeated start.
    let id = &started_with(&p.remote, "r-1")[0];
    let get = json!({"op":"agent_get","id":id});
    assert_eq!(p.call(Some(&lead), get), Err(OUTSIDE.into()));
    assert!(start("r-2").is_ok());
    assert_eq!(started_with(&third, "r-2").len(), 1);
}
// The question before a command is bounded, and a command whose question got no answer is not sent.
#[test]
fn a_command_waits_a_bounded_time_for_the_question_and_acts_once() {
    let p = Pair::new();
    let lead = p.coordinator();
    let id = p.start(Some(&lead))["id"].as_str().unwrap().to_string();
    restart(&p.local);
    let prompt = |text: &str| {
        let request = json!({"op":"agent_prompt","id":id,"text":text});
        p.local.call(Some(&lead), request)
    };
    p.switch("hold-list", true);
    let began = Instant::now();
    let error = prompt("never-sent").unwrap_err();
    assert!(error.starts_with("machine other: SSH "), "{error}");
    assert!(began.elapsed() < Duration::from_secs(9));
    // The held question ends at the same limit as the prompt: past it, the next prompt asks anew and joins no old one.
    thread::sleep(Duration::from_secs(1));
    // Commands at the same moment wait for one question, and each acts once.
    let asked = p.asked();
    thread::scope(|s| {
        let sent: Vec<_> = (["one-", "two-"].iter())
            .map(|text| s.spawn(|| prompt(text)))
            .collect();
        home::wait_for("the question", Duration::from_secs(10), || {
            p.asked() > asked
        });
        p.switch("hold-list", false);
        for sent in sent {
            sent.join().unwrap().unwrap();
        }
    });
    assert_eq!(p.asked(), asked + 1);
    let screen = || {
        let read = json!({"op":"agent_read","id":id,"source":"screen","lines":40});
        p.local.call(Some(&lead), read).unwrap()["text"].to_string()
    };
    // Each text is there twice: the terminal's echo and what `cat` prints.
    let times = |text: &str| screen().matches(text).count();
    home::wait_for("both prompts", Duration::from_secs(10), || {
        times("one-") >= 2 && times("two-") >= 2
    });
    thread::sleep(Duration::from_millis(500));
    assert_eq!((times("one-"), times("two-")), (2, 2), "{}", screen());
    assert_eq!(times("never-sent"), 0);
}
// DF-01: retrying the same start_receipt after a local core restart (under a new name) must fail closed on the
// destination without spawning a duplicate worker and without restoring remote child authority.
#[test]
fn retried_start_receipt_after_local_restart_fails_closed_without_duplicate_or_regrant() {
    let p = Pair::new();
    let token = p.coordinator();
    let req = json!({
        "op": "start",
        "receipt": "r-1",
        "session": {
            "kind": "shell",
            "project": p.project,
            "label": "원격 작업",
            "args": ["/bin/cat"]
        }
    });
    let first = p.call(Some(&token), req.clone()).unwrap()["session"].clone();
    let first_id = first["id"].as_str().unwrap().to_string();
    // Same-epoch retry deduplicates and returns the existing worker.
    let deduped = p.call(Some(&token), req.clone()).unwrap()["session"].clone();
    assert_eq!(deduped["id"].as_str().unwrap(), first_id);

    // Restart ONLY the local core; the coordinator survives in its holder with the same token. The stored name is
    // removed in between, as an older version does at its next save.
    restart_without_names(&p.local);

    // Retrying the exact same start_receipt under the new epoch must fail closed.
    let err = p
        .call(Some(&token), req.clone())
        .expect_err("retrying the same receipt after local restart must fail closed");
    assert!(
        err.contains("start_receipt_stale"),
        "expected start_receipt_stale, got: {err}"
    );
    assert!(
        err.contains(&first_id),
        "expected error to name existing session {first_id}, got: {err}"
    );

    // Destination must still hold ONLY the original session for receipt "r-1".
    let remote_list = p.remote.call(None, json!({"op": "list"})).unwrap();
    let matching: Vec<_> = remote_list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["start_receipt"].as_str() == Some("r-1"))
        .collect();
    assert_eq!(
        matching.len(),
        1,
        "destination must not spawn a duplicate session for r-1: {matching:?}"
    );
    assert_eq!(matching[0]["id"].as_str().unwrap(), first_id);

    // Security invariant (V1A-06 / V2-1b): stale-receipt retry must NOT restore remote child authority.
    let read_err = p
        .call(Some(&token), json!({"op": "read", "id": first_id}))
        .expect_err("failed stale-receipt retry must not restore remote child grant");
    assert!(
        read_err.contains("outside remote session grants"),
        "expected outside remote session grants, got: {read_err}"
    );

    // Once the owner closes the old session on destination, the same receipt starts fresh normally.
    assert!(
        p.remote
            .call(None, json!({"op": "close", "id": first_id}))
            .is_ok()
    );
    let fresh = p.call(Some(&token), req).unwrap()["session"].clone();
    assert_ne!(fresh["id"].as_str().unwrap(), first_id);
}
// v1a-17: the ssh probe is held by a gate the test never opens rather than timed, so host load cannot fail it.
#[test]
fn slow_ssh_is_bounded_and_never_delays_local_sessions_or_snapshot() {
    // Held while `hold-ssh` exists (bounded, so a broken core cannot leave it running).
    let h = Harness::new(
        r#"d=$(dirname "$0"); : > "$d/ssh-entered"; i=0; while [ -e "$d/hold-ssh" ] && [ $i -lt 3000 ]; do sleep 0.01; i=$((i + 1)); done"#,
    );
    fs::write(h.home.join("hold-ssh"), "").unwrap();
    thread::scope(|scope| {
        let pending = scope.spawn(|| h.cli(&["machine", "status", "slow"]));
        let until = Instant::now() + Duration::from_secs(30);
        while !h.home.join("ssh-entered").exists() {
            assert!(Instant::now() < until, "the probe never ran ssh");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(h.cli(&["snapshot", "--json"]).status.success());
        let session=h.call(None,json!({"op":"start","session":{"kind":"shell","project":h.home,"args":["/bin/cat"]}})).unwrap();
        assert!(
            h.call(None, json!({"op":"read","id":session["session"]["id"]}))
                .is_ok()
        );
        // Only the core's own 6 s probe timeout can end the held probe, so it is still pending here.
        assert!(
            !pending.is_finished(),
            "local requests waited for the ssh probe"
        );
        let out = pending.join().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(
            v["machines"][0]["error"]
                .as_str()
                .unwrap()
                .contains("timed out")
        );
    });
}
#[test]
fn changed_host_key_is_refused_without_auto_accept() {
    let h = Harness::new(
        "[ \"$6\" = StrictHostKeyChecking=yes ] || exit 3; echo 'REMOTE HOST IDENTIFICATION HAS CHANGED! Host key verification failed.' >&2; exit 255",
    );
    let out = h.cli(&["machine", "status", "changed"]);
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["machines"][0]["status"], "unreachable");
    assert!(
        v["machines"][0]["error"]
            .as_str()
            .unwrap()
            .contains("Host key verification failed")
    );
}
#[test]
fn relay_checks_actual_version_before_executing() {
    use std::io::Write;
    let h = Harness::new("exit 255");
    let mut c = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["machine", "relay"])
        .env("NUNCHIRO_HOME", &h.home)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_MACHINE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        c.stdin.take().unwrap(),
        "{}",
        json!({"version":"9.9.9","request":{"op":"stop"}})
    )
    .unwrap();
    let out = c.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("version mismatch"));
    assert!(h.cli(&["snapshot", "--json"]).status.success());
}

/// The owner's `--anyway` reaches another Mac: a start held there for low memory starts with it.
#[test]
fn start_anyway_reaches_another_mac() {
    let p = Pair::remote_env(&[("NUNCHIRO_TEST_MEMORY_PRESSURE", "4")]);
    let project = p.project.to_str().unwrap();
    let start = |anyway: bool| {
        let mut args = vec!["--machine", "other", "session", "start", "--kind", "claude"];
        args.extend(["--project", project, "--label", "held"]);
        if anyway {
            args.push("--anyway");
        }
        p.local.cli(&args)
    };
    let held = start(false);
    assert!(!held.status.success());
    assert!(
        String::from_utf8_lossy(&held.stderr).contains("memory"),
        "{held:?}"
    );
    let out = start(true);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["session"]["machine"], "other");
}
#[test]
fn remote_claude_and_codex_start_prompt_wait_and_read_through_cli() {
    let p = Pair::new();
    let token = p.coordinator();
    for kind in ["claude", "codex"] {
        let child = p
            .call(
                Some(&token),
                json!({"op":"start","session":{"kind":kind,"project":p.project,"label":kind}}),
            )
            .unwrap()["session"]
            .clone();
        let id = child["id"].as_str().unwrap();
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            let out = p
                .call(
                    Some(&token),
                    json!({"op":"agent_read","id":id,"source":"screen","lines":50}),
                )
                .unwrap();
            if out["text"].as_str().unwrap().contains("FIXTURE_READY") {
                break;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(30));
        }
        let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args([
                "--machine",
                "other",
                "agent",
                "prompt",
                id,
                "hello",
                "--wait",
                "--until",
                "done",
                "--timeout",
                "5000",
            ])
            .env("NUNCHIRO_HOME", &p.local.home)
            .env("NUNCHIRO_TOKEN", &token)
            .env_remove("NUNCHIRO_MACHINE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{kind}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args([
                "--machine",
                "other",
                "agent",
                "wait",
                id,
                "--until",
                "done",
                "--timeout",
                "1000",
            ])
            .env("NUNCHIRO_HOME", &p.local.home)
            .env("NUNCHIRO_TOKEN", &token)
            .env_remove("NUNCHIRO_MACHINE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // Stop arrives over `core.sock` independently of PTY bytes flushing through the holder, so wait for screen flush.
        home::wait_for(
            "remote screen flushed ACK:hello",
            Duration::from_secs(5),
            || {
                p.call(
                    Some(&token),
                    json!({"op":"agent_read","id":id,"source":"screen","lines":50}),
                )
                .ok()
                .and_then(|out| out["text"].as_str().map(|text| text.contains("ACK:hello")))
                .unwrap_or(false)
            },
        );
        assert!(p.call(Some(&token), json!({"op":"close","id":id})).is_ok());
    }
}
#[test]
fn remote_queue_is_labelled_in_local_snapshot_and_filtered_by_parent() {
    let p = Pair::new();
    let token = p.coordinator();
    let other = p.coordinator();
    let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"결정 대기","args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let until = Instant::now() + Duration::from_secs(5);
    let row = loop {
        let rows = p.local.call(None, json!({"op":"snapshot"})).unwrap();
        if let Some(row) = rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty())
        {
            break row.clone();
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(row["machine"], "other");
    assert_eq!(row["label"], "결정 대기");
    let rows = p
        .local
        .call(Some(&other), json!({"op":"snapshot"}))
        .unwrap();
    assert!(
        rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != child["id"])
    );
    let rows = p
        .local
        .call(Some(&token), json!({"op":"snapshot"}))
        .unwrap();
    assert!(
        rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == child["id"])
    );
    let item = &row["pending"][0]["id"];
    assert!(
        p.call(
            Some(&token),
            json!({"op":"answer","item":item,"answer":{"type":"allow_once"},"confirmed":true})
        )
        .is_err()
    );
    let result = p.call(
        Some(&token),
        json!({"op":"answer","item":item,"answer":{"type":"deny"},"confirmed":true}),
    );
    assert!(result.is_ok(), "{result:?}");
}
#[test]
fn remote_transport_repeats_grant_negative_operations_and_composed_model_guard() {
    let p = Pair::new();
    let token = p.coordinator();
    let victim = p.start(None);
    for op in [
        "send_text",
        "send_keys",
        "read",
        "close",
        "label",
        "agent_prompt",
        "agent_send",
        "agent_keys",
        "agent_read",
        "agent_get",
        "cancel_send",
        "resize",
    ] {
        let request = json!({"op":op,"id":victim["id"],"text":"INTRUSION","keys":["enter"],"label":"bad","source":"screen","lines":10,"send":"unknown","cols":80,"rows":24});
        assert!(p.call(Some(&token), request.clone()).is_err(), "{op}");
        assert!(p.call(Some("forged"), request).is_err(), "{op} forged");
    }
    let child = p
        .call(
            Some(&token),
            json!({"op":"start","session":{"kind":"claude","project":p.project}}),
        )
        .unwrap()["session"]
        .clone();
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        let out = p
            .call(
                Some(&token),
                json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
            )
            .unwrap();
        if out["text"].as_str().unwrap().contains("❯") {
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(30));
    }
    assert!(
        p.call(
            Some(&token),
            json!({"op":"agent_prompt","id":child["id"],"text":"/model haiku"})
        )
        .is_err()
    );
    assert!(
        p.call(
            Some(&token),
            json!({"op":"agent_keys","id":child["id"],"keys":["/model haiku","enter"]})
        )
        .is_err()
    );
    assert!(p.call(Some(&token),json!({"op":"start","session":{"kind":"shell","project":p.project,"resume":"unowned-id"}})).is_err());
}
#[test]
fn quit_settings_preserves_machine_project_mapping() {
    let p = Pair::new();
    let before: Value =
        serde_json::from_slice(&fs::read(p.local.home.join("settings.json")).unwrap()).unwrap();
    p.local
        .call(
            None,
            json!({"op":"quit_settings","patch":{"start_at_login":true}}),
        )
        .unwrap();
    let after: Value =
        serde_json::from_slice(&fs::read(p.local.home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(before["machines"], after["machines"]);
    assert!(p.local.cli(&["serve", "restart"]).status.success());
    let token = p.coordinator();
    p.start(Some(&token));
}
/// Machine access: the owner's start on a machine, as the window and the CLI send it, and its row on that Mac (the
/// started reply names a Claude mode only once a footer shows it).
fn owner_start(p: &Pair, kind: &str) -> Value {
    let r = p.call(
        None,
        json!({"op":"start","session":{"kind":kind,"project":p.project,"label":kind}}),
    );
    let session = r.unwrap_or_else(|e| panic!("{kind}: {e}"))["session"].clone();
    assert_eq!(session["machine"], "other");
    stored_row(p, &session)
}
fn stored_row(p: &Pair, session: &Value) -> Value {
    let row = p
        .remote
        .call(None, json!({"op":"agent_get","id":session["id"]}))
        .unwrap()["session"]
        .clone();
    p.remote
        .call(None, json!({"op":"close","id":session["id"]}))
        .unwrap();
    row
}
fn set_access(p: &Pair, access: &str) {
    let r = p.local.call(
        None,
        json!({"op":"machine_set","alias":"other","access":access}),
    );
    assert!(r.is_ok(), "{r:?}");
}
fn store_choice(p: &Pair, agent: &str, choice: &str) {
    let r = p.remote.call(
        None,
        json!({"op":"agent_permission_set","agent":agent,"choice":choice}),
    );
    assert!(r.is_ok(), "{r:?}");
}
#[test]
fn an_approval_required_machine_starts_claude_in_manual_and_codex_in_ask() {
    let p = Pair::new();
    // No stored access: Approval required, whatever that Mac stores (absent there: Full access).
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "manual");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "ask");
    let status = p
        .local
        .call(None, json!({"op":"machine_status","label":"other"}))
        .unwrap();
    assert_eq!(status["machines"][0]["access"], "approval-required");
}
#[test]
fn an_auto_accept_edits_and_auto_machine_cap_starts_to_their_ceiling() {
    let p = Pair::new();
    set_access(&p, "auto-accept-edits");
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "accept edits");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "ask");
    set_access(&p, "auto");
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "auto");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "auto");
    // The ceiling never widens what that Mac stores.
    store_choice(&p, "claude", "ask");
    store_choice(&p, "codex", "accept-edits");
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "manual");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "ask");
}
#[test]
fn a_full_access_machine_starts_with_that_macs_stored_choice() {
    let p = Pair::new();
    set_access(&p, "full-access");
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "bypass permissions");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "full-access");
    store_choice(&p, "claude", "accept-edits");
    store_choice(&p, "codex", "auto");
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "accept edits");
    assert_eq!(owner_start(&p, "codex")["ran_mode"], "auto");
}
/// `--resume` typed on the command line, with two cores. The link has Full access all the time, and that Mac stores it
/// before the resume, so only the mode that the session had holds it down.
#[test]
fn a_resume_from_the_cli_keeps_the_mode_of_the_session() {
    let p = Pair::new();
    let config = p.remote.home.join("claude-data");
    fs::create_dir_all(&config).unwrap();
    let settings = json!({"permissions":{"defaultMode":"default"}}).to_string();
    fs::write(config.join("settings.json"), settings).unwrap();
    set_access(&p, "full-access");
    store_choice(&p, "claude", "accept-edits");
    let start =
        json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"first"}});
    let id = p.call(None, start).unwrap()["session"]["id"].clone();
    let get = json!({"op":"agent_get","id":id});
    let row = p.remote.call(None, get).unwrap()["session"].clone();
    assert_eq!(row["ran_mode"], "accept edits");
    let conversation = row["agent_session_id"].as_str().unwrap();
    // A full stop ends the session. It answers before the core is gone, and that core serves no other request.
    let out = p.remote.cli(&["serve", "stop", "--yes"]);
    assert!(out.status.success(), "{out:?}");
    home::wait_for("the core to exit", Duration::from_secs(30), || {
        !p.remote.home.join("core.sock").exists()
    });
    let out = p.remote.cli(&["snapshot", "--json"]); // it starts a core where none runs
    assert!(out.status.success(), "{out:?}");
    store_choice(&p, "claude", "full-access");
    let mut args = vec!["--machine", "other", "session", "start", "--kind", "claude"];
    args.extend(["--project", p.project.to_str().unwrap()]);
    args.extend(["--resume", conversation]);
    let out = p.local.cli(&args);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        stored_row(&p, &value["session"])["ran_mode"],
        "accept edits"
    );
}
#[test]
fn a_capped_start_from_the_cli_is_capped_too() {
    let p = Pair::new();
    let project = p.project.to_str().unwrap();
    let start = |args: &[&str]| {
        let mut all = vec!["--machine", "other", "session", "start", "--kind", "claude"];
        all.extend(["--project", project, "--label", "cli"]);
        all.extend(args);
        p.local.cli(&all)
    };
    let out = start(&[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(stored_row(&p, &value["session"])["ran_mode"], "manual");
    // Arguments that state their own permission would decide past the cap: refused, never started.
    let out = start(&["--", "--dangerously-skip-permissions"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("capped below Full access"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
#[test]
fn a_capped_start_to_a_core_without_machine_start_is_refused_with_the_update_line() {
    // An older relay fails to read `machine_start` as serde does ("unknown variant"); everything else reaches the
    // current one, the persistent channel included.
    let remote = Harness::new("exit 255");
    let project = remote.home.join("p");
    fs::create_dir(&project).unwrap();
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/scenario/fake-ssh");
    let shim = format!(
        "case \"$*\" in *ControlMaster=yes*) exec '{0}' \"$@\";; esac\nr=$(cat)\ncase \"$r\" in *'\"op\":\"machine_start\"'*) echo 'unknown variant `machine_start`, expected one of `remote_service`, `remote`' >&2; exit 1;; esac\nprintf '%s' \"$r\" | exec '{0}' \"$@\"",
        fake.display()
    );
    let local = Harness::configured(
        &shim,
        Some(json!({"machines":{"other":{}}})),
        Some(&remote.home),
    );
    let p = Pair {
        local,
        remote,
        project,
    };
    let before = p.remote.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
        .as_array()
        .unwrap()
        .len();
    let error = p
        .call(None, json!({"op":"start","session":{"kind":"shell","project":p.project,"args":["/bin/cat"]}}))
        .unwrap_err();
    assert!(
        error.contains("runs an older Nunchiro that cannot keep this machine's access level"),
        "{error}"
    );
    assert!(error.contains("Update Nunchiro there"), "{error}");
    let after = p.remote.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before, "nothing falls back to an unwrapped start");
    assert!(
        p.call(None, json!({"op":"list"})).is_ok(),
        "other requests still go"
    );
}
#[test]
fn a_window_machine_start_and_a_nested_one_are_refused() {
    let p = Pair::new();
    let start =
        json!({"op":"start","session":{"kind":"shell","project":p.project,"args":["/bin/cat"]}});
    let wrapped = json!({"op":"machine_start","access":"full-access","start":start});
    let error = p.call(None, wrapped.clone()).unwrap_err();
    assert!(
        error.contains("machine_start is made by this core"),
        "{error}"
    );
    // On the other Mac: one wrapper around one start, the owner's alone.
    let nested = json!({"op":"machine_start","access":"full-access","start":wrapped});
    let error = p.remote.call(None, nested).unwrap_err();
    assert!(error.contains("carries a start only"), "{error}");
    let other = json!({"op":"machine_start","access":"full-access","start":{"op":"list"}});
    assert!(
        p.remote
            .call(None, other)
            .unwrap_err()
            .contains("carries a start only")
    );
    let token = p.coordinator();
    let error = p.call(Some(&token), wrapped).unwrap_err();
    assert!(error.contains("granted"), "{error}");
}
#[test]
fn an_agents_remote_start_is_unchanged_and_loses_permission_answers_below_full_access() {
    let remote = Harness::new("exit 255");
    let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .canonicalize()
        .unwrap();
    let key = project.to_str().unwrap();
    let settings =
        json!({"permission_answers":{key:true},"machines":{"other":{"projects":{key:project}}}});
    let shim = format!(
        "exec '{}' \"$@\"",
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/scenario/fake-ssh")
            .display()
    );
    let local = Harness::configured(&shim, Some(settings), Some(&remote.home));
    let p = Pair {
        local,
        remote,
        project,
    };
    let token = p.claude_coordinator();
    for (access, refusal) in [
        ("approval-required", "permission_answers_disabled"),
        ("auto", "permission_answers_disabled"),
        ("full-access", "an agent cannot allow a risky request"),
    ] {
        set_access(&p, access);
        let child = p.call(Some(&token), json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
        // A forwarded agent start is never the relay's: no cap, no stored choice, no approved arguments.
        assert!(child["ran_mode"].is_null(), "{access}: {child}");
        home::wait_for("a pending question", Duration::from_secs(5), || {
            p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty())
        });
        let result = p.call(
            Some(&token),
            json!({"op":"agent_keys","id":child["id"],"keys":["1","enter"]}),
        );
        assert!(
            result.as_ref().is_err_and(|e| e.contains(refusal)),
            "{access}: {result:?}"
        );
        p.call(Some(&token), json!({"op":"close","id":child["id"]}))
            .unwrap();
    }
    // A shell coordinator's reads the core cannot see: even on a Full access machine its keys go with no yes.
    let shell = p.coordinator();
    let child = p.call(Some(&shell), json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    home::wait_for("a pending question", Duration::from_secs(5), || {
        p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty())
    });
    let result = p.call(
        Some(&shell),
        json!({"op":"agent_keys","id":child["id"],"keys":["1","enter"]}),
    );
    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.contains("permission_answers_disabled")),
        "{result:?}"
    );
}
#[test]
fn quit_settings_preserves_machine_access() {
    let p = Pair::new();
    set_access(&p, "auto-accept-edits");
    p.local
        .call(
            None,
            json!({"op":"quit_settings","patch":{"start_at_login":true}}),
        )
        .unwrap();
    let after: Value =
        serde_json::from_slice(&fs::read(p.local.home.join("settings.json")).unwrap()).unwrap();
    assert_eq!(after["machines"]["other"]["access"], "auto-accept-edits");
    assert!(p.local.cli(&["serve", "restart"]).status.success());
    assert_eq!(owner_start(&p, "claude")["ran_mode"], "accept edits");
}
#[test]
fn malformed_machine_stores_are_left_unchanged() {
    let h = Harness::new("exit 255");
    for bytes in [
        "[]",
        "{\"version\":1,\"machines\":42}",
        "{\"version\":1,\"machines\":[\"same\",\"same\"]}",
        "{\"version\":2,\"machines\":[]}",
        "{\"version\":1,\"machines\":[\"-oBad\"]}",
    ] {
        fs::write(h.home.join("machines.json"), bytes).unwrap();
        // Q9 ko-J8-1: a bad store no longer fails local snapshots; the machines list still names the error.
        assert!(h.call(None, json!({"op":"snapshot"})).is_ok(), "{bytes}");
        let error = h.call(None, json!({"op":"machine_status"})).unwrap_err();
        assert!(!error.is_empty());
        assert_eq!(
            fs::read_to_string(h.home.join("machines.json")).unwrap(),
            bytes
        );
    }
    fs::remove_file(h.home.join("machines.json")).unwrap();
}

#[test]
fn owner_remote_serve_restart_leaves_local_core_running() {
    let p = Pair::new();
    let before = fs::read(p.local.home.join("core.token")).unwrap();
    let out = p.local.cli(&["--machine", "other", "serve", "restart"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read(p.local.home.join("core.token")).unwrap(), before);
    assert!(p.local.cli(&["snapshot", "--json"]).status.success());
    let token = p.coordinator();
    assert!(
        p.call(Some(&token), json!({"op":"remote_service","restart":true}))
            .is_err()
    );
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn slow_codex_wrapper(dir: &std::path::Path, marker: &std::path::Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    // Answer --version and app-server directly in sh (avoiding extra Python cold starts near CODEX_ASK_DEADLINE
    // under CPU contention) while holding app-server past the 6 s quick SSH limit.
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '99.0.0 fixture'; exit 0; fi\nif [ \"$1\" = app-server ]; then touch '{0}'; sleep 7; exec '{1}/../nunchiro-core/tests/fixtures/codex-app-server'; fi\nexec '{1}/tests/fixtures/agent-cli/codex' \"$@\"\n",
        marker.display(),
        env!("CARGO_MANIFEST_DIR")
    );
    let wrapper = dir.join("codex");
    fs::write(&wrapper, script).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    format!(
        "{}:{}/tests/fixtures/agent-cli:{}",
        dir.display(),
        env!("CARGO_MANIFEST_DIR"),
        std::env::var("PATH").unwrap()
    )
}

#[test]
fn a_remote_codex_start_past_six_seconds_is_answered_and_leaves_one_seat() {
    use std::os::unix::fs::PermissionsExt;
    let p = Pair::new();
    let fake_ssh =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/scenario/fake-ssh");
    // Delay the SSH reply past 6 s *after* fake-ssh finishes the remote start, without touching any
    // remote product deadline: a 6 s transport kills this relay and leaves an unreported seat behind.
    let shim = format!(
        "#!/bin/sh\nif [ \"${{7:-}} ${{8:-}}\" = '-o ControlMaster=yes' ]; then exec '{0}' \"$@\"; fi\nreq=$(cat)\nout=$(printf '%s' \"$req\" | '{0}' \"$@\")\nrc=$?\ncase \"$req\" in *'\"op\":\"start\"'*) sleep 7 ;; esac\nprintf '%s' \"$out\"\nexit \"$rc\"\n",
        fake_ssh.display()
    );
    let ssh = p.local.home.join("ssh");
    fs::write(&ssh, shim).unwrap();
    fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
    let req: nunchiro_core::api::Request = serde_json::from_value(json!({
        "op": "remote",
        "machine": "other",
        "request": {"op": "start", "session": {"kind": "codex", "project": p.project, "label": "codex"}}
    }))
    .unwrap();
    let reply =
        nunchiro_core::server::call(&p.local.home, req).map(|r| serde_json::to_value(r).unwrap());
    let session = reply.unwrap_or_else(|e| panic!("codex: {e}"))["session"].clone();
    assert_eq!(session["machine"], "other");
    let rows = p.remote.call(None, json!({"op":"list"})).unwrap();
    let codex: Vec<_> = rows["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "codex")
        .collect();
    assert_eq!(codex.len(), 1, "{rows}");
    assert_eq!(codex[0]["id"], session["id"]);
    p.remote
        .call(None, json!({"op":"close","id":session["id"]}))
        .unwrap();
}

#[test]
fn a_remote_restart_that_waits_out_an_in_flight_request_is_answered() {
    // Declared before `p` so `p` drops first (stopping both cores) and `dir` is removed even on panic.
    let dir = TempDir(home::short("slow-restart"));
    let marker = dir.0.join("in-flight");
    let path = slow_codex_wrapper(&dir.0, &marker);
    let p = Pair::remote_env(&[("PATH", &path)]);
    let before = fs::read(p.local.home.join("core.token")).unwrap();
    let remote_home = p.remote.home.clone();
    let project = p.project.clone();
    let busy = thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        let owner = fs::read_to_string(remote_home.join("core.token")).unwrap();
        let mut s = std::os::unix::net::UnixStream::connect(remote_home.join("core.sock")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        writeln!(
            s,
            "{}",
            json!({"token":owner,"request":{"op":"start","session":{"kind":"codex","project":project,"label":"busy"}}})
        )
        .unwrap();
        let mut reader = BufReader::new(s);
        let mut line = String::new();
        loop {
            match reader.read_line(&mut line) {
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => panic!("remote busy start read failed: {e}"),
            }
        }
        serde_json::from_str::<Result<Value, String>>(&line).unwrap()
    });
    home::wait_for("remote start in flight", Duration::from_secs(30), || {
        marker.exists()
    });
    let out = p.local.cli(&["--machine", "other", "serve", "restart"]);
    let started = busy.join().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(fs::read(p.local.home.join("core.token")).unwrap(), before);
    assert!(p.local.cli(&["snapshot", "--json"]).status.success());
    if let Ok(reply) = started {
        let _ = p
            .remote
            .call(None, json!({"op":"close","id":reply["session"]["id"]}));
    }
}

#[test]
fn local_permission_policy_controls_remote_answers_in_both_directions() {
    for local_enabled in [false, true] {
        let remote = Harness::configured(
            "exit 255",
            Some(json!({"permission_answers":{env!("CARGO_MANIFEST_DIR"): !local_enabled}})),
            None,
        );
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .canonicalize()
            .unwrap();
        // Machine access: the local policy reaches the other Mac only on a Full access machine (the capped default
        // sends its children's questions to the owner: `an_agents_remote_start_..._below_full_access`).
        let settings = json!({"permission_answers":{project.to_str().unwrap():local_enabled},"machines":{"other":{"projects":{project.to_str().unwrap():project},"access":"full-access"}}});
        let shim = format!(
            "exec '{}' \"$@\"",
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../scripts/scenario/fake-ssh")
                .display()
        );
        let local = Harness::configured(&shim, Some(settings), Some(&remote.home));
        let p = Pair {
            local,
            remote,
            project,
        };
        let token = p.claude_coordinator();
        for use_keys in [false, true] {
            let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
            let until = Instant::now() + Duration::from_secs(5);
            let row = loop {
                let rows = p.local.call(None, json!({"op":"snapshot"})).unwrap();
                if let Some(row) = rows["sessions"].as_array().unwrap().iter().find(|s| {
                    s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty()
                }) {
                    break row.clone();
                }
                assert!(Instant::now() < until);
                thread::sleep(Duration::from_millis(30));
            };
            let request = if use_keys {
                json!({"op":"agent_keys","id":child["id"],"keys":["1","enter"]})
            } else {
                json!({"op":"answer","item":row["pending"][0]["id"],"answer":{"type":"allow_once"},"confirmed":true})
            };
            let result = p.call(Some(&token), request);
            if local_enabled {
                // V2-8e: past the local policy; the fixture's prompt is screen only (risky), which no agent may allow.
                assert!(
                    result
                        .as_ref()
                        .is_err_and(|e| e.contains("an agent cannot allow a risky request")),
                    "{result:?}"
                );
            } else {
                assert!(result.unwrap_err().contains("permission_answers_disabled"));
            }
        }
    }
}
#[test]
fn remote_queued_send_is_delivered_when_worker_becomes_ready() {
    let p = Pair::new();
    let token = p.coordinator();
    let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-busy"]}})).unwrap()["session"].clone();
    let until = Instant::now() + Duration::from_secs(4);
    loop {
        let out = p
            .call(
                Some(&token),
                json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
            )
            .unwrap();
        if out["text"].as_str().unwrap().contains("FIXTURE_READY") {
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(30));
    }
    let result = p
        .call(
            Some(&token),
            json!({"op":"agent_send","id":child["id"],"text":"queued hello"}),
        )
        .unwrap();
    assert_eq!(result["send"]["status"], "queued");
    p.call(
        Some(&token),
        json!({"op":"agent_keys","id":child["id"],"keys":["esc"]}),
    )
    .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let row = p
            .call(Some(&token), json!({"op":"agent_get","id":child["id"]}))
            .unwrap();
        if let Some(send) = row["session"]["send_log"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == result["send"]["id"] && s["status"] != "queued")
        {
            assert_eq!(send["status"], "delivered");
            break;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(30));
    }
}
/// A session on another machine that waits at a start question: the machine that drives it shows the question as one
/// card on that session's row (the window reads this snapshot), the owner's prompt is kept in the row's queue and the
/// CLI names the machine and how to drop the prompt; answered in the session's terminal, the prompt goes in.
#[test]
fn remote_start_question_is_one_card_on_the_driving_machine_and_keeps_the_prompt() {
    let p = Pair::new();
    let child = p
        .call(None, json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"worker","args":["--fixture-dialog","--fixture-box-after"]}}))
        .unwrap()["session"]
        .clone();
    let row = || {
        p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"])
            .cloned()
            .unwrap_or_default()
    };
    wait_for("the question's card", || {
        row()["pending"][0]["kind"] == "dialog"
    });
    let out = p.local.cli(&[
        "--machine",
        "other",
        "agent",
        "prompt",
        "worker",
        "hello",
        "--wait",
        "--until",
        "done",
        "--timeout",
        "4000",
    ]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(
        err.contains("worker waits at a question in its terminal on other")
            && err.contains("The prompt is queued")
            && err.contains("nunchiro --machine other agent cancel"),
        "{err}"
    );
    wait_for("the kept prompt on the row", || {
        row()["send_queue"][0]["status"] == "queued"
    });
    let shown = row();
    assert_eq!(shown["machine"], "other");
    assert_eq!(shown["label"], "worker");
    assert_eq!(shown["pending"].as_array().unwrap().len(), 1, "{shown}");
    assert_eq!(shown["send_queue"][0]["content"], "hello");
    // The owner answers in the session's terminal; the kept prompt is delivered.
    p.call(
        None,
        json!({"op":"send_keys","id":child["id"],"keys":["1","enter"]}),
    )
    .unwrap();
    wait_for("the delivery", || {
        p.call(None, json!({"op":"agent_get","id":child["id"]}))
            .unwrap()["session"]["send_log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["content"] == "hello" && s["status"] == "delivered")
    });
}
/// Ticket 1190: Yes to the folder-trust question of a session on another machine is refused: it reaches that machine's
/// core through its socket, which takes this Yes from no one. No key is typed and the card stays.
#[test]
fn remote_folder_trust_yes_is_refused_and_types_nothing() {
    let p = Pair::new();
    let child = p
        .call(None, json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"worker","args":["--fixture-trust"]}}))
        .unwrap()["session"]
        .clone();
    let row = || {
        p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"])
            .cloned()
            .unwrap_or_default()
    };
    wait_for("the question's card with its Yes row", || {
        row()["pending"][0]["choices"][1]["label"] == nunchiro_core::queue::TRUST_YES
    });
    let item = row()["pending"][0]["id"].clone();
    let refused = p
        .call(
            None,
            json!({"op":"answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(refused.contains("in the Nunchiro window"), "{refused}");
    // The fixture prints `CHOICE:` for an Enter and `ESC_ACCEPTED` for an arrow or Esc: no key reached it.
    thread::sleep(Duration::from_millis(500));
    let shown = p
        .call(
            None,
            json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
        )
        .unwrap()["text"]
        .to_string();
    assert!(
        !shown.contains("CHOICE:") && !shown.contains("ESC_ACCEPTED"),
        "a refused Yes typed a key"
    );
    assert_eq!(row()["pending"][0]["id"], item);
}
fn connect_ws(
    addr: std::net::SocketAddr,
    host: &str,
    origin: &str,
    token: &str,
) -> tungstenite::WebSocket<std::net::TcpStream> {
    use tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{host}/ws").into_client_request().unwrap();
    req.headers_mut().insert("Origin", origin.parse().unwrap());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nunchiro.v1, nunchiro.token.{token}")
            .parse()
            .unwrap(),
    );
    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    tungstenite::client(req, stream).unwrap().0
}

fn ws_reply(ws: &mut tungstenite::WebSocket<std::net::TcpStream>, id: u64) -> Value {
    for _ in 0..256 {
        if let tungstenite::Message::Text(text) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(&text).unwrap();
            if v.get("id").and_then(Value::as_u64) == Some(id) {
                return v["response"].clone();
            }
        }
    }
    panic!("did not receive ws reply {id}");
}

/// DF-02: the real owner window (WebSocket `role.is_none()`) answers a pushed remote folder-trust card via
/// `Request::WindowAnswer` over the SSH relay; direct socket `answer` / `window_answer`, `Remote(window_answer)`,
/// session tokens, and paired browsers are all still refused.
#[test]
fn owner_window_answers_remote_folder_trust_while_socket_and_browser_are_refused() {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    let raw_http = |addr: SocketAddr, req: &str| -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out)
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default()
    };

    // Fake-SSH runs without root sshd; opt in ONLY on the remote core for this integration test.
    let p = Pair::remote_env(&[("NUNCHIRO_TEST_ALLOW_FAKE_SSH_RELAY", "1")]);
    let child = p
        .call(
            None,
            json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"worker","args":["--fixture-trust"]}}),
        )
        .unwrap()["session"]
        .clone();
    let row = || {
        p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"])
            .cloned()
            .unwrap_or_default()
    };
    wait_for("the question's card with its Yes row", || {
        row()["pending"][0]["choices"][1]["label"] == nunchiro_core::queue::TRUST_YES
    });
    let item = row()["pending"][0]["id"].as_str().unwrap().to_string();

    // 1. Direct socket `answer` AND `window_answer` from a non-relay peer on remote `core.sock` are BOTH refused.
    let direct_ans = p
        .remote
        .call(
            None,
            json!({"op":"answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(
        direct_ans.contains("in the Nunchiro window"),
        "{direct_ans}"
    );
    let direct_win = p
        .remote
        .call(
            None,
            json!({"op":"window_answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(
        direct_win.contains("in the Nunchiro window"),
        "{direct_win}"
    );

    // 2. Owner socket `Remote(answer)` is still refused, and `Remote(window_answer)` is refused as local-only.
    let remote_ans = p
        .call(
            None,
            json!({"op":"answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(
        remote_ans.contains("in the Nunchiro window"),
        "{remote_ans}"
    );
    let remote_win = p
        .call(
            None,
            json!({"op":"window_answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(
        remote_win.contains("local owner-only"),
        "Remote(window_answer) must be refused: {remote_win}"
    );

    // 3. Session token calling `Remote(window_answer)` on local is refused with the transport guard.
    let coord = p.coordinator();
    let sess_remote_win = p
        .call(
            Some(&coord),
            json!({"op":"window_answer","item":item,"answer":{"type":"choose","index":1},"confirmed":true}),
        )
        .unwrap_err();
    assert!(
        sess_remote_win.contains("remote transport operation not permitted"),
        "session token Remote(window_answer) must be refused: {sess_remote_win}"
    );

    // 4. Connect real owner window WS + real paired browser WS on `p.local`.
    let auth = p.local.call(None, json!({"op":"window_auth"})).unwrap();
    let port = auth["port"].as_u64().unwrap() as u16;
    let wtoken = auth["token"].as_str().unwrap().to_string();
    let waddr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut win_ws = connect_ws(
        waddr,
        &format!("127.0.0.1:{port}"),
        "tauri://localhost",
        &wtoken,
    );

    // Enable browser access on an ephemeral loopback port and pair a browser.
    win_ws
        .send(tungstenite::Message::Text(
            json!({"id":1,"browser":{"op":"set","enabled":true,"port":0}})
                .to_string()
                .into(),
        ))
        .unwrap();
    let bstatus = ws_reply(&mut win_ws, 1);
    let baddr_str = bstatus["Ok"]["status"]["addresses"][0]
        .as_str()
        .unwrap()
        .to_string();
    let baddr: SocketAddr = baddr_str.parse().unwrap();
    let pair_body = json!({"name":"Phone"}).to_string();
    let pair_resp = raw_http(
        baddr,
        &format!(
            "POST /pair HTTP/1.1\r\nHost: {baddr_str}\r\nOrigin: http://{baddr_str}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{pair_body}",
            pair_body.len()
        ),
    );
    let pair_id = serde_json::from_str::<Value>(&pair_resp).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    win_ws
        .send(tungstenite::Message::Text(
            json!({"id":2,"browser":{"op":"answer","id":pair_id,"allow":true}})
                .to_string()
                .into(),
        ))
        .unwrap();
    assert!(ws_reply(&mut win_ws, 2).get("Ok").is_some());
    let polled = raw_http(
        baddr,
        &format!("GET /pair/{pair_id} HTTP/1.1\r\nHost: {baddr_str}\r\n\r\n"),
    );
    let btoken = serde_json::from_str::<Value>(&polled).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let mut browser_ws = connect_ws(baddr, &baddr_str, &format!("http://{baddr_str}"), &btoken);

    // 5. Paired browser WS sending `answer` or `window_answer` for the pushed remote trust card is STILL refused.
    browser_ws
        .send(tungstenite::Message::Text(
            json!({"id":10,"request":{"op":"answer","item":item,"answer":{"type":"choose","index":1}}})
                .to_string()
                .into(),
        ))
        .unwrap();
    let b_ans = ws_reply(&mut browser_ws, 10);
    assert_eq!(
        b_ans["Err"].as_str(),
        Some("trust this folder in the Nunchiro window"),
        "paired browser must be refused with TRUST_WINDOW_ONLY: {b_ans}"
    );
    browser_ws
        .send(tungstenite::Message::Text(
            json!({"id":11,"request":{"op":"window_answer","item":item,"answer":{"type":"choose","index":1}}})
                .to_string()
                .into(),
        ))
        .unwrap();
    let b_win = ws_reply(&mut browser_ws, 11);
    assert_eq!(
        b_win["Err"].as_str(),
        Some("not allowed from the browser"),
        "paired browser window_answer must be refused: {b_win}"
    );

    // Still no keystroke reached the remote fixture before the owner window answers.
    thread::sleep(Duration::from_millis(300));
    let before = p
        .call(
            None,
            json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
        )
        .unwrap()["text"]
        .to_string();
    assert!(
        !before.contains("CHOICE:") && !before.contains("ESC_ACCEPTED"),
        "refused attempts typed a key: {before}"
    );

    // 6. Owner window WS clicks "Yes, I trust this folder": succeeds and approves the remote dialog!
    win_ws
        .send(tungstenite::Message::Text(
            json!({"id":20,"request":{"op":"answer","item":item,"answer":{"type":"choose","index":1}}})
                .to_string()
                .into(),
        ))
        .unwrap();
    let w_ans = ws_reply(&mut win_ws, 20);
    assert!(
        w_ans.get("Ok").is_some(),
        "owner window remote trust answer must succeed: {w_ans}"
    );
    // `trust_on_screen` removes the card and schedules the observe pass to send Down (`\x1b[B`) first, then Enter
    // only after the cursor moves onto Yes. `--fixture-trust` prints `ESC_ACCEPTED` on the `\x1b` byte of Down.
    wait_for("the remote fixture receives the trust keystroke", || {
        let text = p
            .call(
                None,
                json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
            )
            .ok()
            .and_then(|v| v["text"].as_str().map(str::to_string))
            .unwrap_or_default();
        text.contains("ESC_ACCEPTED")
    });
    wait_for("the pending trust card clears", || {
        row()["pending"]
            .as_array()
            .is_some_and(|items| items.is_empty())
    });
}

/// The window reads the skills of the other Mac's roles over the link. The socket of either Mac does not, a third Mac
/// is not reached, and without a connection the window gets an error.
#[test]
fn only_the_window_reads_the_role_skills_of_the_other_mac() {
    use std::io::Write;
    let p = Pair::remote_env(&[("NUNCHIRO_TEST_ALLOW_FAKE_SSH_RELAY", "1")]);
    let ask = |machine: &str| json!({"op":"machine_settings","machine":machine,"inner":{"op":"role_skills_seen"}});
    let auth = p.local.call(None, json!({"op":"window_auth"})).unwrap();
    let host = format!("127.0.0.1:{}", auth["port"]);
    let token = auth["token"].as_str().unwrap();
    let mut window = connect_ws(host.parse().unwrap(), &host, "tauri://localhost", token);
    let mut send = |id: u64, request: Value| {
        let line = json!({"id":id,"request":request}).to_string();
        window
            .send(tungstenite::Message::Text(line.into()))
            .unwrap();
        ws_reply(&mut window, id)
    };
    let none = |role: &str| json!({"role":role,"head_bytes":0,"skills":[]});
    let roles = [none("Builder"), none("Reviewer"), none("Scout")];
    assert_eq!(
        send(1, ask("other"))["Ok"],
        json!({"type":"role_skills_seen","roles":roles})
    );
    assert!(send(2, json!({"op":"role_skills_seen"}))["Err"].is_string());
    assert!(send(3, ask(""))["Err"].is_string());
    let sockets = [(&p.local, "other"), (&p.remote, "")];
    for (mac, machine) in sockets {
        let refused = mac.call(None, ask(machine)).unwrap_err();
        assert_eq!(refused, "operation not granted");
    }
    let mut relay = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["machine", "relay"])
        .env("NUNCHIRO_HOME", &p.remote.home)
        .env_remove("NUNCHIRO_TOKEN")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let third = json!({"protocol":PROTOCOL,"request":ask("third")});
    writeln!(relay.stdin.take().unwrap(), "{third}").unwrap();
    let out = relay.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("nested remote request refused"));
    p.switch("down", true);
    assert!(send(4, ask("other"))["Err"].is_string());
}

/// DF-02 Blocking #1: spawning `nunchiro machine relay` directly outside SSH (no root `sshd`/`sshd-session` ancestor,
/// no fake-SSH test opt-in) MUST NOT bypass folder-trust refusal on `core.sock`. Also verifies that when a paired
/// remote refuses `WindowAnswer` with `TRUST_WINDOW_ONLY`, origin returns the distinct SSH-binary refusal instead of
/// telling the user to update Nunchiro.
#[test]
fn local_spawned_relay_cannot_bypass_folder_trust_without_sshd_ancestry() {
    use std::io::Write;
    use std::net::SocketAddr;
    use std::process::Stdio;

    let p = Pair::new();
    let child = p
        .call(
            None,
            json!({"op":"start","session":{"kind":"claude","project":p.project,"label":"worker","args":["--fixture-trust"]}}),
        )
        .unwrap()["session"]
        .clone();
    let row = || {
        p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"])
            .cloned()
            .unwrap_or_default()
    };
    wait_for("the trust card on remote", || {
        row()["pending"][0]["choices"][1]["label"] == nunchiro_core::queue::TRUST_YES
    });
    let item = row()["pending"][0]["id"].as_str().unwrap().to_string();

    // 1. Direct local spawn of `nunchiro machine relay` piping `window_answer` to stdin is REFUSED.
    let mut relay = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["machine", "relay"])
        .env("NUNCHIRO_HOME", &p.remote.home)
        .env_remove("NUNCHIRO_TEST_ALLOW_FAKE_SSH_RELAY")
        .env_remove("NUNCHIRO_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = json!({
        "protocol": PROTOCOL,
        "request": {
            "op": "window_answer",
            "item": item,
            "answer": { "type": "choose", "index": 1 },
            "confirmed": true
        }
    });
    writeln!(relay.stdin.take().unwrap(), "{payload}").unwrap();
    let out = relay.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let combined = format!("{stdout}{stderr}");
    assert!(
        combined.contains("trust this folder in the Nunchiro window"),
        "local-spawned relay must be refused without sshd ancestry: status={:?} stdout={stdout} stderr={stderr}",
        out.status
    );

    // 2. Owner window against an up-to-date remote whose fake-SSH relay has no sshd ancestry gets the distinct
    //    SSH-relay refusal (NOT the "update Nunchiro" message).
    let auth = p.local.call(None, json!({"op":"window_auth"})).unwrap();
    let port = auth["port"].as_u64().unwrap() as u16;
    let wtoken = auth["token"].as_str().unwrap();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut win_ws = connect_ws(
        addr,
        &format!("127.0.0.1:{port}"),
        "tauri://localhost",
        wtoken,
    );
    win_ws
        .send(tungstenite::Message::Text(
            json!({"id":25,"request":{"op":"answer","item":item,"answer":{"type":"choose","index":1}}})
                .to_string()
                .into(),
        ))
        .unwrap();
    let resp = ws_reply(&mut win_ws, 25);
    let err = resp["Err"].as_str().unwrap_or("");
    assert!(
        err.contains("other refused the remote folder-trust approval")
            && !err.contains("update Nunchiro"),
        "expected distinct SSH-relay refusal, got: {resp}"
    );
    assert_eq!(
        row()["pending"][0]["id"].as_str(),
        Some(item.as_str()),
        "the pending card must remain after refusal"
    );
    let screen = p
        .call(
            None,
            json!({"op":"agent_read","id":child["id"],"source":"screen","lines":50}),
        )
        .unwrap()["text"]
        .to_string();
    assert!(
        !screen.contains("CHOICE:") && !screen.contains("ESC_ACCEPTED"),
        "refused local-spawned relay typed a key: {screen}"
    );
}

/// DF-02 Major #4 + Minor #1: against an older remote core that rejects `window_answer`:
/// 1. Ordinary remote permission cards STILL send plain `Request::Answer` and succeed.
/// 2. Folder-trust Yes sends `Request::WindowAnswer` and maps `unknown variant window_answer` to the clean update copy.
#[test]
fn remote_window_answer_against_older_core_returns_clear_update_message() {
    use std::net::SocketAddr;

    let remote = Harness::new("exit 255");
    let project = remote.home.join("p");
    fs::create_dir(&project).unwrap();
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/scenario/fake-ssh");
    let shim = format!(
        "case \"$*\" in *ControlMaster=yes*) exec '{0}' \"$@\";; esac\nr=$(cat)\ncase \"$r\" in *'\"op\":\"window_answer\"'*) echo 'unknown variant `window_answer`, expected one of `remote_service`, `remote`' >&2; exit 1;; esac\nprintf '%s' \"$r\" | exec '{0}' \"$@\"",
        fake.display()
    );
    let local = Harness::configured(&shim, None, Some(&remote.home));
    let auth = local.call(None, json!({"op":"window_auth"})).unwrap();
    let port = auth["port"].as_u64().unwrap() as u16;
    let wtoken = auth["token"].as_str().unwrap();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let mut ws = connect_ws(
        addr,
        &format!("127.0.0.1:{port}"),
        "tauri://localhost",
        wtoken,
    );

    // 1. Ordinary permission card on the older remote still uses plain `Request::Answer` and succeeds.
    let perm_child = local
        .call(
            None,
            json!({"op":"remote","machine":"other","request":{"op":"start","session":{"kind":"claude","project":project,"label":"perm","args":["--fixture-permission"]}}}),
        )
        .unwrap()["session"]
        .clone();
    let row_of = |sid: &Value| {
        local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| &s["id"] == sid)
            .cloned()
            .unwrap_or_default()
    };
    wait_for("the pushed permission card", || {
        row_of(&perm_child["id"])["pending"][0]["kind"] == "permission"
    });
    let perm_item = row_of(&perm_child["id"])["pending"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ws.send(tungstenite::Message::Text(
        json!({"id":29,"request":{"op":"answer","item":perm_item,"answer":{"type":"allow_once"},"confirmed":true}})
            .to_string()
            .into(),
    ))
    .unwrap();
    let perm_resp = ws_reply(&mut ws, 29);
    assert!(
        perm_resp.get("Ok").is_some(),
        "ordinary permission card must keep sending Request::Answer against older remotes: {perm_resp}"
    );

    // 2. Folder-trust card sends `Request::WindowAnswer` and maps unknown-variant to the update message.
    let child = local
        .call(
            None,
            json!({"op":"remote","machine":"other","request":{"op":"start","session":{"kind":"claude","project":project,"label":"worker","args":["--fixture-trust"]}}}),
        )
        .unwrap()["session"]
        .clone();
    wait_for("the pushed trust card", || {
        row_of(&child["id"])["pending"][0]["choices"][1]["label"] == nunchiro_core::queue::TRUST_YES
    });
    let item = row_of(&child["id"])["pending"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    ws.send(tungstenite::Message::Text(
        json!({"id":30,"request":{"op":"answer","item":item,"answer":{"type":"choose","index":1}}})
            .to_string()
            .into(),
    ))
    .unwrap();
    let resp = ws_reply(&mut ws, 30);
    assert_eq!(
        resp["Err"].as_str(),
        Some("update Nunchiro on other to approve folder trust from here"),
        "expected friendly update message, got: {resp}"
    );
    assert_eq!(
        row_of(&child["id"])["pending"][0]["id"].as_str(),
        Some(item.as_str()),
        "failed answer must restore the pending card"
    );
}
#[test]
fn stopping_core_reaps_inflight_snapshot_transport() {
    let h = Harness::new("echo $$ > \"$NUNCHIRO_HOME/helper.pid\"; sleep 30");
    fs::write(
        h.home.join("machines.json"),
        "{\"version\":1,\"machines\":[\"slow\"]}",
    )
    .unwrap();
    h.call(None, json!({"op":"snapshot"})).unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    while !h.home.join("helper.pid").exists() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    let pid = fs::read_to_string(h.home.join("helper.pid")).unwrap();
    assert!(h.cli(&["serve", "stop", "--yes"]).status.success());
    let until = Instant::now() + Duration::from_secs(8);
    while h.home.join("core.sock").exists() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}

// Merge invariant: data-root files and approvals stay local owner-only, and chat_page stays refused for session tokens
// and forwarded agent calls.
#[test]
fn merged_chat_files_and_approvals_remain_local_owner_only() {
    let p = Pair::new();
    let token = p.coordinator();
    let chat_page = json!({"op":"chat_page","id":"session-1"});
    for request in [
        json!({"op":"files_list","root":"data","path":""}),
        json!({"op":"file_read","root":"data","path":"images/example.png"}),
        json!({"op":"files_search","root":"data","query":"example"}),
        json!({"op":"file_write","root":"data","path":"images/example.png","text":"x","hash":"0".repeat(64)}),
        json!({"op":"approval_status","name":"example"}),
        json!({"op":"approval_grant","name":"example","level":"read","hash":"0".repeat(64)}),
    ] {
        let error = p.call(None, request.clone()).unwrap_err();
        assert!(
            error.contains("remote forwarding is not permitted"),
            "{error}"
        );
        let error = p.call(Some(&token), request.clone()).unwrap_err();
        assert!(error.contains("operation not granted"), "{error}");
        for caller_token in [None, Some(token.as_str())] {
            let error = p.local.call(caller_token, json!({
                "op":"forwarded",
                "caller":{"id":"merge-caller","project":p.project,"permission_answers":false},
                "request":request
            })).unwrap_err();
            assert!(error.contains("operation not granted"), "{error}");
        }
    }
    let error = p.call(Some(&token), chat_page.clone()).unwrap_err();
    assert!(error.contains("operation not granted"), "{error}");
    for caller_token in [None, Some(token.as_str())] {
        let error = p
            .local
            .call(
                caller_token,
                json!({
                    "op":"forwarded",
                    "caller":{"id":"merge-caller","project":p.project,"permission_answers":false},
                    "request":chat_page
                }),
            )
            .unwrap_err();
        assert!(error.contains("operation not granted"), "{error}");
    }
    assert!(
        !p.local.home.join("machines.json").exists(),
        "refused operations must not reach SSH registration"
    );
}

// Integrations M1: the Files view of a session on another Mac goes over the owner's Remote path, and the other Mac's
// core applies its own confinement: `..`, an absolute path and a link out of the folder are refused there. The data
// root stays local.
#[test]
fn files_reach_another_mac_and_stay_confined_there() {
    let p = Pair::new();
    let id = p.start(None)["id"].clone();
    fs::write(p.project.join("readme.md"), "# 원격\nhello remote\n").unwrap();
    let outside = p.remote.home.join("secret.txt");
    fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, p.project.join("leak")).unwrap();

    let list = p
        .call(None, json!({"op":"files_list","root":id,"path":""}))
        .unwrap();
    assert!(
        list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "readme.md"),
        "{list}"
    );
    let read = p
        .call(None, json!({"op":"file_read","root":id,"path":"readme.md"}))
        .unwrap();
    assert_eq!(read["text"], "# 원격\nhello remote\n", "{read}");
    let found = p
        .call(
            None,
            json!({"op":"files_search","root":id,"query":"hello remote"}),
        )
        .unwrap();
    assert_eq!(found["matches"][0]["path"], "readme.md", "{found}");

    let absolute = outside.to_str().unwrap();
    for request in [
        json!({"op":"file_read","root":id,"path":"../secret.txt"}),
        json!({"op":"file_read","root":id,"path":absolute}),
        json!({"op":"file_read","root":id,"path":"leak"}),
        json!({"op":"files_list","root":id,"path":".."}),
        json!({"op":"files_search","root":id,"query":"secret","path":".."}),
    ] {
        let error = p.call(None, request.clone()).unwrap_err();
        assert!(
            error.contains("path not allowed") || error.contains("outside root"),
            "{request}: {error}"
        );
    }
    for request in [
        json!({"op":"files_list","root":"data","path":""}),
        json!({"op":"file_write","root":"data","path":"settings.json","text":"x","hash":"0".repeat(64)}),
    ] {
        let error = p.call(None, request.clone()).unwrap_err();
        assert!(
            error.contains("remote forwarding is not permitted"),
            "{request}: {error}"
        );
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
}

// Phase 4 M1: the owner saves a file of a session on another Mac; that Mac's own `files::write` confines it. Refused:
// the data root, `..`, an absolute path, a link out, `.git`, `.nunchiro`, a changed file, and an agent's token.
#[test]
fn remote_file_write_saves_inside_the_session_folder_only() {
    let p = Pair::new();
    let token = p.coordinator();
    let id = p.start(Some(&token))["id"].clone();
    fs::write(p.project.join("notes.txt"), "before\n").unwrap();
    let outside = p.remote.home.join("secret.txt");
    fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, p.project.join("leak")).unwrap();
    fs::create_dir(p.project.join(".nunchiro")).unwrap();
    fs::write(p.project.join(".nunchiro/playbook.toml"), "x = 1\n").unwrap();
    fs::create_dir(p.project.join(".git")).unwrap();
    fs::write(p.project.join(".git/config"), "[core]\n").unwrap();
    // Links inside the folder that lead to Nunchiro's own files or to .git: refused by their real path on the other Mac.
    std::os::unix::fs::symlink(".nunchiro/playbook.toml", p.project.join("safe.toml")).unwrap();
    std::os::unix::fs::symlink(".nunchiro", p.project.join("cfg")).unwrap();
    std::os::unix::fs::symlink(".git/config", p.project.join("gitcfg")).unwrap();

    let read = p
        .call(None, json!({"op":"file_read","root":id,"path":"notes.txt"}))
        .unwrap();
    let hash = read["hash"].as_str().unwrap().to_string();
    let saved = p
        .call(
            None,
            json!({"op":"file_write","root":id,"path":"notes.txt","text":"after\n","hash":hash}),
        )
        .unwrap();
    assert_eq!(saved["text"], "after\n", "{saved}");
    assert_eq!(
        fs::read_to_string(p.project.join("notes.txt")).unwrap(),
        "after\n"
    );

    // The old hash no longer matches: the other Mac refuses to overwrite the newer text.
    let stale = p
        .call(
            None,
            json!({"op":"file_write","root":id,"path":"notes.txt","text":"lost\n","hash":hash}),
        )
        .unwrap_err();
    assert!(stale.contains("changed on disk"), "{stale}");

    let absolute = outside.to_str().unwrap();
    for (path, refusal) in [
        ("../secret.txt", "path not allowed|outside root"),
        (absolute, "path not allowed|outside root"),
        ("leak", "path not allowed|outside root"),
        (".git/config", "path not allowed|outside root"),
        ("safe.toml", "path not allowed"),
        ("cfg/playbook.toml", "path not allowed"),
        ("gitcfg", "path not allowed"),
        (
            ".nunchiro/playbook.toml",
            "remote forwarding is not permitted",
        ),
        (
            ".NUNCHIRO/playbook.toml",
            "remote forwarding is not permitted",
        ),
    ] {
        let error = p
            .call(
                None,
                json!({"op":"file_write","root":id,"path":path,"text":"x","hash":hash}),
            )
            .unwrap_err();
        assert!(
            refusal.split('|').any(|r| error.contains(r)),
            "{path}: {error}"
        );
    }
    // The other Mac refuses its Nunchiro files itself, also for a write that never passed this Mac's check; the hash is
    // the file's own, so only the path check can refuse it.
    let policy = p
        .call(
            None,
            json!({"op":"file_read","root":id,"path":".nunchiro/playbook.toml"}),
        )
        .unwrap()["hash"]
        .clone();
    for path in [".nunchiro/playbook.toml", "safe.toml", "cfg/playbook.toml"] {
        let error = p
            .remote
            .call(
                None,
                json!({"op":"file_write","root":id,"path":path,"text":"x","hash":policy}),
            )
            .unwrap_err();
        assert_eq!(error, "path not allowed", "{path}");
    }
    let error = p
        .call(
            None,
            json!({"op":"file_write","root":"data","path":"settings.json","text":"x","hash":hash}),
        )
        .unwrap_err();
    assert!(
        error.contains("remote forwarding is not permitted"),
        "{error}"
    );
    assert_eq!(
        p.call(
            Some(&token),
            json!({"op":"file_write","root":id,"path":"notes.txt","text":"agent\n","hash":hash})
        )
        .unwrap_err(),
        "remote operation not granted"
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
    assert_eq!(
        fs::read_to_string(p.project.join(".nunchiro/playbook.toml")).unwrap(),
        "x = 1\n"
    );
    assert_eq!(
        fs::read_to_string(p.project.join(".git/config")).unwrap(),
        "[core]\n"
    );
    assert_eq!(
        fs::read_to_string(p.project.join("notes.txt")).unwrap(),
        "after\n"
    );
}

// Guard tests (they pass on the change itself): the other Mac's own checks hold for a link to an outside folder
// deep in the tree and for .git, and an agent's token reaches no remote session's files.
#[test]
fn remote_files_refuse_deep_links_git_and_agent_tokens() {
    let p = Pair::new();
    let token = p.coordinator();
    let id = p.start(Some(&token))["id"].clone();
    let outside = p.remote.home.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "secret words").unwrap();
    fs::create_dir_all(p.project.join("a/b")).unwrap();
    std::os::unix::fs::symlink(&outside, p.project.join("a/b/out")).unwrap();
    fs::create_dir(p.project.join(".git")).unwrap();
    fs::write(p.project.join(".git/config"), "[core]\n").unwrap();

    for request in [
        json!({"op":"file_read","root":id,"path":"a/b/out/secret.txt"}),
        json!({"op":"files_list","root":id,"path":"a/b/out"}),
        json!({"op":"files_search","root":id,"query":"secret","path":"a/b/out"}),
        json!({"op":"file_read","root":id,"path":".git/config"}),
        json!({"op":"file_read","root":id,"path":".GIT/config"}),
        json!({"op":"files_list","root":id,"path":".git"}),
    ] {
        let error = p.call(None, request.clone()).unwrap_err();
        assert!(
            error.contains("path not allowed") || error.contains("outside root"),
            "{request}: {error}"
        );
    }
    let found = p
        .call(
            None,
            json!({"op":"files_search","root":id,"query":"secret words"}),
        )
        .unwrap();
    assert_eq!(found["matches"], json!([]), "{found}");

    for request in [
        json!({"op":"files_list","root":id,"path":""}),
        json!({"op":"file_read","root":id,"path":"a"}),
        json!({"op":"files_search","root":id,"query":"x"}),
    ] {
        assert_eq!(
            p.call(Some(&token), request.clone()).unwrap_err(),
            "remote operation not granted",
            "{request}"
        );
    }
}

// V2-12m-a: a local core whose ssh is the scripted fake remote in `nunchiro-core/tests/fixtures/machines/fake-ssh`.
// Nothing connects anywhere; the fake reads and logs under `<home>/fake`.
const PROTOCOL: u32 = nunchiro_core::machines::PROTOCOL;
fn fake_shim() -> String {
    format!(
        "exec '{}' \"$@\"",
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../nunchiro-core/tests/fixtures/machines/fake-ssh")
            .display()
    )
}
fn fake_core(protocol: u32) -> Harness {
    let h = Harness::configured(
        &fake_shim(),
        Some(json!({"machines":{"box":{"projects":{}}}})),
        None,
    );
    fs::create_dir(h.home.join("fake")).unwrap();
    fs::write(h.home.join("fake/protocol"), protocol.to_string()).unwrap();
    h
}
fn spawns(h: &Harness) -> Vec<String> {
    fs::read_to_string(h.home.join("fake/spawns"))
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect()
}
fn masters(h: &Harness) -> usize {
    spawns(h)
        .iter()
        .filter(|s| s.contains("ControlMaster=yes"))
        .count()
}
fn row(id: &str, items: &[&str]) -> Value {
    let mut s = serde_json::from_str::<Value>(include_str!(
        "../../nunchiro-core/tests/fixtures/board/snapshot-v1a.json"
    ))
    .unwrap()["Ok"]["sessions"][0]
        .clone();
    s["id"] = id.into();
    s["state"] = "running".into();
    s["pending"] = items
        .iter()
        .map(|item| json!({"id":item,"session_id":id,"scope":"tool","kind":"permission","text":"Run ls?","choices":[],"sources":["hook"],"observed_at":1,"actionable":true,"reconciled":false,"hook_event_id":null}))
        .collect();
    s
}
// What the remote core reports now: one line, swapped in whole so the fake never sends half of it.
fn push(h: &Harness, rows: Vec<Value>) {
    let tmp = h.home.join("fake/state.tmp");
    fs::write(&tmp, json!({"type":"sessions","sessions":rows}).to_string()).unwrap();
    fs::rename(tmp, h.home.join("fake/state")).unwrap();
}
fn remote_rows(h: &Harness) -> Vec<Value> {
    h.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["machine"] == "box")
        .cloned()
        .collect()
}
fn pending_ids(h: &Harness) -> Vec<String> {
    let mut ids: Vec<String> = remote_rows(h)
        .iter()
        .flat_map(|s| s["pending"].as_array().unwrap().clone())
        .map(|d| d["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    ids
}
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}
fn machine(h: &Harness, alias: &str) -> Value {
    h.call(None, json!({"op":"machine_status","label":alias}))
        .unwrap()["machines"][0]
        .clone()
}
fn wait_channel(h: &Harness, state: &str) -> Value {
    let mut last = Value::Null;
    wait_for(&format!("channel {state}"), || {
        last = machine(h, "box");
        last["channel"]["state"] == state
    });
    last
}
fn connect(h: &Harness) -> Value {
    h.call(None, json!({"op":"snapshot"})).unwrap();
    wait_channel(h, "up")
}
fn remote(h: &Harness, request: Value) -> Result<Value, String> {
    h.call(
        None,
        json!({"op":"remote","machine":"box","request":request}),
    )
}
#[test]
fn control_path_is_0700_under_nunchiro_home() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let h = fake_core(PROTOCOL);
    connect(&h);
    let dir = h.home.join("mux");
    let meta = fs::symlink_metadata(&dir).unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    let master = spawns(&h)
        .into_iter()
        .find(|s| s.contains("ControlMaster=yes"))
        .unwrap();
    let path = master
        .split(' ')
        .find_map(|a| a.strip_prefix("ControlPath="))
        .unwrap();
    assert_eq!(std::path::Path::new(path).parent().unwrap(), dir);
    // OpenSSH binds `<path>.<16 random characters>` before renaming; macOS sun_path holds 103 bytes.
    assert!(path.len() + 17 <= 103, "{path}");
    for case in ["loose", "symlink"] {
        let h = fake_core(PROTOCOL);
        let dir = h.home.join("mux");
        if case == "loose" {
            fs::create_dir(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        } else {
            let other = h.home.join("elsewhere");
            fs::create_dir(&other).unwrap();
            fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
            symlink(&other, &dir).unwrap();
        }
        h.call(None, json!({"op":"snapshot"})).unwrap();
        let v = wait_channel(&h, "down");
        assert!(
            v["channel"]["error"].as_str().unwrap().contains("refused"),
            "{v}"
        );
        assert_eq!(v["status"], "unreachable");
        assert!(spawns(&h).is_empty(), "{case}: ssh ran");
        let meta = fs::symlink_metadata(&dir).unwrap();
        if case == "loose" {
            assert_eq!(
                meta.permissions().mode() & 0o777,
                0o755,
                "never chmod-fixed"
            );
        } else {
            assert!(meta.file_type().is_symlink());
        }
    }
    let error = nunchiro_core::machines::private_dir(std::path::Path::new("/usr")).unwrap_err();
    assert!(error.contains("owned by another user"), "{error}");
}
#[test]
fn ssh_config_is_untouched() {
    let h = fake_core(PROTOCOL);
    let config = h.home.join("fake/ssh_config");
    fs::write(&config, "Host box\n  HostName 127.0.0.1\n  User me\n").unwrap();
    let before = fs::read(&config).unwrap();
    push(&h, vec![row("r1", &["d1"])]);
    connect(&h);
    wait_for("d1", || pending_ids(&h) == ["d1"]);
    remote(
        &h,
        json!({"op":"answer","item":"d1","answer":{"type":"deny"}}),
    )
    .unwrap();
    assert_eq!(fs::read(&config).unwrap(), before);
    let lines = spawns(&h);
    assert!(
        lines
            .iter()
            .any(|l| l.contains("-o ControlMaster=yes") && l.contains("-o ControlPersist=no"))
    );
    assert!(lines.iter().any(|l| l.contains("-o ControlMaster=no")));
    for line in lines {
        let args: Vec<&str> = line.split(' ').collect();
        for flag in ["-F", "-S", "-M", "-G", "-O"] {
            assert!(!args.contains(&flag), "{line}");
        }
        for (i, arg) in args.iter().enumerate() {
            if arg.starts_with("Control") {
                assert_eq!(args[i - 1], "-o", "{line}");
            }
        }
    }
}
#[test]
fn strict_host_key_and_batch_mode_kept() {
    let h = fake_core(PROTOCOL);
    fs::write(h.home.join("fake/hostkey"), "").unwrap();
    h.call(None, json!({"op":"snapshot"})).unwrap();
    let v = wait_channel(&h, "down");
    assert!(
        v["channel"]["error"]
            .as_str()
            .unwrap()
            .contains("Host key verification failed"),
        "{v}"
    );
    fs::remove_file(h.home.join("fake/hostkey")).unwrap();
    wait_channel(&h, "up");
    let lines = spawns(&h);
    assert!(lines.len() >= 2);
    for line in lines {
        assert!(line.contains("-o BatchMode=yes"), "{line}");
        assert!(line.contains("-o StrictHostKeyChecking=yes"), "{line}");
        assert!(!line.contains("StrictHostKeyChecking=no"));
        assert!(!line.contains("accept-new"));
    }
}
#[test]
fn events_are_pushed_without_polling() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &[])]);
    connect(&h);
    wait_for("the remote row", || remote_rows(&h).len() == 1);
    assert_eq!(spawns(&h).len(), 1, "only the master ran ssh");
    push(&h, vec![row("r1", &["d1"])]);
    wait_for("the pushed item", || pending_ids(&h) == ["d1"]);
    assert_eq!(spawns(&h).len(), 1, "no ssh after the master is up");
    assert!(
        !h.home.join("fake/requests").exists(),
        "no request reached the remote"
    );
}
#[test]
fn version_window_accepts_current_and_previous() {
    for (protocol, state) in [
        (PROTOCOL, "up"),
        (PROTOCOL - 1, "up"),
        (PROTOCOL - 2, "version_mismatch"),
        (PROTOCOL + 1, "version_mismatch"),
        (u32::MAX, "version_mismatch"),
    ] {
        let h = fake_core(protocol);
        h.call(None, json!({"op":"snapshot"})).unwrap();
        let v = wait_channel(&h, state);
        if state == "up" {
            assert_eq!(v["status"], "reachable");
            assert_eq!(v["channel"]["remote_protocol"], protocol);
        } else {
            assert_eq!(v["status"], "version_mismatch");
            let error = v["channel"]["error"].as_str().unwrap();
            assert!(
                error.contains(&format!("remote protocol {protocol}")),
                "{error}"
            );
            assert!(
                error.contains(&format!("local protocol {PROTOCOL}")),
                "{error}"
            );
            let before = spawns(&h).len();
            let refused = remote(&h, json!({"op":"list"})).unwrap_err();
            assert!(refused.contains("version mismatch"), "{refused}");
            assert_eq!(
                spawns(&h).len(),
                before,
                "a mismatched machine gets no request"
            );
        }
        assert_eq!(v["channel"]["local_protocol"], PROTOCOL);
        // Nothing was sent to the remote core, so nothing restarted it.
        assert!(!h.home.join("fake/requests").exists());
    }
}
#[test]
fn remote_answer_through_relay_matches_local() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["allow-me", "deny-me"])]);
    connect(&h);
    wait_for("both items", || pending_ids(&h) == ["allow-me", "deny-me"]);
    let allow =
        json!({"op":"answer","item":"allow-me","answer":{"type":"allow_once"},"confirmed":true});
    let deny = json!({"op":"answer","item":"deny-me","answer":{"type":"deny"},"confirmed":false});
    remote(&h, allow.clone()).unwrap();
    remote(&h, deny.clone()).unwrap();
    // A repeated answer never leaves the local core.
    let before = spawns(&h).len();
    assert!(remote(&h, allow.clone()).is_err());
    assert!(
        remote(
            &h,
            json!({"op":"answer","item":"never-pushed","answer":{"type":"deny"}})
        )
        .is_err()
    );
    assert_eq!(spawns(&h).len(), before);
    let text = fs::read_to_string(h.home.join("fake/requests")).unwrap();
    assert!(!text.contains("always"), "{text}");
    let sent: Vec<Value> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(sent.len(), 2, "{text}");
    assert_eq!(sent[0]["request"], allow);
    assert_eq!(sent[1]["request"], deny);
    assert!(sent.iter().all(|s| s["protocol"] == PROTOCOL));
    // Both answers rode the master instead of opening their own connection.
    assert_eq!(
        spawns(&h)
            .iter()
            .filter(|s| s.contains("-o ControlMaster=no") && s.contains("ControlPath="))
            .count(),
        2
    );
    assert_eq!(masters(&h), 1);
}
#[test]
fn dropped_master_reconnects_and_misses_nothing() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a"])]);
    connect(&h);
    wait_for("a", || pending_ids(&h) == ["a"]);
    let pid = fs::read_to_string(h.home.join("fake/master.pid")).unwrap();
    assert!(
        Command::new("/bin/kill")
            .args(["-9", pid.trim()])
            .status()
            .unwrap()
            .success()
    );
    // Raised while no master runs.
    push(&h, vec![row("r1", &["a", "b"]), row("r2", &["c"])]);
    let mut seen = false;
    wait_for("reconnect", || {
        let state = machine(&h, "box")["channel"]["state"].clone();
        seen |= state == "reconnecting";
        seen && state == "up"
    });
    wait_for("the gap's items", || pending_ids(&h) == ["a", "b", "c"]);
    assert_eq!(masters(&h), 2);
    for _ in 0..5 {
        assert_eq!(pending_ids(&h), ["a", "b", "c"], "none lost or duplicated");
        thread::sleep(Duration::from_millis(50));
    }
}
#[test]
fn hostile_machine_inputs_rejected() {
    let h = fake_core(PROTOCOL);
    let long = "b".repeat(129);
    for alias in [
        "-oProxyCommand=touch /tmp/nunchiro-pwned",
        "-p",
        "--",
        "box -p 2222",
        " box",
        "box\n",
        "box\u{0}x",
        "ProxyCommand=sh",
        "me@box",
        "box:22",
        "",
        long.as_str(),
    ] {
        let error = h
            .call(
                None,
                json!({"op":"remote","machine":alias,"request":{"op":"list"}}),
            )
            .unwrap_err();
        assert!(
            error.contains("invalid machine alias"),
            "{alias:?}: {error}"
        );
        let error = h
            .call(None, json!({"op":"machine_status","label":alias}))
            .unwrap_err();
        assert!(
            error.contains("invalid machine alias"),
            "{alias:?}: {error}"
        );
    }
    assert!(spawns(&h).is_empty());
    // Hostile aliases in settings never reach ssh either.
    let bad = Harness::configured(
        &fake_shim(),
        Some(json!({"machines":{"-oProxyCommand=x":{"projects":{}},"a b":{"projects":{}}}})),
        None,
    );
    fs::create_dir(bad.home.join("fake")).unwrap();
    bad.call(None, json!({"op":"snapshot"})).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert!(spawns(&bad).is_empty());
    // Hostile relay lines are dropped; only well-formed rows of the remote's own items arrive.
    let mut junk = b"not json\n\xff\xfe\n[1,2]\n{\"type\":\"exec\",\"command\":\"touch /tmp/nunchiro-pwned\"}\n".to_vec();
    junk.extend_from_slice(b"{\"type\":\"hello\",\"protocol\":2,\"version\":\"9\"}\n{\"type\":\"sessions\",\"sessions\":\"nope\"}\n");
    junk.extend_from_slice(
        b"{\"op\":\"answer\",\"item\":\"ok\",\"answer\":{\"type\":\"allow_once\"}}\n",
    );
    fs::write(h.home.join("fake/junk"), junk).unwrap();
    let mut forged = row("r1", &["ok", "ok"]);
    let mut stray = row("other", &["stray"]);
    stray["pending"][0]["session_id"] = "r1".into();
    forged["pending"]
        .as_array_mut()
        .unwrap()
        .push(stray["pending"][0].clone());
    forged["pending"][2]["session_id"] = "elsewhere".into();
    push(
        &h,
        vec![
            forged,
            row("../escape", &["x"]),
            row("r1", &["dup"]),
            row("bad id", &["y"]),
        ],
    );
    connect(&h);
    wait_for("the clean row", || pending_ids(&h) == ["ok"]);
    assert_eq!(remote_rows(&h).len(), 1);
    assert!(
        !h.home.join("fake/requests").exists(),
        "no relay line answered anything"
    );
    assert!(!std::path::Path::new("/tmp/nunchiro-pwned").exists());
    // An oversize line drops the master; the channel reconnects and the core keeps serving.
    fs::write(h.home.join("fake/oversize"), "").unwrap();
    let pid = fs::read_to_string(h.home.join("fake/master.pid")).unwrap();
    Command::new("/bin/kill")
        .args(["-9", pid.trim()])
        .status()
        .unwrap();
    wait_for("the oversize line", || {
        !h.home.join("fake/oversize").exists()
    });
    wait_for("a clean reconnect", || masters(&h) >= 3);
    wait_channel(&h, "up");
    assert_eq!(pending_ids(&h), ["ok"]);
    assert!(h.cli(&["snapshot", "--json"]).status.success());
}
#[test]
fn session_token_cannot_start_a_master() {
    let h = fake_core(PROTOCOL);
    let session = h.call(None, json!({"op":"start","session":{"kind":"shell","project":h.home,"args":["/bin/sh","-c","printf 'TOKEN:%s\\n' \"$NUNCHIRO_TOKEN\"; exec cat"]}})).unwrap();
    let mut token = String::new();
    wait_for("the session token", || {
        let r = h
            .call(None, json!({"op":"read","id":session["session"]["id"]}))
            .unwrap();
        let data: Vec<u8> = serde_json::from_value(r["data"].clone()).unwrap();
        if let Some(t) = String::from_utf8_lossy(&data)
            .lines()
            .find_map(|l| l.split_once("TOKEN:").map(|(_, t)| t))
        {
            token = t.trim().into();
        }
        !token.is_empty()
    });
    h.call(Some(&token), json!({"op":"snapshot"})).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert!(spawns(&h).is_empty(), "a session token started ssh");
    assert!(machine(&h, "box")["channel"].is_null());
    connect(&h);
    assert_eq!(masters(&h), 1);
}
#[test]
fn real_relay_says_hello_and_takes_the_next_protocol_only() {
    use std::io::{BufRead, BufReader, Write};
    let h = Harness::new("exit 255");
    let mut c = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["machine", "relay", "--stream"])
        .env("NUNCHIRO_HOME", &h.home)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_MACHINE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let hello: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(hello["type"], "hello");
    assert_eq!(hello["protocol"], PROTOCOL);
    line.clear();
    out.read_line(&mut line).unwrap();
    let rows: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(rows["type"], "sessions");
    assert!(rows["sessions"].is_array());
    // Closing the master's stdin ends the relay.
    drop(c.stdin.take());
    assert!(c.wait().unwrap().success());
    for (protocol, ok) in [
        (PROTOCOL, true),
        (PROTOCOL + 1, true),
        (PROTOCOL + 2, false),
    ] {
        let mut c = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["machine", "relay"])
            .env("NUNCHIRO_HOME", &h.home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            c.stdin.take().unwrap(),
            "{}",
            json!({"version":"0.0.0-other","protocol":protocol,"request":{"op":"list"}})
        )
        .unwrap();
        let out = c.wait_with_output().unwrap();
        assert_eq!(out.status.success(), ok, "protocol {protocol}");
        if !ok {
            assert!(String::from_utf8_lossy(&out.stderr).contains("version mismatch"));
        }
    }
}
#[test]
fn v1a_remote_without_a_channel_is_a_version_mismatch() {
    let h = fake_core(PROTOCOL);
    fs::write(h.home.join("fake/v1a"), "").unwrap();
    h.call(None, json!({"op":"snapshot"})).unwrap();
    let v = wait_channel(&h, "version_mismatch");
    assert_eq!(v["status"], "version_mismatch");
    assert!(
        v["channel"]["error"]
            .as_str()
            .unwrap()
            .contains("protocol 1"),
        "{v}"
    );
    assert!(!h.home.join("fake/requests").exists());
}
#[test]
fn master_ends_when_the_core_dies() {
    let mut h = fake_core(PROTOCOL);
    connect(&h);
    let pid = fs::read_to_string(h.home.join("fake/master.pid")).unwrap();
    h.core.kill().unwrap();
    h.core.wait().unwrap();
    wait_for("the master to end", || {
        !Command::new("/bin/kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    });
}
#[test]
fn a_push_read_before_the_answer_landed_does_not_offer_it_again() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a", "b"])]);
    connect(&h);
    wait_for("both items", || pending_ids(&h) == ["a", "b"]);
    remote(
        &h,
        json!({"op":"answer","item":"a","answer":{"type":"deny"}}),
    )
    .unwrap();
    // The remote still lists `a` in a push built before the answer reached it.
    push(&h, vec![row("r1", &["a", "b", "c"])]);
    wait_for("c", || pending_ids(&h).contains(&"c".to_string()));
    assert_eq!(pending_ids(&h), ["b", "c"]);
    assert!(
        remote(
            &h,
            json!({"op":"answer","item":"a","answer":{"type":"deny"}})
        )
        .is_err()
    );
    // Once a push no longer holds it, the remote is done with it; a later item with that id shows again.
    push(&h, vec![row("r1", &["b"])]);
    wait_for("a gone", || pending_ids(&h) == ["b"]);
    push(&h, vec![row("r1", &["a", "b"])]);
    wait_for("a again", || pending_ids(&h) == ["a", "b"]);
    let text = fs::read_to_string(h.home.join("fake/requests")).unwrap();
    assert_eq!(text.lines().filter(|l| !l.is_empty()).count(), 1, "{text}");
}
// V2-12m-a r2
#[test]
fn answer_stays_listed_when_remembering_the_machine_fails() {
    use std::os::unix::fs::PermissionsExt;
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a"])]);
    connect(&h);
    wait_for("a", || pending_ids(&h) == ["a"]);
    // `machines.json` cannot be written while the data folder is read-only.
    fs::set_permissions(&h.home, fs::Permissions::from_mode(0o500)).unwrap();
    let result = remote(
        &h,
        json!({"op":"answer","item":"a","answer":{"type":"deny"}}),
    );
    fs::set_permissions(&h.home, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err(), "{result:?}");
    assert_eq!(pending_ids(&h), ["a"]);
    assert!(!h.home.join("fake/requests").exists());
}
#[test]
fn applied_answer_with_a_lost_reply_is_answered_once() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a"])]);
    connect(&h);
    wait_for("a", || pending_ids(&h) == ["a"]);
    let answer = json!({"op":"answer","item":"a","answer":{"type":"deny"}});
    fs::write(h.home.join("fake/lost-reply"), "").unwrap();
    assert!(remote(&h, answer.clone()).is_err());
    // Not known to have landed, so it is offered again.
    assert_eq!(pending_ids(&h), ["a"]);
    fs::remove_file(h.home.join("fake/lost-reply")).unwrap();
    // The relay took the first answer; the retry is not applied again.
    fs::write(h.home.join("fake/reply"), r#"{"Err":"already answered"}"#).unwrap();
    remote(&h, answer.clone()).unwrap();
    assert!(pending_ids(&h).is_empty());
    assert!(remote(&h, answer).is_err(), "the row is gone");
}
#[test]
fn answer_to_an_item_the_remote_no_longer_holds_is_refused_and_dropped() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a", "b"])]);
    connect(&h);
    wait_for("a and b", || pending_ids(&h) == ["a", "b"]);
    fs::write(h.home.join("fake/reply"), r#"{"Err":"decision not found"}"#).unwrap();
    let error = remote(
        &h,
        json!({"op":"answer","item":"a","answer":{"type":"deny"}}),
    )
    .unwrap_err();
    assert!(error.contains("decision not found"), "{error}");
    assert_eq!(pending_ids(&h), ["b"]);
}
#[test]
fn relay_takes_one_answer_per_item() {
    use std::io::Write;
    let p = Pair::new();
    let token = p.coordinator();
    let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let mut item = Value::Null;
    wait_for("the remote item", || {
        let rows = p.local.call(None, json!({"op":"snapshot"})).unwrap();
        if let Some(row) = rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty())
        {
            item = row["pending"][0]["id"].clone();
        }
        !item.is_null()
    });
    let answer = json!({"op":"answer","item":item,"answer":{"type":"deny"}});
    p.call(None, answer.clone()).unwrap();
    let relay = |request: &Value| -> Value {
        let mut c = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["machine", "relay"])
            .env("NUNCHIRO_HOME", &p.remote.home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(
            c.stdin.take().unwrap(),
            "{}",
            json!({"version":env!("CARGO_PKG_VERSION"),"protocol":PROTOCOL,"request":request})
        )
        .unwrap();
        serde_json::from_slice(&c.wait_with_output().unwrap().stdout).unwrap()
    };
    // The same answer again never reaches the remote queue.
    assert_eq!(relay(&answer)["Err"], "already answered");
    // A refused answer releases its claim: the queue answers each try itself.
    let unknown = json!({"op":"answer","item":"never-pending","answer":{"type":"deny"}});
    for _ in 0..2 {
        assert_eq!(relay(&unknown)["Err"], "decision not found");
    }
    assert_eq!(
        relay(&json!({"op":"answer","item":"../x","answer":{"type":"deny"}}))["Err"],
        "invalid decision id"
    );
}
// V2-12m-a r3
fn remote_item(p: &Pair, child: &Value) -> String {
    let mut item = String::new();
    wait_for("the remote item", || {
        let rows = p.local.call(None, json!({"op":"snapshot"})).unwrap();
        if let Some(row) = rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == child["id"] && !s["pending"].as_array().unwrap().is_empty())
        {
            item = row["pending"][0]["id"].as_str().unwrap().into();
        }
        !item.is_empty()
    });
    // Queue ids are `store::new_id` UUIDs: within the relay claim's 80-character `[A-Za-z0-9-]` limit.
    assert_eq!(item.len(), 36);
    assert!(item.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
    item
}
fn listed(p: &Pair, item: &str) -> bool {
    p.local.call(None, json!({"op":"snapshot"})).unwrap()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| {
            s["pending"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == item)
        })
}
fn relay_once(home: &PathBuf, request: &Value) -> Value {
    use std::io::Write;
    let mut c = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["machine", "relay"])
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_MACHINE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        c.stdin.take().unwrap(),
        "{}",
        json!({"version":env!("CARGO_PKG_VERSION"),"protocol":PROTOCOL,"request":request})
    )
    .unwrap();
    serde_json::from_slice(&c.wait_with_output().unwrap().stdout).unwrap()
}
#[test]
fn stale_claim_with_the_item_still_pending_applies_once() {
    use std::os::unix::fs::PermissionsExt;
    let p = Pair::new();
    let token = p.coordinator();
    let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let item = remote_item(&p, &child);
    // An earlier relay claimed this answer and died before applying it.
    let claims = p.remote.home.join("relay-answered");
    fs::create_dir(&claims).unwrap();
    fs::set_permissions(&claims, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(claims.join(&item), "").unwrap();
    let answer = json!({"op":"answer","item":item,"answer":{"type":"deny"}});
    p.call(None, answer.clone()).unwrap();
    wait_for("the row to go", || !listed(&p, &item));
    // The remote core itself applied it: its queue no longer holds the item.
    let remote_rows = p.remote.call(None, json!({"op":"snapshot"})).unwrap();
    assert!(
        !remote_rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["pending"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == item)),
        "the stale claim blocked the answer"
    );
    // Applied once: the remote no longer holds it, so another try is "already answered".
    assert_eq!(
        relay_once(&p.remote.home, &answer)["Err"],
        "already answered"
    );
}
#[test]
fn stale_claim_after_the_answer_applied_reports_already_answered() {
    let p = Pair::new();
    let token = p.coordinator();
    let child=p.call(Some(&token),json!({"op":"start","session":{"kind":"claude","project":p.project,"args":["--fixture-permission"]}})).unwrap()["session"].clone();
    let item = remote_item(&p, &child);
    let answer = json!({"op":"answer","item":item,"answer":{"type":"deny"}});
    // Applied by a relay whose reply never got back; its claim stays.
    assert_eq!(relay_once(&p.remote.home, &answer)["Ok"]["type"], "ack");
    // The retry is not applied again (local mapping of this reply: `applied_answer_with_a_lost_reply_is_answered_once`).
    assert_eq!(
        relay_once(&p.remote.home, &answer)["Err"],
        "already answered"
    );
    wait_for("the row to go", || !listed(&p, &item));
}
#[test]
fn a_second_push_still_listing_an_answered_item_shows_it_again() {
    let h = fake_core(PROTOCOL);
    push(&h, vec![row("r1", &["a"])]);
    connect(&h);
    wait_for("a", || pending_ids(&h) == ["a"]);
    remote(
        &h,
        json!({"op":"answer","item":"a","answer":{"type":"deny"}}),
    )
    .unwrap();
    // One push built before the answer landed: still hidden.
    push(&h, vec![row("r1", &["a", "b"])]);
    wait_for("b", || pending_ids(&h).contains(&"b".to_string()));
    assert_eq!(pending_ids(&h), ["b"]);
    // A second push that still lists it: the remote still waits, so it shows again.
    push(&h, vec![row("r1", &["a", "b", "c"])]);
    wait_for("a again", || pending_ids(&h) == ["a", "b", "c"]);
}
#[cfg(target_os = "macos")]
mod ssh_login {
    use super::*;
    // A relay that an SSH login runs must not start the core as that login's child: on macOS such a core, and every agent
    // it starts, cannot read the login keychain. The core is started through the user's login session (a one-shot launchd
    // job); `launchctl` here is a script that stands in for it.
    struct SshLogin {
        local: Harness,
        remote_home: PathBuf,
    }
    impl SshLogin {
        /// `launchctl`: the script's body; it gets the relay's environment (`NUNCHIRO_HOME` is the remote home).
        fn new(launchctl: &str) -> Self {
            use std::os::unix::fs::PermissionsExt;
            let remote_home = home::short("machine");
            let script = remote_home.join("launchctl");
            fs::write(
                &script,
                format!(
                    "#!/bin/sh\necho \"$@\" >> \"$NUNCHIRO_HOME/launchctl.log\"\n{launchctl}\n"
                ),
            )
            .unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            let shim = format!(
                "export SSH_CONNECTION='192.0.2.1 50000 192.0.2.2 22' NUNCHIRO_LAUNCHCTL='{}'\nexec '{}' \"$@\"",
                script.display(),
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../scripts/scenario/fake-ssh")
                    .display()
            );
            let local = Harness::configured(
                &shim,
                Some(json!({"machines":{"other":{"projects":{}}}})),
                Some(&remote_home),
            );
            // The owner's first snapshot opens the channel; its relay finds no core on the other side and starts one.
            local.call(None, json!({"op":"snapshot"})).unwrap();
            wait_for("the remote core", || {
                std::os::unix::net::UnixStream::connect(remote_home.join("core.sock")).is_ok()
            });
            Self { local, remote_home }
        }
        fn started_env(&self) -> Value {
            let record = fs::read(self.remote_home.join("core.start.json")).unwrap();
            serde_json::from_slice::<Value>(&record).unwrap()["env"].clone()
        }
        fn launchctl_log(&self) -> String {
            fs::read_to_string(self.remote_home.join("launchctl.log")).unwrap_or_default()
        }
    }
    impl Drop for SshLogin {
        fn drop(&mut self) {
            let _ = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
                .args(["serve", "stop", "--yes"])
                .env("NUNCHIRO_HOME", &self.remote_home)
                .env_remove("NUNCHIRO_TOKEN")
                .env_remove("NUNCHIRO_MACHINE")
                .output();
            let until = Instant::now() + Duration::from_secs(5);
            while self.remote_home.join("core.sock").exists() && Instant::now() < until {
                thread::sleep(Duration::from_millis(20));
            }
            let _ = fs::remove_dir_all(&self.remote_home);
        }
    }
    #[test]
    fn relay_in_an_ssh_login_starts_the_core_through_the_login_session() {
        // launchd runs the job with its own environment: nothing of the SSH login is in it.
        let p = SshLogin::new(
            "[ \"$1\" = bootstrap ] || exit 0\ncp \"$3\" \"$NUNCHIRO_HOME/job.plist\"\nenv -u SSH_CONNECTION -u SSH_CLIENT -u SSH_TTY -u NUNCHIRO_LAUNCHCTL \"$NUNCHIRO_BIN\" serve start --here >/dev/null 2>&1 &",
        );
        let uid = unsafe { libc::getuid() };
        let log = p.launchctl_log();
        assert!(log.contains(&format!("bootstrap gui/{uid} ")), "{log}");
        let job = fs::read_to_string(p.remote_home.join("job.plist")).unwrap();
        assert!(
            job.contains("<string>serve</string><string>start</string><string>--here</string>"),
            "{job}"
        );
        assert!(
            job.contains(&format!(
                "<key>NUNCHIRO_HOME</key><string>{}</string>",
                p.remote_home.display()
            )),
            "{job}"
        );
        assert!(p.started_env()["SSH_CONNECTION"].is_null());
        // Nothing stays behind: the job is removed from launchd, and its file is gone.
        wait_for("the job's removal", || {
            p.launchctl_log()
                .contains(&format!("bootout gui/{uid}/dev.nunchiro.core-start."))
        });
        let file = log.lines().next().unwrap().rsplit(' ').next().unwrap();
        assert!(
            file.ends_with(".plist") && !std::path::Path::new(file).exists(),
            "{log}"
        );
        // The rows arrive and the machine reads as usual.
        wait_for("the channel", || {
            machine(&p.local, "other")["channel"]["state"] == "up"
        });
        assert!(machine(&p.local, "other")["channel"]["error"].is_null());
    }
    #[test]
    fn core_started_inside_an_ssh_login_is_reported_on_the_driving_machine() {
        // Nobody is logged in at that Mac: launchd has no login session to start the job in.
        let p = SshLogin::new("[ \"$1\" != bootstrap ] || exit 125");
        assert!(p.started_env()["SSH_CONNECTION"].is_string());
        let mut last = Value::Null;
        wait_for("the sign-in note", || {
            last = machine(&p.local, "other");
            last["channel"]["error"]
                .as_str()
                .is_some_and(|e| e.contains("may not be signed in"))
        });
        assert_eq!(last["channel"]["state"], "up", "{last}");
        assert_eq!(last["status"], "reachable", "{last}");
        let note = last["channel"]["error"].as_str().unwrap();
        assert!(
            note.contains("other") && note.contains("serve restart"),
            "{note}"
        );
    }
}

/// The daily copy of the task database goes from core to core: only the relay of the other Mac brings it. The owner's own
/// commands and an agent that may use the other Mac cannot send one.
#[test]
fn a_copy_of_the_task_database_comes_only_over_the_relay() {
    use std::io::Write;
    let p = Pair::remote_env(&[("NUNCHIRO_TEST_ALLOW_FAKE_SSH_RELAY", "1")]);
    let put = |step: Value| json!({"op":"store_copy_put","source":"mac-1","step":step});
    let begin = put(json!({"do":"begin","made":1,"bytes":3,"sha256":"0","store":"s","head":1}));
    let agent = p.coordinator();
    for token in [None, Some(&*agent)] {
        assert!(p.call(token, begin.clone()).is_err());
        assert!(p.local.call(token, begin.clone()).is_err());
    }
    let from = p.remote.home.join("nunchiro.db.from");
    assert!(!from.exists());
    let relay = |request: Value| -> Value {
        let mut relay = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["machine", "relay"])
            .env("NUNCHIRO_HOME", &p.remote.home)
            .env_remove("NUNCHIRO_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let line = json!({"protocol":PROTOCOL,"request":request});
        writeln!(relay.stdin.take().unwrap(), "{line}").unwrap();
        serde_json::from_slice(&relay.wait_with_output().unwrap().stdout).unwrap()
    };
    assert_eq!(relay(begin)["Ok"]["type"], "ack");
    // The largest piece fits into one request.
    let data = "A".repeat(256 * 1024 / 3 * 4);
    let piece = relay(put(json!({"do":"piece","at":0,"data":data})));
    assert_eq!(piece["Err"], "the copy is longer than announced");
    let end = relay(put(json!({"do":"finish"})));
    assert_eq!(end["Err"], "no copy is on its way: begin again");
    assert!(from.join("mac-1").is_dir());
}
