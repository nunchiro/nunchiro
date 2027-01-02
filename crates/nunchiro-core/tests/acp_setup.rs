//! V2-4b: the owner's ACP setup requests (`acp_agents`, `acp_agent_check`, `acp_agent_add`, `acp_agent_login`), the
//! failed-start cards, and the hand-off to a named ACP agent, through a real `serve` over the owner socket with the
//! fake ACP agent of V2-4a (`fixtures/acp/fake_agent.py`).
#[path = "fixtures/home.rs"]
mod home;
use home::cli;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};

fn cli() -> PathBuf {
    cli::path()
}
fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_agent.py")
}

struct Core {
    home: PathBuf,
    project: PathBuf,
    log: PathBuf,
    process: Option<Child>,
}
impl Core {
    /// A core whose `agents.toml` holds `toml` (`{fake}` is replaced by a fake agent entry's command and args).
    fn new(tag: &str, toml: &str) -> Self {
        Self::with_path(tag, toml, |_| None)
    }
    /// `path` makes the core's PATH from the project folder (fake binaries live there).
    fn with_path(tag: &str, toml: &str, path: impl Fn(&Path) -> Option<String>) -> Self {
        Self::spawned(tag, toml, path, &[])
    }
    /// With these extra variables in the core's environment.
    fn with_env(tag: &str, env: &[(&str, &str)]) -> Self {
        Self::spawned(tag, "", |_| None, env)
    }
    fn spawned(
        tag: &str,
        toml: &str,
        path: impl Fn(&Path) -> Option<String>,
        env: &[(&str, &str)],
    ) -> Self {
        let home = home::short(tag);
        let project = home::short(&format!("{tag}p"));
        let path = path(&project).unwrap_or_else(|| "/usr/bin:/bin".into());
        let log = home.join("agent.log");
        let fake = format!(
            "command = \"/usr/bin/python3\"\nargs = [{:?}, {:?}",
            fixture().display().to_string(),
            log.display().to_string()
        );
        if !toml.is_empty() {
            fs::write(home.join("agents.toml"), toml.replace("{fake}", &fake)).unwrap();
        }
        let process = home::git_env::scrubbed(cli())
            .arg("serve")
            .env("NUNCHIRO_HOME", &home)
            .env("CLAUDE_CONFIG_DIR", home.join("claude-home"))
            .env("PATH", path)
            .env("ACP_TEST_ALLOWED", "yes")
            .env("ACP_TEST_SECRET", "must-not-reach-the-agent")
            .envs(env.iter().copied())
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_WINDOW_ORIGINS")
            .env("NUNCHIRO_SSH", "/usr/bin/false")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(home.join("core.log")).unwrap())
            .spawn()
            .unwrap();
        let core = Self {
            home,
            project,
            log,
            process: Some(process),
        };
        let until = Instant::now() + Duration::from_secs(30);
        while core.raw(json!({"op":"snapshot"}))["Ok"]["type"] != "snapshot" {
            assert!(Instant::now() < until, "core did not become ready");
            thread::sleep(Duration::from_millis(20));
        }
        core
    }
    fn raw(&self, request: Value) -> Value {
        let token = fs::read_to_string(self.home.join("core.token")).unwrap_or_default();
        self.raw_as(&token, request)
    }
    fn raw_as(&self, token: &str, request: Value) -> Value {
        let Ok(mut s) = UnixStream::connect(self.home.join("core.sock")) else {
            return Value::Null;
        };
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let line = json!({"token": token, "request": request}).to_string() + "\n";
        s.write_all(line.as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = BufReader::new(s).read_line(&mut reply);
        serde_json::from_str(&reply).unwrap_or(Value::Null)
    }
    fn ok(&self, request: Value) -> Value {
        let reply = self.raw(request.clone());
        assert!(reply["Ok"].is_object(), "{request} -> {reply}");
        reply["Ok"].clone()
    }
    fn err(&self, request: Value) -> String {
        let reply = self.raw(request.clone());
        reply["Err"]
            .as_str()
            .unwrap_or_else(|| panic!("{request} -> {reply}"))
            .to_string()
    }
    /// The entry of the fake agent with `modes` after the log path (see the fixture's usage line).
    fn fake(&self, name: &str, modes: &[&str], env: &[&str]) -> Value {
        let mut args = vec![
            fixture().display().to_string(),
            self.log.display().to_string(),
        ];
        args.extend(modes.iter().map(|m| m.to_string()));
        json!({"name":name,"command":"/usr/bin/python3","args":args,"env":env})
    }
    /// For a failed assert on a check: its reply, what the fake agent read and wrote at its start, and the core's log.
    fn check_evidence(&self, reply: &Value) -> String {
        let read = |path: PathBuf| fs::read_to_string(path).unwrap_or_else(|e| format!("<{e}>"));
        format!(
            "reply {reply}\nagent log: {}\nagent info: {}\ncore log: {}",
            read(self.log.clone()),
            read(PathBuf::from(format!("{}.info", self.log.display()))),
            read(self.home.join("core.log"))
        )
    }
    fn status(&self, name: &str) -> Value {
        self.ok(json!({"op":"acp_agent_status","name":name}))["view"].clone()
    }
    fn approve(&self, name: &str) -> String {
        let hash = self.status(name)["hash"].as_str().unwrap().to_string();
        self.ok(json!({"op":"acp_agent_grant","name":name,"hash":hash}));
        hash
    }
    fn start(&self, name: &str) -> Value {
        self.raw(
            json!({"op":"start","session":{"kind":"acp","project":self.project,"args":[name],
            "model":null,"effort":null,"resume":null}}),
        )
    }
    fn session(&self, id: &str) -> Value {
        self.ok(json!({"op":"snapshot"}))["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    }
    fn sessions(&self) -> Vec<Value> {
        self.ok(json!({"op":"snapshot"}))["sessions"]
            .as_array()
            .unwrap()
            .clone()
    }
    fn wait_state(&self, id: &str, state: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let session = self.session(id);
            if session["state"] == state {
                return session;
            }
            assert!(Instant::now() < until, "{session}");
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn file(&self, name: &str) -> Option<Vec<u8>> {
        fs::read(self.home.join(name)).ok()
    }
    /// A token of a running session (a shell that prints its own).
    fn session_token(&self) -> String {
        let path = self.home.join("session.token");
        let script = format!(
            "printf %s \"$NUNCHIRO_TOKEN\" > {}; exec sleep 60",
            path.display()
        );
        let r = self.raw(
            json!({"op":"start","session":{"kind":"shell","project":self.project,
            "args":["/bin/sh","-c",script],"model":null,"effort":null,"resume":null}}),
        );
        assert!(r["Ok"].is_object(), "{r}");
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(token) = fs::read_to_string(&path)
                && token.len() > 20
            {
                return token;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.raw(json!({"op":"stop"}));
        if let Some(mut process) = self.process.take() {
            let until = Instant::now() + Duration::from_secs(10);
            while process.try_wait().unwrap().is_none() && Instant::now() < until {
                thread::sleep(Duration::from_millis(20));
            }
            let _ = process.kill();
            let _ = process.wait();
        }
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.home);
            let _ = fs::remove_dir_all(&self.project);
        }
    }
}

const FAKE: &str = "[[agent]]\nname = \"fake\"\n{fake}]\nenv = [\"ACP_TEST_ALLOWED\"]\n";

fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// A fake `--version` binary named `name` in `dir`.
fn binary(dir: &Path, name: &str, version: &str) {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

// ---------------------------------------------------------------------------------------------------------------
// A1, A2: the known list and the rows

#[test]
fn acp_agents_list_rows() {
    let core = Core::with_path("setup-rows", FAKE, |project| {
        let bin = project.join("bin");
        binary(&bin, "grok", "grok 1.2.3");
        binary(&bin, "claude", "claude 2.3.1");
        Some(format!("{}:/usr/bin:/bin", bin.display()))
    });
    core.approve("fake");
    let reply = core.ok(json!({"op":"acp_agents"}));
    assert_eq!(reply["type"], "acp_agents", "{reply}");
    assert_eq!(
        reply["file"],
        core.home.join("agents.toml").display().to_string()
    );
    let terminal = reply["terminal"].as_array().unwrap();
    let agents: Vec<_> = terminal
        .iter()
        .map(|f| f["agent"].as_str().unwrap())
        .collect();
    assert_eq!(agents, ["claude", "codex"], "{reply}");
    assert_eq!(terminal[0]["found"], true);
    assert_eq!(terminal[0]["version"], "claude 2.3.1");
    let rows = reply["acp"].as_array().unwrap();
    let row = |name: &str| {
        rows.iter()
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {reply}"))
    };
    let grok = row("grok");
    assert_eq!(grok["source"], "known");
    assert_eq!(grok["label"], "Grok");
    assert_eq!(grok["acp"], true);
    assert_eq!(grok["args"], json!(["agent", "stdio"]));
    assert_eq!(grok["env"], json!(["XAI_API_KEY"]));
    assert!(grok["found_path"].as_str().unwrap().ends_with("/bin/grok"));
    assert_eq!(grok["version"], "grok 1.2.3");
    assert!(grok["state"].is_null(), "not in agents.toml yet: {grok}");
    let cursor = row("cursor");
    assert!(cursor["found_path"].is_null());
    assert_eq!(
        cursor["install_url"],
        "https://cursor.com/docs/cli/overview"
    );
    assert_eq!(row("hermes")["args"], json!(["acp"]));
    assert_eq!(row("openrouter")["source"], "service");
    // The custom row, approved: its state and hash come from the approval.
    let fake = row("fake");
    assert_eq!(fake["source"], "custom");
    assert_eq!(fake["state"], "approved");
    assert_eq!(fake["hash"], core.status("fake")["hash"]);
    // No Claude template ships (spec).
    assert!(
        rows.iter()
            .all(|r| !r["name"].as_str().unwrap().contains("claude")
                && !r["command"].as_str().unwrap().contains("claude")),
        "{reply}"
    );
}

#[test]
fn acp_agents_listing_never_runs_an_unapproved_entry() {
    let core = Core::new("setup-noexec", "");
    // A command an agents.toml entry names runs for a listing only once a human approved it.
    let ran = core.home.join("ran.txt");
    let script = core.home.join("probe.sh");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho ran >> {}\necho 'probe 1.0'\n",
            ran.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    core.ok(
        json!({"op":"acp_agent_add","entry":{"name":"probe","command":script,"args":[],"env":[]}}),
    );
    let row = |reply: &Value| {
        reply["acp"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "probe")
            .unwrap()
            .clone()
    };
    let listed = row(&core.ok(json!({"op":"acp_agents"})));
    assert_eq!(listed["found_path"], script.display().to_string());
    assert!(listed["version"].is_null(), "{listed}");
    assert!(!ran.exists(), "an unapproved entry was run for a listing");
    // Approved, then changed again: run only while it is approved as it stands.
    core.approve("probe");
    assert_eq!(
        row(&core.ok(json!({"op":"acp_agents"})))["version"],
        "probe 1.0"
    );
    assert!(ran.exists());
    fs::remove_file(&ran).unwrap();
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("args = []", "args = [\"x\"]"),
    )
    .unwrap();
    let changed = row(&core.ok(json!({"op":"acp_agents"})));
    assert_eq!(changed["state"], "changed");
    assert!(changed["version"].is_null() && !ran.exists(), "{changed}");
}

#[test]
fn acp_agents_known_entry_takes_the_agents_toml_content() {
    let core = Core::new(
        "setup-known",
        "[[agent]]\nname = \"hermes\"\ncommand = \"/opt/hermes/bin/hermes\"\nargs = [\"--acp-v1\"]\nenv = [\"MY_KEY\"]\n",
    );
    let reply = core.ok(json!({"op":"acp_agents"}));
    let rows = reply["acp"].as_array().unwrap();
    let hermes = rows.iter().find(|r| r["name"] == "hermes").unwrap();
    assert_eq!(hermes["command"], "/opt/hermes/bin/hermes");
    assert_eq!(hermes["args"], json!(["--acp-v1"]));
    assert_eq!(hermes["env"], json!(["MY_KEY"]));
    assert_eq!(hermes["state"], "unapproved");
    assert_eq!(hermes["source"], "known");
    assert_eq!(rows.iter().filter(|r| r["name"] == "hermes").count(), 1);
}

// ---------------------------------------------------------------------------------------------------------------
// Every new request is the owner's alone

#[test]
fn acp_new_requests_owner_only() {
    let core = Core::new("setup-owner", "");
    let token = core.session_token();
    let entry = core.fake("fake", &[], &["ACP_TEST_ALLOWED"]);
    let requests = [
        json!({"op":"acp_agents"}),
        json!({"op":"acp_agent_check","entry":entry}),
        json!({"op":"acp_agent_add","entry":entry}),
        json!({"op":"acp_agent_login","name":"fake","project":core.project}),
        // Ticket 358: sign-in and sign-out run the agent and change its login: never a session's or a remote's.
        json!({"op":"acp_agent_sign_in","name":"fake","method":"oauth","project":core.project}),
        json!({"op":"acp_agent_sign_in_state","attempt":"x"}),
        json!({"op":"acp_agent_sign_in_state","attempt":"x","callback":"http://127.0.0.1:5000/?state=s&code=c"}),
        json!({"op":"acp_agent_sign_in_cancel","attempt":"x"}),
        json!({"op":"acp_agent_sign_out","name":"fake"}),
        // The test message runs the agent and spends its allowance.
        json!({"op":"acp_agent_try","name":"fake"}),
    ];
    // The agent CLI in a session also reads the owner token from core.token: the peer check swaps it for the
    // session's, so it is the same session caller.
    let script: String = requests
        .iter()
        .enumerate()
        .map(|(n, r)| {
            format!(
                "printf '{{\"token\":\"%s\",\"request\":%s}}\\n' \"$(cat \"$NUNCHIRO_HOME/core.token\")\" '{r}' \
                 | /usr/bin/nc -U \"$NUNCHIRO_HOME/core.sock\" > \"$NUNCHIRO_HOME/cli-{n}.out\"\n"
            )
        })
        .collect::<String>()
        + "exec sleep 30\n";
    let started = core.raw(
        json!({"op":"start","session":{"kind":"shell","project":core.project,
        "args":["/bin/sh","-c",script],"model":null,"effort":null,"resume":null}}),
    );
    assert!(started["Ok"].is_object(), "{started}");
    for (n, request) in requests.iter().enumerate() {
        let op = request["op"].as_str().unwrap();
        let reply = core.raw_as(&token, request.clone());
        assert_eq!(
            reply["Err"], "operation not granted",
            "session token {op}: {reply}"
        );
        let remote = core.raw(json!({"op":"remote","machine":"m","request":request}));
        assert!(
            remote["Err"]
                .as_str()
                .unwrap_or_default()
                .contains("local owner-only"),
            "remote {op}: {remote}"
        );
        let until = Instant::now() + Duration::from_secs(10);
        let out = loop {
            if let Some(out) = core.file(&format!("cli-{n}.out")).filter(|o| !o.is_empty()) {
                break String::from_utf8(out).unwrap();
            }
            assert!(
                Instant::now() < until,
                "the agent CLI got no answer for {op}"
            );
            thread::sleep(Duration::from_millis(20));
        };
        assert!(
            out.contains("operation not granted"),
            "agent CLI {op}: {out}"
        );
    }
    assert!(
        core.file("agents.toml").is_none(),
        "an add reached the file"
    );
    // The owner socket is accepted (a refused login for an unapproved agent is not a grant refusal).
    assert!(core.ok(requests[0].clone())["acp"].is_array());
    assert!(core.ok(requests[1].clone())["type"] == "acp_check");
    assert!(core.ok(requests[2].clone())["view"]["name"] == "fake");
    assert!(
        core.err(requests[3].clone())
            .contains("approve the agent first")
    );
}

// ---------------------------------------------------------------------------------------------------------------
// A3: the check before approval

#[test]
fn acp_check_handshake_reports_time_capabilities_and_sign_in() {
    let core = Core::new("setup-check", "");
    let entry = core.fake("fake", &["load"], &[]);
    let reply = core.ok(json!({"op":"acp_agent_check","entry":entry}));
    assert_eq!(reply["type"], "acp_check", "{reply}");
    assert!(
        reply["found_path"].as_str().unwrap().ends_with("python3"),
        "{reply}"
    );
    assert!(
        reply["version"].as_str().unwrap().starts_with("Python"),
        "{reply}"
    );
    assert!(reply["acp_v1_ms"].as_u64().is_some(), "{reply}");
    assert_eq!(
        reply["capabilities"],
        json!(["loadSession", "promptCapabilities.image"]),
        "{reply}"
    );
    assert_eq!(reply["signed_in"], true, "{reply}");
    assert!(reply["error"].is_null(), "{reply}");
    // A signed-out agent: the auth error is shown, redacted.
    let reply = core.ok(json!({"op":"acp_agent_check","entry":core.fake("fake", &["auth"], &[])}));
    assert_eq!(reply["signed_in"], false, "{reply}");
    assert!(reply["acp_v1_ms"].as_u64().is_some(), "{reply}");
    assert!(
        reply["error"].as_str().unwrap().contains("auth_required"),
        "{reply}"
    );
    // A v2-only agent: no v1 answer.
    let reply = core.ok(json!({"op":"acp_agent_check","entry":core.fake("fake", &["v2"], &[])}));
    assert!(
        reply["acp_v1_ms"].is_null() && reply["signed_in"].is_null(),
        "{reply}"
    );
    assert!(
        reply["error"].as_str().unwrap().contains("version"),
        "{reply}"
    );
}

#[test]
fn acp_check_handshake_confined() {
    let core = Core::new("setup-conf", "");
    fs::write(core.home.join("agents.toml"), "# mine\n").unwrap();
    let before = (core.file("approvals.json"), core.file("agents.toml"));
    // The core cwd and env stay out of reach: only the entry's allowed names, a fresh empty folder, no answer to a
    // file or terminal request.
    let entry = core.fake("fake", &["info", "fsask"], &["ACP_TEST_ALLOWED"]);
    let reply = core.ok(json!({"op":"acp_agent_check","entry":entry}));
    assert_eq!(reply["signed_in"], true, "{reply}");
    let info: Value =
        serde_json::from_slice(&fs::read(format!("{}.info", core.log.display())).unwrap()).unwrap();
    let cwd = PathBuf::from(info["cwd"].as_str().unwrap());
    assert_eq!(cwd.parent().unwrap(), core.home.join("acp-check"), "{info}");
    assert!(!cwd.exists(), "the check folder was left behind");
    let env = info["env"].to_string();
    assert!(env.contains("ACP_TEST_ALLOWED"), "{env}");
    for name in ["ACP_TEST_SECRET", "NUNCHIRO_SSH", "NUNCHIRO_HOME", "PATH"] {
        assert!(
            !env.contains(&format!("\"{name}\"")),
            "{name} leaked: {env}"
        );
    }
    // The agent asked for a file and a terminal before the session started; nothing answered.
    let log = fs::read_to_string(&core.log).unwrap();
    assert!(log.contains("session/new"), "{log}");
    let answers: Vec<Value> = log
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|m| m.get("method").is_none() && m.get("id").is_some_and(|id| id.is_string()))
        .collect();
    assert!(
        answers.is_empty(),
        "the check answered the agent: {answers:?}"
    );
    assert!(!Path::new(&format!("{}.terminal", core.log.display())).exists());
    // Never reads or writes the approvals file or agents.toml.
    assert_eq!(
        (core.file("approvals.json"), core.file("agents.toml")),
        before
    );
    // The `--version` run is confined alike: allowed env names only, in the same empty folder.
    let wrapper = core.home.join("wrap.sh");
    let seen = core.home.join("version.env");
    fs::write(&wrapper, format!("#!/bin/sh\nif [ \"$1\" = --version ]; then env > {} ; pwd >> {}; echo 'wrap 9.9'; exit 0; fi\nexec /usr/bin/python3 {} {}\n", seen.display(), seen.display(), fixture().display(), core.log.display())).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let reply = core.ok(json!({"op":"acp_agent_check","entry":{"name":"w","command":wrapper,"args":[],"env":["ACP_TEST_ALLOWED"]}}));
    assert_eq!(reply["version"], "wrap 9.9", "{reply}");
    let text = fs::read_to_string(&seen).unwrap();
    assert!(text.contains("ACP_TEST_ALLOWED=yes"), "{text}");
    for name in [
        "ACP_TEST_SECRET=",
        "NUNCHIRO_HOME=",
        "NUNCHIRO_SSH=",
        "HOME=",
    ] {
        assert!(
            !text.contains(name),
            "{name} reached the version run: {text}"
        );
    }
    assert!(text.contains("/acp-check/"), "{text}");
    // The agent's process group is gone.
    let pid = info["pid"].as_i64().unwrap() as i32;
    let until = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        assert!(Instant::now() < until, "agent {pid} outlived the check");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn acp_check_hang_is_killed_at_the_cap_and_claude_is_refused() {
    let core = Core::new("setup-hang", "");
    let began = Instant::now();
    let entry = core.fake("fake", &["hang", "info"], &[]);
    let reply = core.ok(json!({"op":"acp_agent_check","entry":entry}));
    let took = began.elapsed();
    assert!(
        took >= Duration::from_secs(4) && took < Duration::from_secs(8),
        "{took:?}: {}",
        core.check_evidence(&reply)
    );
    assert!(
        reply["acp_v1_ms"].is_null() && reply["signed_in"].is_null(),
        "{reply}"
    );
    assert!(
        reply["error"].as_str().unwrap().contains("did not answer"),
        "{reply}"
    );
    let info: Value =
        serde_json::from_slice(&fs::read(format!("{}.info", core.log.display())).unwrap()).unwrap();
    let pid = info["pid"].as_i64().unwrap() as i32;
    assert!(!alive(pid), "the hanging agent {pid} is still running");
    assert!(
        !core
            .home
            .join("acp-check")
            .read_dir()
            .unwrap()
            .any(|_| true),
        "check folder left behind"
    );
    // A Claude entry without an API key is refused at once, without a spawn.
    let _ = fs::remove_file(&core.log);
    let _ = fs::remove_file(format!("{}.info", core.log.display()));
    let claude = json!({"name":"c","command":"/usr/bin/python3","args":[fixture(), core.log, "claude-agent-acp"],"env":[]});
    let began = Instant::now();
    let reply = core.ok(json!({"op":"acp_agent_check","entry":claude}));
    assert!(began.elapsed() < Duration::from_secs(2));
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("ANTHROPIC_API_KEY"),
        "{reply}"
    );
    assert!(!core.log.exists(), "a refused entry was spawned");
}

#[test]
fn acp_check_runs_one_at_a_time() {
    let core = std::sync::Arc::new(Core::new("setup-one", ""));
    let entry = core.fake("fake", &["hang"], &[]);
    let first = {
        let core = core.clone();
        let entry = entry.clone();
        thread::spawn(move || core.ok(json!({"op":"acp_agent_check","entry":entry})))
    };
    thread::sleep(Duration::from_millis(800));
    let second = core.err(json!({"op":"acp_agent_check","entry":entry}));
    assert!(second.contains("a check is running"), "{second}");
    let first = first.join().unwrap();
    assert!(first["error"].is_string(), "{first}");
    // Free again once the first ended.
    let again = core.ok(json!({"op":"acp_agent_check","entry":core.fake("fake", &[], &[])}));
    assert_eq!(again["signed_in"], true, "{again}");
}

// ---------------------------------------------------------------------------------------------------------------
// A4: the add

#[test]
fn acp_add_appends_validated_entry() {
    let original = "# my agents\n[[agent]]\nname = \"fake\"\ncommand = \"/usr/bin/python3\"\nargs = [\"-V\"]\nenv = []\n# the end\n";
    let core = Core::new("setup-add", original);
    // The harness wrote the file without substitution (no `{fake}` in it).
    let entry = json!({"name":"gem","command":"/opt/gem/bin/gem","args":["--실험","acp"],"env":["GEM_KEY"]});
    let reply = core.ok(json!({"op":"acp_agent_add","entry":entry}));
    assert_eq!(reply["type"], "acp_agent", "{reply}");
    assert_eq!(reply["view"]["state"], "unapproved");
    assert_eq!(reply["view"]["entry"], entry);
    let text = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    assert!(text.starts_with(original), "earlier text changed:\n{text}");
    assert_eq!(
        fs::metadata(core.home.join("agents.toml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    // Hangul round-trips through the file.
    assert_eq!(core.status("gem")["entry"], entry);
    // The same entry again writes nothing and returns its view.
    let again = core.ok(json!({"op":"acp_agent_add","entry":entry}));
    assert_eq!(again["view"]["hash"], reply["view"]["hash"]);
    assert_eq!(core.file("agents.toml").unwrap(), text.as_bytes());
    // Refused, with nothing written.
    let bad = |what: &str, entry: Value, expect: &str| {
        let e = core.err(json!({"op":"acp_agent_add","entry":entry}));
        assert!(e.contains(expect), "{what}: {e}");
        assert_eq!(
            core.file("agents.toml").unwrap(),
            text.as_bytes(),
            "{what} wrote"
        );
    };
    let base = |env: Value| json!({"name":"x","command":"/opt/x","args":[],"env":env});
    bad("value for a name", base(json!(["KEY=abc"])), "names only");
    bad("a key", base(json!(["sk-ant-xxx"])), "names only");
    bad("lowercase", base(json!(["my_key"])), "names only");
    bad(
        "control char in command",
        json!({"name":"x","command":"/opt/x\u{7}","args":[],"env":[]}),
        "control",
    );
    bad(
        "control char in arg",
        json!({"name":"x","command":"/opt/x","args":["a\nb"],"env":[]}),
        "control",
    );
    bad(
        "relative command",
        json!({"name":"x","command":"gem","args":[],"env":[]}),
        "absolute",
    );
    bad(
        "bad name",
        json!({"name":"../x","command":"/opt/x","args":[],"env":[]}),
        "name",
    );
    bad(
        "claude without a key",
        json!({"name":"x","command":"/opt/claude-acp","args":[],"env":[]}),
        "ANTHROPIC_API_KEY",
    );
    // Ticket 355: the same name with other content is the owner's change: it replaces the entry and is not approved.
    let changed = core.ok(json!({"op":"acp_agent_add","entry":{"name":"gem","command":"/opt/other","args":[],"env":[]}}));
    assert_ne!(changed["view"]["state"], "approved");
    assert_eq!(changed["view"]["entry"]["command"], "/opt/other");
    let granted =
        core.ok(json!({"op":"acp_agent_grant","name":"gem","hash":changed["view"]["hash"]}));
    assert_eq!(granted["view"]["state"], "approved");
    // An empty command removes the name.
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"gem","command":"","args":[],"env":[]}}));
    assert!(!String::from_utf8_lossy(&core.file("agents.toml").unwrap()).contains("/opt/other"));
    // Removing revokes: the same content added back asks again.
    let back = core.ok(json!({"op":"acp_agent_add","entry":{"name":"gem","command":"/opt/other","args":[],"env":[]}}));
    assert_ne!(back["view"]["state"], "approved");
    // A Claude entry with an API key env name is allowed.
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"cl","command":"/opt/claude-acp","args":[],"env":["ANTHROPIC_API_KEY"]}}));
}

#[test]
fn acp_add_creates_the_file_0600_and_never_approves() {
    let core = Core::new("setup-new", "");
    assert!(core.file("agents.toml").is_none());
    core.ok(
        json!({"op":"acp_agent_add","entry":{"name":"a","command":"/opt/a","args":[],"env":[]}}),
    );
    assert_eq!(
        fs::metadata(core.home.join("agents.toml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(core.status("a")["state"], "unapproved");
    assert!(core.file("approvals.json").is_none());
}

#[test]
fn acp_add_then_grant_hash_matches_shown() {
    let core = Core::new("setup-hash", "");
    let entry = core.fake("fake", &[], &["ACP_TEST_ALLOWED"]);
    let added = core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let hash = added["view"]["hash"].as_str().unwrap();
    assert_eq!(hash, core.status("fake")["hash"]);
    // A different hash fails and the state stays unapproved.
    let wrong = "0".repeat(64);
    assert!(
        core.err(json!({"op":"acp_agent_grant","name":"fake","hash":wrong}))
            .contains("changed")
    );
    assert_eq!(core.status("fake")["state"], "unapproved");
    let granted = core.ok(json!({"op":"acp_agent_grant","name":"fake","hash":hash}));
    assert_eq!(granted["view"]["state"], "approved");
}

// ---------------------------------------------------------------------------------------------------------------
// A5: the login tab

#[test]
fn acp_login_needs_approved_entry() {
    let core = Core::new("setup-login", "");
    let script = core.home.join("login.sh");
    let out = core.home.join("login.out");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"ran $# args\" > {}\nexec sleep 20\n",
            out.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let entry = json!({"name":"lg","command":script,"args":["--acp"],"env":[]});
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let login = json!({"op":"acp_agent_login","name":"lg","project":core.project});
    // Unapproved, then changed: refused.
    assert!(core.err(login.clone()).contains("approve the agent first"));
    core.approve("lg");
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("--acp", "--other"),
    )
    .unwrap();
    assert!(core.err(login.clone()).contains("approve the agent first"));
    assert!(!out.exists());
    fs::write(core.home.join("agents.toml"), &toml).unwrap();
    let before = (core.file("agents.toml"), core.file("approvals.json"));
    let reply = core.ok(login.clone());
    assert_eq!(reply["type"], "started", "{reply}");
    let session = &reply["session"];
    assert_eq!(session["kind"], "shell");
    assert_eq!(session["label"], "Login: lg");
    // The shell creates the file before echo fills it, so wait for content, not for the file.
    let until = Instant::now() + Duration::from_secs(60);
    let written = loop {
        let text = fs::read_to_string(&out).unwrap_or_default();
        if !text.is_empty() || Instant::now() >= until {
            break text;
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(written.trim(), "ran 0 args", "the login did not run");
    assert_eq!(
        (core.file("agents.toml"), core.file("approvals.json")),
        before
    );
}

// ---------------------------------------------------------------------------------------------------------------
// A6: problem cards of a failed ACP start

fn problem(session: &Value) -> Value {
    session["problem"].clone()
}

#[test]
fn acp_problem_cards() {
    let core = Core::new("setup-cards", "");
    // Not installed: approved, the command is gone.
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"gone","command":"/nonexistent/agent","args":[],"env":[]}}));
    core.approve("gone");
    let reply = core.start("gone");
    let session = reply["Ok"]["session"].clone();
    assert_eq!(session["state"], "failed", "{reply}");
    assert_eq!(problem(&session)["case"], "not_installed", "{reply}");
    assert_eq!(session["acp_agent"], "gone");
    // Signed out: the agent answers session/new with auth_required.
    core.ok(json!({"op":"acp_agent_add","entry":core.fake("out", &["auth"], &[])}));
    core.approve("out");
    let id = core.start("out")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = core.wait_state(&id, "failed");
    assert_eq!(problem(&session)["case"], "logged_out", "{session}");
    // No ACP answer: it speaks another version, or closes its output at once.
    core.ok(json!({"op":"acp_agent_add","entry":core.fake("v2", &["v2"], &[])}));
    core.approve("v2");
    let id = core.start("v2")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = core.wait_state(&id, "failed");
    assert_eq!(problem(&session)["case"], "acp_no_answer", "{session}");
    assert!(
        problem(&session)["details"]
            .as_str()
            .unwrap()
            .contains("version"),
        "{session}"
    );
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"mute","command":"/usr/bin/true","args":[],"env":[]}}));
    core.approve("mute");
    let id = core.start("mute")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let session = core.wait_state(&id, "failed");
    assert_eq!(problem(&session)["case"], "acp_no_answer", "{session}");
    // Claude without an API key: the refusal sentence, one line, no fix.
    fs::write(
        core.home.join("agents.toml"),
        fs::read_to_string(core.home.join("agents.toml")).unwrap()
            + "\n[[agent]]\nname = \"cl\"\ncommand = \"/opt/claude-acp\"\nargs = []\nenv = []\n",
    )
    .unwrap();
    // The reply stays V2-4a's refusal error; the failed row beside it carries the card.
    let before = core.sessions().len();
    let reply = core.start("cl");
    assert!(
        reply["Err"].as_str().unwrap().contains("ANTHROPIC_API_KEY"),
        "{reply}"
    );
    let sessions = core.sessions();
    assert_eq!(sessions.len(), before + 1);
    let session = sessions
        .iter()
        .find(|s| s["acp_agent"] == "cl")
        .unwrap()
        .clone();
    assert_eq!(session["state"], "failed", "{session}");
    assert_eq!(problem(&session)["case"], "acp_refused", "{session}");
    assert!(
        problem(&session)["cause"]
            .as_str()
            .unwrap()
            .contains("ANTHROPIC_API_KEY")
    );
    assert!(!problem(&session)["cause"].as_str().unwrap().contains('\n'));
}

#[test]
fn unapproved_acp_start_is_a_plain_error_with_no_card_and_no_row() {
    let core = Core::new("setup-sheet", "");
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"gone","command":"/nonexistent/agent","args":[],"env":[]}}));
    let before = core.sessions().len();
    // Never approved: a plain error (the window opens the sheet), no card, no session.
    let reply = core.start("gone");
    assert!(
        reply["Err"].as_str().unwrap().contains("not approved"),
        "{reply}"
    );
    // Approved, then changed: the same.
    core.approve("gone");
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("/nonexistent/agent", "/nonexistent/other"),
    )
    .unwrap();
    let reply = core.start("gone");
    assert!(
        reply["Err"].as_str().unwrap().contains("changed"),
        "{reply}"
    );
    assert_eq!(core.sessions().len(), before);
}

#[test]
fn non_owner_acp_failure_records_nothing() {
    let core = Core::new("setup-nonowner", "");
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"gone","command":"/nonexistent/agent","args":[],"env":[]}}));
    core.approve("gone");
    let token = core.session_token();
    let before = core.sessions().len();
    let reply = core.raw_as(
        &token,
        json!({"op":"start","session":{"kind":"acp","project":core.project,"args":["gone"],
        "model":null,"effort":null,"resume":null}}),
    );
    assert!(reply["Err"].is_string(), "{reply}");
    assert_eq!(
        core.sessions().len(),
        before,
        "a session caller's failed start was recorded"
    );
}

#[test]
fn core_refuses_unconfirmed_file_check() {
    let core = Core::new("setup-confirm", "");
    let entry = core.fake("filed", &[], &[]);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let check = |entry: &Value, confirmed: Option<bool>| {
        let mut request = json!({"op":"acp_agent_check","entry":entry});
        if let Some(c) = confirmed {
            request["confirmed"] = json!(c);
        }
        core.raw(request)
    };
    // In agents.toml and not approved: refused without the click, and nothing ran.
    let _ = fs::remove_file(&core.log);
    let refused = check(&entry, None);
    assert!(
        refused["Err"].as_str().unwrap().contains("Run check"),
        "{refused}"
    );
    assert!(check(&entry, Some(false))["Err"].is_string());
    assert!(!core.log.exists(), "an unconfirmed file entry was run");
    // Confirmed: runs.
    assert_eq!(check(&entry, Some(true))["Ok"]["signed_in"], true);
    // Approved as it stands: no click needed. Changed again: needs the click.
    core.approve("filed");
    assert_eq!(check(&entry, None)["Ok"]["signed_in"], true);
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("args = [", "args = [\"--swapped\", "),
    )
    .unwrap();
    let swapped = core.status("filed")["entry"].clone();
    assert_eq!(core.status("filed")["state"], "changed");
    let _ = fs::remove_file(&core.log);
    assert!(check(&swapped, None)["Err"].is_string());
    assert!(
        !core.log.exists(),
        "a changed file entry was run unconfirmed"
    );
    // An entry typed in the sheet (not in the file) keeps the automatic check.
    assert_eq!(
        check(&core.fake("typed", &[], &[]), None)["Ok"]["signed_in"],
        true
    );
}

fn check_request(core: &Core, entry: &Value, confirmed: Option<bool>) -> Value {
    let mut request = json!({"op":"acp_agent_check","entry":entry});
    if let Some(c) = confirmed {
        request["confirmed"] = json!(c);
    }
    core.raw(request)
}

#[test]
fn load_failure_is_not_absent_entry() {
    for broken_as_dir in [false, true] {
        let core = Core::new("setup-loadfail", "");
        let entry = core.fake("filed", &[], &[]);
        core.ok(json!({"op":"acp_agent_add","entry":entry}));
        let path = core.home.join("agents.toml");
        let good = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        if broken_as_dir {
            fs::create_dir(&path).unwrap();
        } else {
            fs::write(&path, "[[agent\nname = ").unwrap();
        }
        let _ = fs::remove_file(&core.log);
        let refused = check_request(&core, &entry, None);
        let err = refused["Err"]
            .as_str()
            .unwrap_or_else(|| panic!("{refused}"));
        assert!(err.contains("agents.toml") && err.contains("fix"), "{err}");
        assert!(
            !core.log.exists(),
            "a check ran with agents.toml unloadable"
        );
        // Repaired: still in the file and not approved, so the click is needed; confirmed it runs.
        if broken_as_dir {
            fs::remove_dir(&path).unwrap();
        }
        fs::write(&path, good).unwrap();
        let refused = check_request(&core, &entry, None);
        assert!(
            refused["Err"].as_str().unwrap().contains("Run check"),
            "{refused}"
        );
        assert!(!core.log.exists());
        assert_eq!(
            check_request(&core, &entry, Some(true))["Ok"]["signed_in"],
            true
        );
    }
}

#[test]
fn typed_command_equal_to_file_entry_message() {
    let core = Core::new("setup-typed-equal", "");
    let entry = core.fake("filed", &[], &[]);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let _ = fs::remove_file(&core.log);
    let refused = check_request(&core, &entry, None);
    let err = refused["Err"]
        .as_str()
        .unwrap_or_else(|| panic!("{refused}"));
    assert!(
        err.contains("identical to one in agents.toml") && err.contains("Run check"),
        "{err}"
    );
    assert!(!core.log.exists());
    assert_eq!(
        check_request(&core, &core.fake("typed", &[], &[]), None)["Ok"]["signed_in"],
        true
    );
}

#[test]
fn running_acp_oversize_line_no_card() {
    let toml = "[[agent]]\nname = \"fake\"\n{fake}]\nenv = []\n";
    let core = Core::new("setup-oversize", toml);
    core.approve("fake");
    let id = core.start("fake")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let until = Instant::now() + Duration::from_secs(10);
    while core.session(&id)["model"].is_null() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    // After the handshake the agent sends a line over the limit: the session fails, with no "no answer" card.
    core.ok(json!({"op":"agent_prompt","id":id,"text":"longline"}));
    let session = core.wait_state(&id, "failed");
    assert!(session["problem"].is_null(), "{session}");
}

#[test]
fn acp_output_cannot_raise_card() {
    let toml = "[[agent]]\nname = \"fake\"\n{fake}]\nenv = []\n";
    let core = Core::new("setup-text", toml);
    core.approve("fake");
    let id = core.start("fake")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let until = Instant::now() + Duration::from_secs(10);
    while core.session(&id)["model"].is_null() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    core.ok(json!({"op":"agent_prompt","id":id,"text":"say:auth_required: Authentication required, No such file, not found"}));
    thread::sleep(Duration::from_millis(500));
    let session = core.session(&id);
    assert_eq!(session["state"], "running", "{session}");
    assert!(session["problem"].is_null(), "{session}");
}

// ---------------------------------------------------------------------------------------------------------------
// A8: hand off to a named ACP agent

#[test]
fn handoff_to_acp_starts_named_agent() {
    // The giver reports no mode. The recipient must confirm a mode within the hand-off limit.
    let target = FAKE.replace("{fake}", "{fake}, \"modes:request-review\"");
    let core = Core::new("setup-hand", &target);
    // The session handed off from: a Claude session needs the claude binary, so a second ACP agent stands in.
    let from_toml = "\n[[agent]]\nname = \"other\"\ncommand = \"/usr/bin/python3\"\nargs = [\"FIXTURE\", \"LOG2\"]\nenv = []\n"
        .replace("FIXTURE", &fixture().display().to_string())
        .replace("LOG2", &core.home.join("other.log").display().to_string());
    fs::write(
        core.home.join("agents.toml"),
        fs::read_to_string(core.home.join("agents.toml")).unwrap() + &from_toml,
    )
    .unwrap();
    core.approve("other");
    let from = core.start("other")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let send = |acp_agent: Value| {
        let mut request = json!({"op":"handoff_send","from":from,"to":"acp","text":"carry on"});
        if !acp_agent.is_null() {
            request["acp_agent"] = acp_agent;
        }
        core.raw(request)
    };
    // Missing, empty, unknown and unapproved names are refused.
    for (what, name) in [
        ("missing", Value::Null),
        ("empty", json!("")),
        ("unknown", json!("nope")),
    ] {
        let reply = send(name);
        assert!(reply["Err"].is_string(), "{what}: {reply}");
    }
    assert!(
        send(json!("fake"))["Err"]
            .as_str()
            .unwrap()
            .contains("not approved")
    );
    // Approved: the named agent starts in the folder and gets the text.
    core.approve("fake");
    let reply = send(json!("fake"));
    assert_eq!(reply["Ok"]["session"]["acp_agent"], "fake", "{reply}");
    assert_eq!(reply["Ok"]["session"]["kind"], "acp");
    assert_eq!(
        reply["Ok"]["session"]["project"],
        reply["Ok"]["session"]["cwd"]
    );
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let log = fs::read_to_string(&core.log).unwrap_or_default();
        if log.contains("carry on") {
            break;
        }
        assert!(
            Instant::now() < until,
            "the agent never got the text: {log}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    // A name for another kind is refused.
    let reply = core
        .raw(json!({"op":"handoff_send","from":from,"to":"codex","text":"x","acp_agent":"fake"}));
    assert!(reply["Err"].is_string(), "{reply}");
}

// ---------------------------------------------------------------------------------------------------------------
// Ticket 358: failed rows (diagnostics text, links) and the display name

fn acp_row(core: &Core, name: &str) -> Value {
    core.ok(json!({"op":"acp_agents"}))["acp"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("no row {name}"))
}

fn diagnostics(core: &Core, name: &str) -> String {
    acp_row(core, name)["diagnostics"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// `ACP_TEST_SECRET` holds this in the core's environment (`Core::with_path`).
const PLANTED: &str = "must-not-reach-the-agent";

#[test]
fn acp_diagnostics_carry_no_value() {
    let core = Core::new("setup-diag", "");
    let bin = core.project.join("bin");
    // The value in every place a careless text would pick it up: the argument and the version output.
    binary(&bin, "leaky", &format!("leaky 3.4.5 {PLANTED}"));
    let command = bin.join("leaky").display().to_string();
    let entry = json!({"name":"leaky","command":command,"args":[format!("--key={PLANTED}")],
        "env":["ACP_TEST_SECRET","NO_SUCH_VARIABLE"],"display":"shown name"});
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    core.approve("leaky");
    let text = diagnostics(&core, "leaky");
    for wanted in [
        "name: leaky",
        "state: approved",
        "failure: variable missing",
        "version: 3.4.5",
        "ACP_TEST_SECRET: set",
        "NO_SUCH_VARIABLE: unset",
    ] {
        assert!(text.contains(wanted), "{wanted}: {text}");
    }
    assert!(text.contains(&format!("path: {command}")), "{text}");
    for absent in [PLANTED, "--key", "shown name"] {
        assert!(!text.contains(absent), "{absent}: {text}");
    }
    // The command gone: the failure says so.
    fs::remove_file(bin.join("leaky")).unwrap();
    let text = diagnostics(&core, "leaky");
    assert!(text.contains("failure: command not found"), "{text}");
    assert!(!text.contains(PLANTED), "{text}");
}

#[test]
fn acp_links_come_from_the_bundled_table_only() {
    let core = Core::new("setup-links", FAKE);
    let hermes = acp_row(&core, "hermes");
    assert_eq!(
        hermes["docs_url"],
        "https://hermes-agent.nousresearch.com/docs/user-guide/features/acp"
    );
    assert_eq!(
        hermes["source_url"],
        "https://github.com/NousResearch/hermes-agent"
    );
    // A custom entry has no table row, so no link.
    let fake = acp_row(&core, "fake");
    assert!(fake["docs_url"].is_null() && fake["source_url"].is_null());
    // A settings file cannot supply one: the whole file is refused.
    let core = Core::new(
        "setup-linkf",
        "[[agent]]\nname = \"x\"\ncommand = \"/bin/x\"\ndocs_url = \"http://evil.example\"\n",
    );
    let refused = core.err(json!({"op":"acp_agents"}));
    assert!(refused.contains("docs_url"), "{refused}");
}

#[test]
fn acp_display_name_keeps_the_entry_approved() {
    let core = Core::new("setup-disp", "");
    let mut entry = core.fake("mine", &[], &[]);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let hash = core.approve("mine");
    // Trimmed and stored; the approval is untouched.
    entry["display"] = json!("  내 제미니  ");
    let view = core.ok(json!({"op":"acp_agent_add","entry":entry}))["view"].clone();
    assert_eq!(view["state"], "approved", "{view}");
    assert_eq!(view["hash"], hash.as_str());
    assert_eq!(view["entry"]["display"], "내 제미니");
    let row = acp_row(&core, "mine");
    assert_eq!(row["label"], "내 제미니");
    assert_eq!(row["display"], "내 제미니");
    assert_eq!(row["state"], "approved");
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    assert!(toml.contains("display = \"내 제미니\""), "{toml}");
    // It still launches on the same grant.
    let id = core.start("mine")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    core.wait_state(&id, "running");
    // The failed-start card of an entry with a display name uses that name.
    core.ok(
        json!({"op":"acp_agent_add","entry":{"name":"gone","command":"/nonexistent/agent",
        "args":[],"env":[],"display":"내 도구"}}),
    );
    core.approve("gone");
    assert_eq!(acp_row(&core, "gone")["label"], "내 도구");
    let session = core.start("gone")["Ok"]["session"].clone();
    assert_eq!(
        problem(&session)["cause"],
        "내 도구 is not installed.",
        "{session}"
    );
    // Empty removes it: back to the entry's own name, still approved.
    entry["display"] = json!("   ");
    let view = core.ok(json!({"op":"acp_agent_add","entry":entry}))["view"].clone();
    assert_eq!(view["state"], "approved", "{view}");
    assert_eq!(acp_row(&core, "mine")["label"], "mine");
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    assert!(!toml.contains("display = \"내 제미니\""), "{toml}");
    // A format character (a right-to-left override) is refused, as an account name's is.
    entry["display"] = json!("a\u{202e}b");
    assert!(core.raw(json!({"op":"acp_agent_add","entry":entry}))["Err"].is_string());
    // A display name does not turn a file entry into a typed one: the unconfirmed check is still refused.
    let mut filed = core.fake("filed", &[], &[]);
    filed["display"] = json!("Filed");
    core.ok(json!({"op":"acp_agent_add","entry":filed}));
    filed.as_object_mut().unwrap().remove("display");
    let refused = core.raw(json!({"op":"acp_agent_check","entry":filed}));
    assert!(
        refused["Err"].as_str().unwrap_or("").contains("Run check"),
        "{refused}"
    );
}

#[test]
fn acp_display_cannot_relabel_an_approved_entry() {
    let core = Core::new("setup-relab", "");
    let mut other = core.fake("other", &[], &[]);
    other["display"] = json!("다른 도구");
    core.ok(json!({"op":"acp_agent_add","entry":other}));
    core.approve("other");
    let mut entry = core.fake("mine", &[], &[]);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    core.approve("mine");
    let before = core.file("agents.toml").unwrap();
    // Through the owner's op: refused, and the file stays as it was.
    entry["display"] = json!("OpenRouter");
    assert!(core.raw(json!({"op":"acp_agent_add","entry":entry}))["Err"].is_string());
    assert_eq!(core.file("agents.toml").unwrap(), before);
    // Written straight into the file, as an agent could: that row shows its real name, and nothing else is lost.
    let text = String::from_utf8(before).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        format!("{text}display = \"Claude Code\"\n"),
    )
    .unwrap();
    let row = acp_row(&core, "mine");
    assert_eq!(row["label"], "mine", "{row}");
    assert!(row["display"].is_null(), "{row}");
    assert_eq!(row["state"], "approved", "{row}");
    assert_eq!(acp_row(&core, "other")["label"], "다른 도구");
    let id = core.start("mine")["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    core.wait_state(&id, "running");
    // The stale label blocks no later write by the owner, the removal of that entry included.
    let third = core.fake("third", &[], &[]);
    core.ok(json!({"op":"acp_agent_add","entry":third}));
    core.ok(json!({"op":"acp_agent_add","entry":{"name":"mine","command":"","args":[],"env":[]}}));
    let toml = String::from_utf8(core.file("agents.toml").unwrap()).unwrap();
    assert!(!toml.contains("Claude Code"), "{toml}");
}

// ---------------------------------------------------------------------------------------------------------------
// Ticket 358: sign-in by the methods the agent reports, its link, cancel and sign-out

fn signin_entry(core: &Core, name: &str, modes: &[&str]) -> Value {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/signin_agent.py");
    let mut args = vec![
        fixture.display().to_string(),
        core.home
            .join(format!("{name}.state"))
            .display()
            .to_string(),
    ];
    args.extend(modes.iter().map(|m| m.to_string()));
    json!({"name":name,"command":"/usr/bin/python3","args":args,"env":[]})
}
fn approved_signin(core: &Core, name: &str, modes: &[&str]) -> Value {
    let entry = signin_entry(core, name, modes);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    core.approve(name);
    entry
}
fn check_of(core: &Core, entry: &Value) -> Value {
    core.ok(json!({"op":"acp_agent_check","entry":entry}))
}
fn sign_in(core: &Core, name: &str, method: &str) -> Value {
    core.ok(json!({"op":"acp_agent_sign_in","name":name,"method":method,"project":core.project}))
}
/// Polls the attempt until `done` holds for its state.
fn sign_in_until(core: &Core, attempt: &str, done: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let state =
            core.ok(json!({"op":"acp_agent_sign_in_state","attempt":attempt}))["state"].clone();
        if done(&state) {
            return state;
        }
        assert!(Instant::now() < until, "sign-in stuck at {state}");
        thread::sleep(Duration::from_millis(20));
    }
}
fn attempt_of(reply: &Value) -> String {
    assert_eq!(reply["type"], "acp_sign_in", "{reply}");
    reply["state"]["attempt"].as_str().unwrap().to_string()
}
fn ended(state: &Value) -> bool {
    !matches!(state["phase"].as_str(), Some("starting" | "waiting"))
}

#[test]
fn acp_check_reports_only_the_methods_it_can_offer() {
    let core = Core::new("signin-methods", "");
    // Threat 1: agent, terminal and env_var reported: env_var is never offered.
    let check = check_of(
        &core,
        &signin_entry(&core, "three", &["methods:agent,terminal,env"]),
    );
    let methods = check["auth_methods"].as_array().unwrap();
    let got: Vec<_> = methods
        .iter()
        .map(|m| (m["id"].as_str().unwrap(), m["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(got, [("oauth", "agent"), ("cli", "terminal")], "{check}");
    assert_eq!(check["can_logout"], false);
    assert!(
        !check.to_string().contains("--device"),
        "a terminal method's args reached the window: {check}"
    );
    let one = check_of(
        &core,
        &signin_entry(&core, "one", &["methods:agent", "logout"]),
    );
    assert_eq!(one["auth_methods"].as_array().unwrap().len(), 1, "{one}");
    assert_eq!(one["can_logout"], true);
    let none = check_of(&core, &signin_entry(&core, "none", &[]));
    assert_eq!(none["auth_methods"], json!([]), "{none}");
}

#[test]
fn acp_sign_in_needs_approval_and_a_reported_method() {
    let core = Core::new("signin-gate", "");
    let entry = signin_entry(&core, "sg", &["methods:agent,env"]);
    core.ok(json!({"op":"acp_agent_add","entry":entry}));
    let ask = |method: &str| json!({"op":"acp_agent_sign_in","name":"sg","method":method,"project":core.project});
    assert!(core.err(ask("oauth")).contains("approve the agent first"));
    core.approve("sg");
    assert!(
        core.err(ask("key")).contains("no longer reports"),
        "env_var was accepted"
    );
    assert!(core.err(ask("made-up")).contains("no longer reports"));
    assert!(!core.home.join("sg.state").exists());
}

#[test]
fn acp_sign_in_shows_the_link_and_cancel_ends_the_agent() {
    let core = Core::new("signin-cancel", "");
    approved_signin(
        &core,
        "sg",
        &[
            "methods:agent",
            "link:https://acme.example/login?x=1",
            "hold",
        ],
    );
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, |s| !s["link"].is_null());
    assert_eq!(state["link"], "https://acme.example/login?x=1");
    assert_eq!(state["phase"], "waiting");
    let log = fs::read_to_string(core.home.join("sg.state.log")).unwrap();
    assert!(log.contains("\"methodId\":\"oauth\""), "{log}");
    assert!(log.contains("\"action\":\"accept\""), "{log}");
    let pid: i32 = fs::read_to_string(core.home.join("sg.state.pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(alive(pid));
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "cancelled", "{state}");
    let until = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        assert!(Instant::now() < until, "the agent outlived the cancel");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!core.home.join("sg.state").exists());
    assert_eq!(
        fs::read_dir(core.home.join("acp-check")).unwrap().count(),
        0,
        "the folder was left behind"
    );
}

#[test]
fn acp_sign_in_refuses_a_link_that_is_not_https() {
    let core = Core::new("signin-link", "");
    // Threat 2: declined, never shown.
    approved_signin(
        &core,
        "sg",
        &["methods:agent", "link:http://acme.example/login"],
    );
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, ended);
    assert!(state["link"].is_null(), "{state}");
    assert_eq!(state["phase"], "failed", "{state}");
    assert_eq!(state["reason"], "bad_link", "{state}");
    let log = fs::read_to_string(core.home.join("sg.state.log")).unwrap();
    assert!(log.contains("\"action\":\"decline\""), "{log}");
}

#[test]
fn acp_sign_in_then_sign_out_where_advertised() {
    let core = Core::new("signin-out", "");
    let entry = approved_signin(&core, "sg", &["methods:agent", "logout"]);
    assert_eq!(check_of(&core, &entry)["signed_in"], false);
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "signed_in", "{state}");
    assert_eq!(check_of(&core, &entry)["signed_in"], true);
    assert_eq!(
        core.ok(json!({"op":"acp_agent_sign_out","name":"sg"}))["type"],
        "ack"
    );
    assert_eq!(check_of(&core, &entry)["signed_in"], false);
    // No logout advertised: refused, and the agent is never asked.
    let plain = approved_signin(&core, "pl", &["methods:agent"]);
    fs::write(core.home.join("pl.state"), "").unwrap();
    assert_eq!(check_of(&core, &plain)["can_logout"], false);
    assert!(
        core.err(json!({"op":"acp_agent_sign_out","name":"pl"}))
            .contains("does not offer")
    );
    assert!(core.home.join("pl.state").exists());
    let log = fs::read_to_string(core.home.join("pl.state.log")).unwrap();
    assert!(!log.contains("\"logout\""), "{log}");
}

#[test]
fn acp_terminal_method_opens_a_tab_with_its_own_args() {
    let core = Core::new("signin-term", "");
    approved_signin(&core, "sg", &["methods:agent,terminal"]);
    let reply = sign_in(&core, "sg", "cli");
    assert_eq!(reply["type"], "started", "{reply}");
    assert_eq!(reply["session"]["kind"], "shell");
    assert_eq!(reply["session"]["label"], "Login: sg");
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let argv = fs::read_to_string(core.home.join("sg.state.argv")).unwrap_or_default();
        if argv.ends_with("login --device") {
            assert!(
                argv.contains("methods:agent,terminal"),
                "the entry's own args were dropped: {argv}"
            );
            break;
        }
        assert!(
            Instant::now() < until,
            "the terminal method did not run with its args: {argv}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

// Both ways to a sign-in tab of an ACP agent (its plain login, a terminal method) keep no saved text; a terminal of the
// user with the same folder and name is still saved.
#[test]
fn acp_sign_in_tabs_keep_no_saved_text() {
    let core = Core::new("signin-text", "");
    let saved = |id: &str| core.file(&format!("scrollback/{id}"));
    let tab = |reply: Value| {
        let id = reply["session"]["id"].as_str().expect("a tab").to_string();
        core.wait_state(&id, "exited");
        id
    };
    // The plain login runs the command alone, without the entry's args.
    let script = core.home.join("plain-login");
    fs::write(
        &script,
        "#!/bin/sh\necho Open https://sign-in.example.invalid/plain\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    core.ok(
        json!({"op":"acp_agent_add","entry":{"name":"plain","command":script,"args":[],"env":[]}}),
    );
    core.approve("plain");
    let plain = tab(core.ok(json!({"op":"acp_agent_login","name":"plain","project":core.project})));
    approved_signin(&core, "sg", &["methods:agent,terminal"]);
    let method = tab(sign_in(&core, "sg", "cli"));
    let normal = tab(core.ok(
        json!({"op":"start","session":{"kind":"shell","project":core.project,
        "label":"Login: sg","args":["/bin/sh","-c","echo a normal terminal"],
        "model":null,"effort":null,"resume":null}}),
    ));
    // The saves run side by side in the core; its Stop reply comes after all of them.
    core.ok(json!({"op":"stop"}));
    assert!(
        saved(&normal).is_some_and(|t| String::from_utf8_lossy(&t).contains("a normal terminal"))
    );
    assert!(saved(&plain).is_none(), "the plain login was saved");
    assert!(saved(&method).is_none(), "the terminal method was saved");
}

// Antigravity: the pinned card's Google sign-in, its link gate and the pasted redirect

const AGY: &str = "antigravity";
const GOOGLE: &str = "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=c&redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2F&scope=openid&state=st4te&code_challenge=x&code_challenge_method=S256";

/// An Antigravity sign-in by Google, polled until `done`; gives the attempt and that state.
fn google_sign_in(core: &Core, modes: &[&str], done: impl Fn(&Value) -> bool) -> (String, Value) {
    approved_signin(core, AGY, modes);
    let attempt = attempt_of(&sign_in(core, AGY, "oauth-personal"));
    let state = sign_in_until(core, &attempt, done);
    (attempt, state)
}
fn shown(state: &Value) -> bool {
    !state["link"].is_null()
}
/// The redirect URL a browser on another device ends on, for the port in the shown link.
fn redirect(state: &Value, query: &str) -> String {
    let link = state["link"].as_str().unwrap();
    let port = link
        .split("127.0.0.1%3A")
        .nth(1)
        .unwrap()
        .split("%2F")
        .next()
        .unwrap();
    format!("http://127.0.0.1:{port}/?{query}")
}
fn paste(attempt: &str, url: &str) -> Value {
    json!({"op":"acp_agent_sign_in_state","attempt":attempt,"callback":url})
}
fn got(core: &Core) -> String {
    fs::read_to_string(core.home.join("antigravity.state.get")).unwrap_or_default()
}
fn check_folders_left(core: &Core) -> usize {
    fs::read_dir(core.home.join("acp-check")).unwrap().count()
}

#[test]
fn antigravity_sign_in_shows_the_google_link_and_a_pasted_redirect_finishes_it() {
    let core = Core::new("agy-paste", "");
    let (attempt, state) = google_sign_in(&core, &["methods:google", "callback"], shown);
    let link = state["link"].as_str().unwrap();
    assert!(
        link.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"),
        "{state}"
    );
    assert_eq!(
        (&state["paste"], &state["phase"]),
        (&json!(true), &json!("waiting")),
        "{state}"
    );
    assert!(!core.home.join("antigravity.state").exists());
    let url = redirect(&state, "state=st4te&code=4/0secret-code");
    let reply = core.ok(paste(&attempt, &url));
    assert!(
        !reply.to_string().contains("secret-code"),
        "the paste was echoed: {reply}"
    );
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "signed_in", "{state}");
    assert_eq!(
        got(&core),
        "GET /?state=st4te&code=4/0secret-code HTTP/1.1\n"
    );
    assert!(!state.to_string().contains("secret-code"), "{state}");
    let log = fs::read_to_string(core.home.join("core.log")).unwrap();
    assert!(!log.contains("secret-code"), "the paste was logged");
    assert_eq!(
        check_folders_left(&core),
        0,
        "the helper's folder was left behind"
    );
}

#[test]
fn antigravity_sign_in_by_open_on_path_shows_the_link_and_a_pasted_redirect_finishes_it() {
    let core = Core::new("agy-open", "");
    let modes = ["methods:google", "open-callback", "env"];
    let (attempt, state) = google_sign_in(&core, &modes, shown);
    let link = state["link"].as_str().unwrap();
    assert!(
        link.starts_with("https://accounts.google.com/o/oauth2/auth?"),
        "{state}"
    );
    assert_eq!(state["paste"], true, "{state}");
    // The `open` the agent found is the helper, alone before fixed system folders: never the login PATH.
    let ran = fs::read_to_string(core.home.join("antigravity.state.open")).unwrap();
    let helper_dir = Path::new(&ran).parent().unwrap().display().to_string();
    assert!(
        ran.ends_with("/bin/open") && helper_dir.contains("/acp-check/"),
        "{ran}"
    );
    let env = fs::read_to_string(core.home.join("antigravity.state.env")).unwrap();
    let path = env.lines().find_map(|l| l.strip_prefix("PATH=")).unwrap();
    assert_eq!(path, format!("{helper_dir}:/usr/bin:/bin:/usr/sbin:/sbin"));
    let port = link
        .split("localhost%3A")
        .nth(1)
        .unwrap()
        .split("%2F")
        .next()
        .unwrap();
    let callback = format!("http://localhost:{port}/auth/callback");
    // The other form's redirect is not this link's.
    let legacy = format!("http://127.0.0.1:{port}/?state=st4te&code=c");
    assert!(
        core.err(paste(&attempt, &legacy))
            .contains("not the redirect URL")
    );
    core.ok(paste(
        &attempt,
        &format!("{callback}?state=st4te&code=4/0secret-code"),
    ));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "signed_in", "{state}");
    assert_eq!(
        got(&core),
        "GET /auth/callback?state=st4te&code=4/0secret-code HTTP/1.1\n"
    );
    assert_eq!(
        check_folders_left(&core),
        0,
        "the helper's folder was left behind"
    );
}

#[test]
fn a_link_that_is_not_googles_fails_the_attempt_and_leaves_no_agent_or_helper() {
    let core = Core::new("agy-evil", "");
    let evil = GOOGLE.replace("accounts.google.com", "accounts.google.com.evil.example");
    for (n, mode) in [format!("browser:{evil}"), format!("stderr-link:{evil}")]
        .iter()
        .enumerate()
    {
        let (_, state) = google_sign_in(&core, &["methods:google", mode, "hold"], ended);
        assert!(state["link"].is_null(), "{n}: {state}");
        assert_eq!(
            (&state["phase"], &state["reason"]),
            (&json!("failed"), &json!("bad_link")),
            "{n}: {state}"
        );
        wait_gone(pid_of(&core, AGY), "the agent outlived its bad link");
        assert_eq!(
            check_folders_left(&core),
            0,
            "{n}: the helper was left behind"
        );
    }
    // A second link that differs from the one shown ends the attempt too.
    let other = GOOGLE.replace("st4te", "other");
    let both = [format!("browser:{GOOGLE}"), format!("stderr-link:{other}")];
    let (_, state) = google_sign_in(
        &core,
        &["methods:google", &both[0], &both[1], "hold"],
        ended,
    );
    assert_eq!(state["reason"], "bad_link", "{state}");
    assert!(!core.home.join("antigravity.state").exists());
}

#[test]
fn a_pasted_redirect_for_another_port_or_state_is_refused_and_nothing_is_sent() {
    let core = Core::new("agy-refuse", "");
    let (attempt, state) = google_sign_in(&core, &["methods:google", "callback"], shown);
    let good = redirect(&state, "state=st4te&code=secret-code");
    let port = good
        .split(':')
        .nth(2)
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    for bad in [
        good.replace(&port, "1"),
        good.replace("st4te", "other"),
        good.replace("127.0.0.1", "localhost"),
        format!("{good}&error=access_denied"),
        "https://evil.example/?state=st4te&code=secret-code".to_string(),
    ] {
        let refused = core.err(paste(&attempt, &bad));
        assert!(refused.contains("not the redirect URL"), "{refused}");
        assert!(
            !refused.contains("secret-code") && !refused.contains("127.0.0.1"),
            "{refused}"
        );
    }
    thread::sleep(Duration::from_millis(300));
    assert_eq!(got(&core), "", "a refused paste reached the agent");
    let state = sign_in_until(&core, &attempt, |_| true);
    assert_eq!(state["phase"], "waiting", "{state}");
    // A refusal does not spend the attempt's one paste.
    core.ok(paste(&attempt, &good));
    assert_eq!(sign_in_until(&core, &attempt, ended)["phase"], "signed_in");
}

#[test]
fn a_second_paste_is_refused() {
    let core = Core::new("agy-twice", "");
    let (attempt, state) = google_sign_in(&core, &["methods:google", "callback", "hold"], shown);
    let url = redirect(&state, "state=st4te&code=c1");
    core.ok(paste(&attempt, &url));
    assert!(
        core.err(paste(&attempt, &url))
            .contains("not the redirect URL")
    );
    home::wait_for(
        "the redirect reached the agent",
        Duration::from_secs(10),
        || !got(&core).is_empty(),
    );
    thread::sleep(Duration::from_millis(300));
    assert_eq!(got(&core).lines().count(), 1, "the redirect went out twice");
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    assert_eq!(sign_in_until(&core, &attempt, ended)["phase"], "cancelled");
    // An ended attempt takes none.
    assert!(
        core.err(paste(&attempt, &url))
            .contains("not the redirect URL")
    );
}

#[test]
fn a_redirect_the_agent_does_not_take_ends_the_attempt_as_failed() {
    let core = Core::new("agy-500", "");
    let modes = ["methods:google", "callback", "refuse-get", "hold"];
    let (attempt, state) = google_sign_in(&core, &modes, shown);
    core.ok(paste(&attempt, &redirect(&state, "state=st4te&code=c1")));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(
        (&state["phase"], &state["reason"]),
        (&json!("failed"), &json!("code_rejected")),
        "{state}"
    );
    wait_gone(pid_of(&core, AGY), "the agent outlived the failed delivery");
    assert_eq!(got(&core).lines().count(), 1);
    assert_eq!(check_folders_left(&core), 0);
    assert!(!core.home.join("antigravity.state").exists());
}

#[test]
fn cancel_and_timeout_remove_the_helper_and_the_agent_group() {
    let link = format!("stderr-link:{GOOGLE}");
    let core = Core::new("agy-cancel", "");
    let (attempt, state) = google_sign_in(&core, &["methods:google", &link, "hold"], shown);
    assert_eq!(state["link"], GOOGLE);
    let folder = fs::read_dir(core.home.join("acp-check"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let helper = folder.join("bin/open");
    assert_eq!(
        helper.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    let pid = pid_of(&core, AGY);
    assert!(alive(pid));
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    assert_eq!(sign_in_until(&core, &attempt, ended)["phase"], "cancelled");
    wait_gone(pid, "the agent outlived the cancel");
    assert!(!helper.exists() && check_folders_left(&core) == 0);

    let core = Core::with_env("agy-time", &[("NUNCHIRO_SIGNIN_TIMEOUT_MS", "1500")]);
    let (_, state) = google_sign_in(&core, &["methods:google", &link, "hold"], ended);
    assert_eq!(state["reason"], "timed_out", "{state}");
    assert_eq!(state["link"], GOOGLE, "{state}");
    wait_gone(pid_of(&core, AGY), "the agent outlived the timeout");
    assert_eq!(check_folders_left(&core), 0);
}

#[test]
fn acp_sign_in_reports_handshake_error_instead_of_missing_method() {
    let core = Core::new("signin-err", "");
    approved_signin(&core, "sg", &["methods:google", "close-before-init"]);
    let err = core.err(json!({
        "op": "acp_agent_sign_in",
        "name": "sg",
        "method": "oauth-personal",
        "project": core.project,
    }));
    assert!(
        err.contains("closed its output before answering initialize"),
        "{err}"
    );
}

#[test]
fn acp_sign_in_counts_timeout_from_initialize_answer() {
    let link = format!("stderr-link:{GOOGLE}");
    let core = Core::with_env("agy-slow", &[("NUNCHIRO_SIGNIN_TIMEOUT_MS", "1500")]);
    let (_, state) = google_sign_in(
        &core,
        &["methods:google", &link, "slow-start:2", "hold"],
        ended,
    );
    assert_eq!(state["reason"], "timed_out", "{state}");
    assert_eq!(state["link"], GOOGLE, "{state}");
    wait_gone(pid_of(&core, AGY), "the agent outlived the timeout");
    assert_eq!(check_folders_left(&core), 0);
}

#[test]
fn other_agents_keep_the_generic_link_gate_and_offer_no_paste() {
    let core = Core::new("agy-other", "");
    let modes = [
        "methods:google",
        "link:https://acme.example/login?x=1",
        "env",
        "hold",
    ];
    approved_signin(&core, "sg", &modes);
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth-personal"));
    let state = sign_in_until(&core, &attempt, shown);
    assert_eq!(state["link"], "https://acme.example/login?x=1");
    assert_eq!(state["paste"], false, "{state}");
    assert!(
        core.err(paste(&attempt, "http://127.0.0.1:5000/?state=st4te&code=c"))
            .contains("not the redirect URL")
    );
    let env = fs::read_to_string(core.home.join("sg.state.env")).unwrap();
    assert!(!env.contains("BROWSER="), "{env}");
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    // Antigravity's own card never shows a link that is not Google's, also when the agent asks by elicitation.
    let (_, state) = google_sign_in(
        &core,
        &["methods:google", "link:https://acme.example/login?x=1"],
        ended,
    );
    assert!(state["link"].is_null(), "{state}");
    assert_eq!(state["reason"], "bad_link", "{state}");
}

#[test]
fn antigravity_runs_get_only_the_fixed_variables() {
    let core = Core::new("agy-env", "");
    let seen = |core: &Core| -> Vec<String> {
        let text = fs::read_to_string(core.home.join("antigravity.state.env")).unwrap();
        // Only the names a core could pass: macOS and its python3 add some of their own (CPATH, LC_CTYPE, ...).
        let ours = [
            "AGY_",
            "ANTIGRAVITY_",
            "BROWSER=",
            "GEMINI_",
            "PYTHONUNBUFFERED=",
            "HOME=",
            "PATH=",
            "TMPDIR=",
            "NUNCHIRO_",
            "ACP_TEST_",
        ];
        text.lines()
            .filter(|l| ours.iter().any(|name| l.starts_with(name)))
            .map(String::from)
            .collect()
    };
    let link = format!("stderr-link:{GOOGLE}");
    let modes = [
        "methods:google,apikey,term-login,agent",
        "env",
        &link,
        "hold",
    ];
    // The CLI (any command that is not the runtime): only the helper, only at sign-in.
    let entry = approved_signin(&core, AGY, &modes);
    let check = check_of(&core, &entry);
    let ids: Vec<_> = check["auth_methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].clone())
        .collect();
    assert_eq!(ids, ["oauth-personal", "terminal-login"], "{check}");
    assert_eq!(seen(&core), Vec::<String>::new());
    assert!(
        core.err(json!({"op":"acp_agent_sign_in","name":AGY,"method":"gemini-api-key"}))
            .contains("no longer reports")
    );
    let attempt = attempt_of(&sign_in(&core, AGY, "oauth-personal"));
    sign_in_until(&core, &attempt, shown);
    let env = seen(&core);
    assert_eq!(env.len(), 2, "{env:?}");
    let helper = env[0]
        .strip_prefix("BROWSER='")
        .unwrap()
        .strip_suffix("/open' %s")
        .unwrap();
    assert!(helper.ends_with("/bin"), "{env:?}");
    let sign_in_path = format!("PATH={helper}:/usr/bin:/bin:/usr/sbin:/sbin");
    assert_eq!(env[1], sign_in_path);
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    sign_in_until(&core, &attempt, ended);
    assert!(
        !core.home.join("providers").exists(),
        "the CLI got a profile folder"
    );

    // A recorded runtime folder (here the 1.4.1 layout an earlier Nunchiro installed): its variables on every run.
    let fixture = entry["args"][0].as_str().unwrap();
    let wrapper = format!("#!/bin/sh\nexec /usr/bin/python3 {fixture} \"$@\"\n");
    let installed = |dir: &Path, release: &str, version: &str, files: &[(&str, &str)]| {
        fs::create_dir_all(dir).unwrap();
        let mut sizes = serde_json::Map::new();
        for (name, text) in files {
            fs::write(dir.join(name), text).unwrap();
            fs::set_permissions(dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
            sizes.insert(name.to_string(), text.len().into());
        }
        let record = json!({"release_id": release, "version": version, "files": sizes});
        fs::write(dir.join(".install-complete.json"), record.to_string()).unwrap();
        dir.join(files[0].0)
    };
    let bin = core.project.join("bin");
    let legacy = [
        ("agy_acp_server.par", wrapper.as_str()),
        ("localharness_external", "#!/bin/sh\n"),
    ];
    let mut runtime = entry.clone();
    runtime["command"] = json!(installed(&bin, "1.4.1", "1.4.1", &legacy));
    runtime["args"].as_array_mut().unwrap().remove(0);
    core.ok(json!({"op":"acp_agent_add","entry":runtime}));
    core.approve(AGY);
    check_of(&core, &runtime);
    let profile = core.home.join("providers/antigravity/profile");
    let fixed = |browser: &str| {
        vec![
            "AGY_ACP_FORCE_FILE_STORAGE=1".to_string(),
            format!(
                "ANTIGRAVITY_HARNESS_PATH={}",
                fs::canonicalize(bin.join("localharness_external"))
                    .unwrap()
                    .display()
            ),
            format!("BROWSER={browser}"),
            format!("GEMINI_HOME={}", profile.display()),
            "PYTHONUNBUFFERED=1".to_string(),
        ]
    };
    assert_eq!(seen(&core), fixed("/usr/bin/true"));
    let attempt = attempt_of(&sign_in(&core, AGY, "oauth-personal"));
    sign_in_until(&core, &attempt, shown);
    let env = seen(&core);
    let browser = env[2].strip_prefix("BROWSER=").unwrap().to_string();
    let helper = browser
        .strip_prefix('\'')
        .unwrap()
        .strip_suffix("/open' %s")
        .unwrap();
    let mut want = fixed(&browser);
    want.insert(4, format!("PATH={helper}:/usr/bin:/bin:/usr/sbin:/sbin"));
    assert_eq!(env, want);
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    sign_in_until(&core, &attempt, ended);

    // The 1.5.28 runtime: self-update and the Keychain off, no harness and no BROWSER; at sign-in only the PATH.
    let one = [("antigravity", wrapper.as_str())];
    runtime["command"] = json!(installed(
        &core.project.join("bin2"),
        "1.5.28-5974023193100288",
        "1.5.28",
        &one
    ));
    core.ok(json!({"op":"acp_agent_add","entry":runtime}));
    core.approve(AGY);
    check_of(&core, &runtime);
    let current = vec![
        "AGY_CLI_DISABLE_AUTO_UPDATE=true".to_string(),
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1".to_string(),
        format!("GEMINI_HOME={}", profile.display()),
    ];
    assert_eq!(seen(&core), current);
    let attempt = attempt_of(&sign_in(&core, AGY, "oauth-personal"));
    sign_in_until(&core, &attempt, shown);
    let env = seen(&core);
    let path = env.iter().find_map(|l| l.strip_prefix("PATH=")).unwrap();
    let helper = path.strip_suffix(":/usr/bin:/bin:/usr/sbin:/sbin").unwrap();
    assert!(
        helper.ends_with("/bin") && helper.contains("/acp-check/"),
        "{env:?}"
    );
    let mut want = current.clone();
    want.push(format!("PATH={path}"));
    assert_eq!(env, want);
    let settings = profile.join("antigravity-acp/settings.json");
    assert_eq!(
        fs::read_to_string(&settings).unwrap(),
        r#"{"auth":{"type":"oauth-personal"}}"#
    );
    assert_eq!(
        settings.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        profile.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    sign_in_until(&core, &attempt, ended);
}

fn pid_of(core: &Core, name: &str) -> i32 {
    fs::read_to_string(core.home.join(format!("{name}.state.pid")))
        .unwrap()
        .parse()
        .unwrap()
}
fn wait_gone(pid: i32, what: &str) {
    let until = Instant::now() + Duration::from_secs(10);
    while alive(pid) {
        assert!(Instant::now() < until, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn acp_sign_in_waits_for_a_running_check() {
    let core = std::sync::Arc::new(Core::new("signin-slot", ""));
    approved_signin(&core, "sg", &["methods:agent"]);
    let entry = core.fake("fake", &["hang"], &[]);
    let holding = {
        let core = core.clone();
        thread::spawn(move || core.ok(json!({"op":"acp_agent_check","entry":entry})))
    };
    thread::sleep(Duration::from_millis(800));
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    assert_eq!(sign_in_until(&core, &attempt, ended)["phase"], "signed_in");
    holding.join().unwrap();
}

#[test]
fn acp_sign_in_times_out_and_ends_the_agent() {
    let core = Core::with_env("signin-time", &[("NUNCHIRO_SIGNIN_TIMEOUT_MS", "300")]);
    approved_signin(&core, "sg", &["methods:agent", "hold"]);
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "failed", "{state}");
    assert_eq!(state["reason"], "timed_out", "{state}");
    wait_gone(pid_of(&core, "sg"), "the agent outlived the timeout");
}

#[test]
fn acp_sign_in_fails_when_the_agent_exits() {
    let core = Core::new("signin-exit", "");
    approved_signin(&core, "sg", &["methods:agent", "exit"]);
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "failed", "{state}");
    assert_eq!(state["reason"], "exited", "{state}");
    assert!(state["link"].is_null(), "{state}");
}

#[test]
fn acp_sign_in_pressed_twice_keeps_one_attempt_and_the_check_names_it() {
    let core = Core::new("signin-twice", "");
    let entry = approved_signin(&core, "sg", &["methods:agent", "hold"]);
    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    sign_in_until(&core, &attempt, |s| s["phase"] == "waiting");
    let again =
        json!({"op":"acp_agent_sign_in","name":"sg","method":"oauth","project":core.project});
    assert!(core.err(again).contains("already signing in"));
    // A reloaded window finds the running attempt here.
    let live = check_of(&core, &entry)["sign_in"].clone();
    assert_eq!(live["attempt"], attempt.as_str(), "{live}");
    assert_eq!(live["method"], "oauth", "{live}");
    core.ok(json!({"op":"acp_agent_sign_in_cancel","attempt":attempt}));
    sign_in_until(&core, &attempt, ended);
    assert!(check_of(&core, &entry)["sign_in"].is_null());
}

#[test]
fn acp_stopping_core_ends_sign_in_and_sign_out() {
    let core = Core::new("signin-stop", "");
    approved_signin(&core, "si", &["methods:agent", "hold"]);
    approved_signin(&core, "so", &["methods:agent", "logout", "hold"]);
    let attempt = attempt_of(&sign_in(&core, "si", "oauth"));
    sign_in_until(&core, &attempt, |s| s["phase"] == "waiting");
    let signing_in = pid_of(&core, "si");
    // The sign-out holds its connection for as long as the agent does not answer.
    let token = fs::read_to_string(core.home.join("core.token")).unwrap();
    let mut held = UnixStream::connect(core.home.join("core.sock")).unwrap();
    let line = json!({"token": token, "request": {"op":"acp_agent_sign_out","name":"so"}})
        .to_string()
        + "\n";
    held.write_all(line.as_bytes()).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while !core
        .file("so.state.log")
        .is_some_and(|log| String::from_utf8_lossy(&log).contains("\"logout\""))
    {
        assert!(
            Instant::now() < until,
            "the sign-out never reached the agent"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let signing_out = pid_of(&core, "so");
    core.raw(json!({"op":"stop"}));
    wait_gone(signing_in, "a sign-in outlived the core");
    wait_gone(signing_out, "a sign-out outlived the core");
}

// ---------------------------------------------------------------------------------------------------------------
// The test message: one real turn of an approved agent, confined as the check, on the owner's click only

fn approved_fake(core: &Core, name: &str, modes: &[&str]) {
    core.ok(json!({"op":"acp_agent_add","entry":core.fake(name, modes, &[])}));
    core.approve(name);
}
fn try_turn(core: &Core, name: &str) -> Value {
    let reply = core.ok(json!({"op":"acp_agent_try","name":name}));
    assert_eq!(reply["type"], "acp_turn", "{reply}");
    reply["turn"].clone()
}
fn info(core: &Core) -> Value {
    serde_json::from_slice(&core.file("agent.log.info").unwrap()).unwrap()
}
fn check_folders(core: &Core) -> usize {
    fs::read_dir(core.home.join("acp-check")).map_or(0, |d| d.count())
}

#[test]
fn acp_try_answers_in_the_check_folder_and_is_recorded() {
    let core = Core::new("try-ok", "");
    approved_fake(&core, "fake", &["info"]);
    let turn = try_turn(&core, "fake");
    assert_eq!(turn["sent"], true, "{turn}");
    assert_eq!(turn["answer_read"], true, "{turn}");
    assert_eq!(turn["turn_end"], true, "{turn}");
    // Control characters are gone and the text is trimmed.
    assert_eq!(turn["text"], "ready", "{turn}");
    assert!(turn["error"].is_null(), "{turn}");
    assert!(turn["at"].as_u64().unwrap() > 0, "{turn}");
    // It ran in a fresh folder under acp-check/, never a project, and that folder is gone.
    let cwd = info(&core)["cwd"].as_str().unwrap().to_string();
    assert!(cwd.contains("/acp-check/"), "{cwd}");
    assert!(!Path::new(&cwd).exists(), "{cwd}");
    wait_gone(
        info(&core)["pid"].as_i64().unwrap() as i32,
        "the agent outlived the try",
    );
    // The prompt is the fixed text.
    let log = String::from_utf8(core.file("agent.log").unwrap()).unwrap();
    assert!(log.contains("Reply with the one word: ready."), "{log}");
    // The last result is stored and listed.
    let listed = core.ok(json!({"op":"acp_agents"}))["turns"]["fake"].clone();
    assert_eq!(listed["text"], "ready", "{listed}");
    assert!(core.file("agent-turns.json").is_some());
}

#[test]
fn acp_try_needs_approval() {
    let core = Core::new("try-unapproved", "");
    core.ok(json!({"op":"acp_agent_add","entry":core.fake("fake", &[], &[])}));
    assert!(
        core.err(json!({"op":"acp_agent_try","name":"fake"}))
            .contains("approve the agent first")
    );
    assert!(core.file("agent.log").is_none(), "an unapproved agent ran");
}

#[test]
fn acp_try_no_answer_fails_at_the_cap_and_ends_the_agent() {
    let core = Core::with_env("try-silent", &[("NUNCHIRO_ACP_TRY_CAP_MS", "800")]);
    approved_fake(&core, "fake", &["info", "try-silent"]);
    let turn = try_turn(&core, "fake");
    assert_eq!(turn["sent"], true, "{turn}");
    assert_eq!(turn["answer_read"], false, "{turn}");
    assert_eq!(turn["turn_end"], false, "{turn}");
    assert_eq!(turn["failure"], "no_answer", "{turn}");
    wait_gone(
        info(&core)["pid"].as_i64().unwrap() as i32,
        "the agent outlived the cap",
    );
    assert_eq!(check_folders(&core), 0);
}

/// The cap a test shortens is the answer's, counted from the message: an agent slow to open its session (a loaded
/// machine) still gets the message and fails as "no answer", never "did not answer session/new within 0 seconds".
#[test]
fn acp_try_slow_open_still_sends_and_fails_as_no_answer() {
    let core = Core::with_env("try-slow", &[("NUNCHIRO_ACP_TRY_CAP_MS", "800")]);
    approved_fake(&core, "fake", &["try-silent", "slow-open"]);
    let turn = try_turn(&core, "fake");
    assert_eq!(turn["sent"], true, "{turn}");
    assert_eq!(turn["failure"], "no_answer", "{turn}");
    assert_eq!(turn["error"], "No answer in 1 second.", "{turn}");
}

#[test]
fn acp_try_empty_answer_and_error_result_fail() {
    let core = Core::new("try-empty", "");
    approved_fake(&core, "empty", &["try-empty"]);
    let turn = try_turn(&core, "empty");
    assert_eq!(turn["turn_end"], true, "{turn}");
    assert_eq!(turn["answer_read"], false, "{turn}");
    assert_eq!(turn["failure"], "empty", "{turn}");
    approved_fake(&core, "error", &["try-error"]);
    let turn = try_turn(&core, "error");
    assert_eq!(turn["sent"], true, "{turn}");
    assert_eq!(turn["turn_end"], false, "{turn}");
    assert_eq!(turn["failure"], "error", "{turn}");
    assert!(
        turn["error"].as_str().unwrap().contains("quota exceeded"),
        "{turn}"
    );
}

#[test]
fn acp_try_auth_required_is_a_sign_in_failure() {
    let core = Core::new("try-auth", "");
    approved_fake(&core, "fake", &["auth"]);
    let turn = try_turn(&core, "fake");
    assert_eq!(turn["sent"], false, "{turn}");
    assert_eq!(turn["failure"], "not_signed_in", "{turn}");
}

#[test]
fn acp_try_refuses_what_the_agent_asks() {
    let core = Core::new("try-ask", "");
    approved_fake(&core, "fake", &["try-ask"]);
    let turn = try_turn(&core, "fake");
    assert_eq!(turn["turn_end"], true, "{turn}");
    let log = String::from_utf8(core.file("agent.log").unwrap()).unwrap();
    let answer = log
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|m| m["id"].as_str().is_some_and(|id| id.starts_with("agent-")))
        .unwrap_or_else(|| panic!("no answer to the permission request: {log}"));
    assert_eq!(answer["result"]["outcome"]["optionId"], "no", "{answer}");
    assert_eq!(check_folders(&core), 0);
}

#[test]
fn acp_try_refused_for_a_full_token() {
    let core = Core::new("try-full", "");
    approved_fake(&core, "fake", &[]);
    let made = core.ok(json!({"op":"token_create","scope":"full"}));
    let reply = core.raw_as(
        made["secret"].as_str().unwrap(),
        json!({"op":"acp_agent_try","name":"fake"}),
    );
    assert!(reply["Err"].is_string(), "{reply}");
    assert!(
        core.file("agent.log").is_none(),
        "a full token ran the agent"
    );
}

#[test]
fn acp_try_agent_that_stops_reading_fails_fast_and_frees_the_slot() {
    let core = Core::new("try-flood", "");
    approved_fake(&core, "fake", &["info", "try-flood"]);
    let began = Instant::now();
    let turn = try_turn(&core, "fake");
    assert!(began.elapsed() < Duration::from_secs(10), "{turn}");
    assert!(
        turn["error"]
            .as_str()
            .unwrap()
            .contains("not reading its input"),
        "{turn}"
    );
    assert!(
        !turn["error"].as_str().unwrap().contains("os error"),
        "{turn}"
    );
    wait_gone(
        info(&core)["pid"].as_i64().unwrap() as i32,
        "the agent outlived the try",
    );
    assert_eq!(check_folders(&core), 0);
    // The slot is free again: a second try runs (and fails the same way) instead of "a test message is running".
    assert_eq!(try_turn(&core, "fake")["sent"], true);
}

#[test]
fn acp_try_stores_the_agent_error_cut_and_clean() {
    let core = Core::new("try-huge", "");
    approved_fake(&core, "fake", &["try-huge-error"]);
    let turn = try_turn(&core, "fake");
    let error = turn["error"].as_str().unwrap();
    assert!(error.chars().count() <= 200, "{} chars", error.len());
    assert!(!error.chars().any(char::is_control), "{error:?}");
    assert!(core.file("agent-turns.json").unwrap().len() < 4096);
}

#[test]
fn acp_try_cancel_ends_a_running_test_and_a_second_waits_its_turn() {
    let core = Core::new("try-cancel", "");
    approved_fake(&core, "fake", &["info", "try-silent"]);
    let began = Instant::now();
    let running = {
        let (home, token) = (
            core.home.clone(),
            fs::read_to_string(core.home.join("core.token")).unwrap(),
        );
        thread::spawn(move || {
            let mut s = UnixStream::connect(home.join("core.sock")).unwrap();
            let line = json!({"token": token, "request": {"op":"acp_agent_try","name":"fake"}})
                .to_string()
                + "\n";
            s.write_all(line.as_bytes()).unwrap();
            let mut reply = String::new();
            let _ = BufReader::new(s).read_line(&mut reply);
            serde_json::from_str::<Value>(&reply).unwrap()
        })
    };
    let until = Instant::now() + Duration::from_secs(15);
    while !core
        .file("agent.log")
        .is_some_and(|log| String::from_utf8_lossy(&log).contains("session/prompt"))
    {
        assert!(Instant::now() < until, "the prompt never reached the agent");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        core.err(json!({"op":"acp_agent_try","name":"fake"}))
            .contains("a test message is running")
    );
    core.ok(json!({"op":"acp_agent_try","name":"fake","cancel":true}));
    let reply = running.join().unwrap();
    assert_eq!(reply["Err"], "Cancelled.", "{reply}");
    assert!(began.elapsed() < Duration::from_secs(30));
    wait_gone(
        info(&core)["pid"].as_i64().unwrap() as i32,
        "the agent outlived Cancel",
    );
    // A cancelled test keeps no result.
    assert!(core.ok(json!({"op":"acp_agents"}))["turns"]["fake"].is_null());
}

#[test]
fn acp_try_stores_the_version_cut_and_clean() {
    let core = Core::new("try-version", "");
    let wrapper = core.project.join("noisy-agent");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ printf '\\033[31m'; head -c 60000 /dev/zero | tr '\\0' v; echo; exit 0; }}\nexec /usr/bin/python3 {} {}\n",
            fixture().display(),
            core.log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    core.ok(
        json!({"op":"acp_agent_add","entry":{"name":"noisy","command":wrapper,"args":[],"env":[]}}),
    );
    core.approve("noisy");
    let turn = try_turn(&core, "noisy");
    let version = turn["version"].as_str().unwrap();
    assert!(version.chars().count() <= 80, "{} chars", version.len());
    assert!(!version.chars().any(char::is_control), "{version:?}");
}

// ---------------------------------------------------------------------------------------------------------------
// Antigravity PR 2: managed runtime install, verification, removal, and sign-in model discovery

fn rt_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A `.tar.gz` of one regular 0755 file (ustar header, gzip with one stored deflate block).
fn rt_tar_gz(name: &str, data: &[u8]) -> Vec<u8> {
    let mut head = [0u8; 512];
    head[..name.len()].copy_from_slice(name.as_bytes());
    for (range, value) in [
        (100..108, 0o755),
        (108..116, 0),
        (116..124, 0),
        (136..148, 1),
    ] {
        let width = range.len() - 1;
        head[range].copy_from_slice(format!("{value:0width$o}\0").as_bytes());
    }
    head[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
    head[148..156].fill(b' ');
    head[156] = b'0';
    head[257..265].copy_from_slice(b"ustar\x0000");
    let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
    head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut tar = head.to_vec();
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(512) + 1024, 0);
    let len = u16::try_from(tar.len()).expect("one stored block");
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(&tar);
    out.extend_from_slice(&rt_crc32(&tar).to_le_bytes());
    out.extend_from_slice(&(tar.len() as u32).to_le_bytes());
    out
}

fn rt_sha256(bytes: &[u8]) -> String {
    let out = std::process::Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin.take().unwrap().write_all(bytes)?;
            c.wait_with_output()
        })
        .unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

/// The fake runtime as the pinned archive holds it: its one member `antigravity`. Gives the archive, its SHA-256, and
/// the executable's size and SHA-256.
fn fake_runtime_tgz() -> (Vec<u8>, String, usize, String) {
    let fixture_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake_runtime.py");
    let exe = fs::read(&fixture_path).unwrap();
    let archive = rt_tar_gz("antigravity", &exe);
    let hash = rt_sha256(&archive);
    (archive, hash, exe.len(), rt_sha256(&exe))
}

fn rt_serve(handler: impl Fn(&mut std::net::TcpStream) + Send + 'static) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            handler(&mut stream);
        }
    });
    format!("http://127.0.0.1:{port}/")
}

fn rt_update_row(core: &Core) -> Value {
    let rows = core.ok(json!({"op":"agent_update_state"}))["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    rows.into_iter()
        .find(|r| r["tool"] == "antigravity_runtime")
        .unwrap_or(Value::Null)
}

fn rt_wait_row(core: &Core, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let began = Instant::now();
    loop {
        let row = rt_update_row(core);
        if pred(&row) {
            return row;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "never: {what}: {row}"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

fn rt_test_env(
    origin: &str,
    hash: &str,
    archive_len: usize,
    exe_len: usize,
    exe_sha: &str,
) -> String {
    json!({
        "asset": {
            "origin": origin,
            "path": "1.6.7-1/darwin-arm/cli_mac_arm64.tar.gz",
            "sha256": hash,
            "archive_bytes": archive_len,
            "executable_bytes": exe_len,
            "executable_sha256": exe_sha,
        }
    })
    .to_string()
}

#[test]
fn install_writes_the_entry_and_grants_exactly_it() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let origin = rt_serve(move |stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            archive.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&archive);
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-inst", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    // Pre-populate an entry with a custom display name to confirm display is preserved.
    core.ok(json!({
        "op": "acp_agent_add",
        "entry": {"name": AGY, "command": "/usr/bin/true", "args": [], "env": [], "display": "My AGY"}
    }));
    core.approve(AGY);

    let before = rt_update_row(&core);
    assert_eq!(before["size_bytes"], archive_len, "{before}");
    assert!(before["installed"].is_null(), "{before}");

    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    let done = rt_wait_row(&core, "runtime installed", |r| {
        r["run"].is_null() && r["installed"] == "1.6.7"
    });
    let expected_cmd = fs::canonicalize(&core.home)
        .unwrap()
        .join("providers/antigravity/runtime")
        .join(&hash)
        .join("antigravity")
        .display()
        .to_string();
    assert_eq!(done["path"], expected_cmd, "{done}");
    assert_eq!(done["newer"], false, "{done}");

    // Activated in agents.toml with its ACP arguments, display preserved, and approved: the owner asked for this install.
    let row = acp_row(&core, AGY);
    assert_eq!(row["command"], expected_cmd, "{row}");
    let profile = fs::canonicalize(core.home.join("providers/antigravity/profile")).unwrap();
    let args = json!([
        "acp",
        "--gemini-dir",
        profile,
        "--app-data-dir",
        "antigravity-acp"
    ]);
    assert_eq!(row["args"], args, "{row}");
    assert_eq!(row["display"], "My AGY", "{row}");
    assert_eq!(row["state"], "approved", "{row}");
    let granted = core.status(AGY)["hash"].clone();

    // The grant is for exactly that entry: an owner's change of it asks again and cannot start.
    let mut edited =
        json!({"name": AGY, "command": expected_cmd, "args": args, "env": [], "display": "My AGY"});
    edited["args"]
        .as_array_mut()
        .unwrap()
        .push(json!("--extra"));
    core.ok(json!({"op": "acp_agent_add", "entry": edited}));
    let row = acp_row(&core, AGY);
    assert_eq!(row["state"], "changed", "{row}");
    assert_ne!(core.status(AGY)["hash"], granted);
    assert!(
        core.start(AGY)["Err"].is_string(),
        "a changed runtime entry must not start"
    );
    // So does a hand edit of agents.toml.
    let toml_path = core.home.join("agents.toml");
    let toml = fs::read_to_string(&toml_path).unwrap();
    fs::write(&toml_path, toml.replace("\"--extra\"", "\"--other\"")).unwrap();
    let row = acp_row(&core, AGY);
    assert_eq!(row["state"], "changed", "{row}");
    assert!(
        core.start(AGY)["Err"].is_string(),
        "a hand-edited runtime entry must not start"
    );
    // The exact installed entry back: its own grant holds again.
    let installed =
        json!({"name": AGY, "command": expected_cmd, "args": args, "env": [], "display": "My AGY"});
    core.ok(json!({"op": "acp_agent_add", "entry": installed}));
    assert_eq!(acp_row(&core, AGY)["state"], "approved");

    // Record permissions and staging cleanup.
    let rec = core
        .home
        .join("providers/antigravity/runtime")
        .join(&hash)
        .join(".install-complete.json");
    assert_eq!(rec.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let staging: Vec<_> = fs::read_dir(core.home.join("providers/antigravity/runtime"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".install-"))
        .collect();
    assert!(staging.is_empty(), "leftover staging: {staging:?}");

    // Approve and verify check succeeds (runtime speaks ACP v1 and asks for Google sign-in).
    core.approve(AGY);
    let check = check_of(
        &core,
        &json!({"name": AGY, "command": expected_cmd, "args": args, "env": []}),
    );
    assert!(check["acp_v1_ms"].is_number(), "{check}");
    assert_eq!(check["signed_in"], false, "{check}");
    assert_eq!(check["can_logout"], true, "{check}");
    let argv = fs::read_to_string(profile.join("argv")).unwrap();
    assert_eq!(
        argv,
        format!(
            "acp --gemini-dir {} --app-data-dir antigravity-acp",
            profile.display()
        )
    );
}

/// An auto-approved runtime whose binary changed afterwards never runs from the login tab: the grant binds the entry's
/// text, and the runtime folder is verified again in front of the start.
#[test]
fn login_refuses_a_tampered_auto_approved_runtime() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let origin = rt_serve(move |stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            archive.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&archive);
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-tamper", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "runtime installed", |r| {
        r["run"].is_null() && r["installed"] == "1.6.7"
    });
    assert_eq!(acp_row(&core, AGY)["state"], "approved");

    // Each start checks the recorded sizes, so the binary is changed to another size.
    let exe = core
        .home
        .join("providers/antigravity/runtime")
        .join(&hash)
        .join("antigravity");
    let mut bytes = fs::read(&exe).unwrap();
    bytes.extend_from_slice(b"\n# tampered\n");
    fs::write(&exe, bytes).unwrap();
    assert_eq!(
        acp_row(&core, AGY)["state"],
        "approved",
        "the grant binds the text"
    );

    let err = core.err(json!({"op": "acp_agent_login", "name": AGY, "project": core.project}));
    assert_eq!(err, "reinstall the Antigravity runtime");
    assert!(
        !core
            .sessions()
            .iter()
            .any(|s| s["label"] == "Login: antigravity"),
        "a login tab started"
    );
}

#[test]
fn a_failed_install_leaves_the_old_entry_and_runtime_untouched() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let origin = rt_serve(move |stream| {
        let head =
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-fail", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    let old_entry = core.fake(AGY, &[], &[]);
    core.ok(json!({"op": "acp_agent_add", "entry": old_entry}));
    core.approve(AGY);
    let old_rt_dir = core
        .home
        .join("providers/antigravity/runtime")
        .join("a".repeat(64));
    fs::create_dir_all(&old_rt_dir).unwrap();
    fs::write(old_rt_dir.join("sentinel"), b"keep").unwrap();

    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    let failed = rt_wait_row(&core, "runtime failed", |r| r["run"]["phase"] == "failed");
    assert!(
        !failed["run"]["text"].as_str().unwrap_or("").is_empty(),
        "{failed}"
    );

    let row = acp_row(&core, AGY);
    assert_eq!(row["command"], old_entry["command"], "{row}");
    assert_eq!(row["state"], "approved", "{row}");
    assert_eq!(fs::read(old_rt_dir.join("sentinel")).unwrap(), b"keep");
}

#[test]
fn cancel_and_core_stop_kill_download_and_remove_staging() {
    let origin = rt_serve(|stream| {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 500000\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(b"chunk");
        let _ = stream.flush();
        thread::sleep(Duration::from_secs(30));
    });
    let cfg = rt_test_env(&origin, &"d".repeat(64), 500_000, 100, &"d".repeat(64));

    // Part A: explicit cancel
    let core = Core::with_env("agy-canc", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "running", |r| {
        r["run"]["phase"] == "running" && r["run"]["total_bytes"] == 500_000
    });
    core.ok(json!({"op": "agent_update_cancel", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "cancelled", |r| r["run"].is_null());
    let rt_dir = core.home.join("providers/antigravity/runtime");
    assert!(
        !rt_dir.exists() || fs::read_dir(&rt_dir).unwrap().next().is_none(),
        "staging remained after cancel"
    );

    // Part B: core stop cleans staging
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "running before stop", |r| {
        r["run"]["phase"] == "running"
    });
    core.raw(json!({"op": "stop"}));
    let began = Instant::now();
    loop {
        let empty = !rt_dir.exists() || fs::read_dir(&rt_dir).unwrap().next().is_none();
        if empty {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "staging remained after core stop"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

#[test]
fn a_second_install_while_one_runs_is_refused() {
    let origin = rt_serve(|stream| {
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 500000\r\nConnection: close\r\n\r\n");
        let _ = stream.write_all(b"chunk");
        let _ = stream.flush();
        thread::sleep(Duration::from_secs(30));
    });
    let cfg = rt_test_env(&origin, &"e".repeat(64), 500_000, 100, &"e".repeat(64));
    let core = Core::with_env("agy-dup", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "running", |r| r["run"]["phase"] == "running");
    let err = core.err(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    assert!(err.contains("already running"), "{err}");
    core.ok(json!({"op": "agent_update_cancel", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "cancelled", |r| r["run"].is_null());
}

#[test]
fn a_changed_or_missing_runtime_file_is_refused_across_all_entry_points() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let origin = rt_serve(move |stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            archive.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&archive);
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-tamp", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    let done = rt_wait_row(&core, "installed", |r| {
        r["run"].is_null() && r["installed"] == "1.6.7"
    });
    core.approve(AGY);
    let cmd = done["path"].as_str().unwrap().to_string();

    // Tamper the executable's size -> every entry point refuses with "reinstall the Antigravity runtime".
    let executable = core
        .home
        .join("providers/antigravity/runtime")
        .join(&hash)
        .join("antigravity");
    fs::write(&executable, b"tampered").unwrap();

    let check = check_of(
        &core,
        &json!({"name": AGY, "command": cmd, "args": [], "env": []}),
    );
    assert!(
        check["error"]
            .as_str()
            .unwrap_or("")
            .contains("reinstall the Antigravity runtime"),
        "{check}"
    );
    assert!(
        core.err(json!({"op": "acp_agent_sign_in", "name": AGY, "method": "oauth-personal"}))
            .contains("reinstall the Antigravity runtime")
    );
    assert!(
        core.err(json!({"op": "acp_agent_sign_out", "name": AGY}))
            .contains("reinstall the Antigravity runtime")
    );
    let try_reply = core.ok(json!({"op": "acp_agent_try", "name": AGY}));
    assert!(
        try_reply["turn"]["error"]
            .as_str()
            .unwrap_or("")
            .contains("reinstall the Antigravity runtime"),
        "{try_reply}"
    );
    assert!(
        core.start(AGY)["Err"]
            .as_str()
            .unwrap_or("")
            .contains("reinstall the Antigravity runtime")
    );
    // Listing skips `--version` on the tampered runtime.
    let row = acp_row(&core, AGY);
    assert!(row["version"].is_null(), "{row}");
}

#[test]
fn removing_the_entry_removes_the_runtime_keeps_the_profile_and_is_refused_while_in_use() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let req_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let req_count_c = req_count.clone();
    let origin = rt_serve(move |stream| {
        let n = req_count_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n == 0 {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                archive.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&archive);
        } else {
            // Second install request stalls so we can test refusal while an install is live.
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                archive.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&archive[..10]);
            let _ = stream.flush();
            thread::sleep(Duration::from_secs(30));
        }
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-rm", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "installed", |r| {
        r["run"].is_null() && r["installed"] == "1.6.7"
    });
    core.approve(AGY);

    let profile_dir = core.home.join("providers/antigravity/profile");
    fs::create_dir_all(&profile_dir).unwrap();
    fs::write(profile_dir.join("signed-in"), b"").unwrap();
    let profile_marker = profile_dir.join("keep.txt");
    fs::write(&profile_marker, b"signed-in-profile").unwrap();
    let rt_dir = core.home.join("providers/antigravity/runtime");
    assert!(rt_dir.exists());
    let remove_req = json!({"op": "acp_agent_add", "entry": {"name": AGY, "command": "", "args": [], "env": []}});

    // 1. Refused while an Antigravity session is running.
    let sid = core.start(AGY)["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let began = Instant::now();
    while core.session(&sid)["model"].is_null() {
        assert!(began.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(30));
    }
    assert!(
        core.err(remove_req.clone())
            .contains("stop running Antigravity sessions"),
        "must refuse remove while session runs"
    );
    assert!(rt_dir.exists());
    core.ok(json!({"op": "close", "id": sid}));
    let began = Instant::now();
    while core.session(&sid)["state"] == "running" {
        assert!(began.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(30));
    }

    // 2. Refused while a sign-in is live.
    let hold_flag = profile_dir.join("hold-auth");
    fs::write(&hold_flag, b"").unwrap();
    let attempt = attempt_of(&sign_in(&core, AGY, "oauth-personal"));
    sign_in_until(&core, &attempt, |s| s["phase"] == "waiting");
    assert!(
        core.err(remove_req.clone())
            .contains("finish or cancel Antigravity sign-in"),
        "must refuse remove while sign-in is live"
    );
    assert!(rt_dir.exists());
    core.ok(json!({"op": "acp_agent_sign_in_cancel", "attempt": attempt}));
    sign_in_until(&core, &attempt, ended);
    let _ = fs::remove_file(&hold_flag);

    // 3. Refused while a runtime install is live.
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "reinstall running", |r| {
        r["run"]["phase"] == "running"
    });
    assert!(
        core.err(remove_req.clone())
            .contains("cancel the Antigravity runtime install"),
        "must refuse remove while install runs"
    );
    assert!(rt_dir.exists());
    core.ok(json!({"op": "agent_update_cancel", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "reinstall cancelled", |r| r["run"].is_null());

    // 4. Succeeds once idle: deletes runtime/ and keeps profile/.
    core.ok(remove_req);
    assert!(!rt_dir.exists(), "runtime folder must be deleted on remove");
    assert_eq!(
        fs::read(&profile_marker).unwrap(),
        b"signed-in-profile",
        "profile must stay on remove"
    );
}

#[test]
fn removing_antigravity_keeps_runtime_while_another_entry_uses_it() {
    let (archive, hash, exe_len, exe_sha) = fake_runtime_tgz();
    let archive_len = archive.len();
    let origin = rt_serve(move |stream| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            archive.len()
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&archive);
    });
    let cfg = rt_test_env(&origin, &hash, archive_len, exe_len, &exe_sha);
    let core = Core::with_env("agy-shr", &[("NUNCHIRO_ANTIGRAVITY_RUNTIME_TEST", &cfg)]);
    core.ok(json!({"op": "agent_update_start", "tool": "antigravity_runtime"}));
    rt_wait_row(&core, "installed", |r| {
        r["run"].is_null() && r["installed"] == "1.6.7"
    });
    let agy_cmd = acp_row(&core, AGY)["command"].as_str().unwrap().to_string();
    let rt_dir = core.home.join("providers/antigravity/runtime");
    assert!(rt_dir.exists());

    // Add a second ACP entry pointing into the same managed runtime directory.
    core.ok(json!({
        "op": "acp_agent_add",
        "entry": {"name": "agy_copy", "command": agy_cmd, "args": [], "env": []}
    }));

    // Removing antigravity must NOT delete the runtime while agy_copy still points inside it.
    core.ok(json!({
        "op": "acp_agent_add",
        "entry": {"name": AGY, "command": "", "args": [], "env": []}
    }));
    assert!(
        rt_dir.exists(),
        "runtime must stay while another entry still references it"
    );

    // Removing the last remaining entry pointing into the runtime cleans it up.
    core.ok(json!({
        "op": "acp_agent_add",
        "entry": {"name": "agy_copy", "command": "", "args": [], "env": []}
    }));
    assert!(
        !rt_dir.exists(),
        "runtime must be deleted once no entry references it"
    );
}

#[test]
fn sign_in_stores_the_models_and_thinking_levels() {
    let core = Core::new("sg-mod", "");
    approved_signin(&core, "sg", &["methods:agent", "models"]);
    let before = acp_row(&core, "sg");
    assert_eq!(before["models"].as_array().unwrap().len(), 0, "{before}");
    assert_eq!(before["efforts"].as_array().unwrap().len(), 0, "{before}");

    let attempt = attempt_of(&sign_in(&core, "sg", "oauth"));
    let state = sign_in_until(&core, &attempt, ended);
    assert_eq!(state["phase"], "signed_in", "{state}");

    // Without starting any session, models and thinking levels are already stored and listed.
    let after = acp_row(&core, "sg");
    let models: Vec<_> = after["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["value"].as_str().unwrap())
        .collect();
    let efforts: Vec<_> = after["efforts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["value"].as_str().unwrap())
        .collect();
    assert_eq!(models, ["gemini-2.5-pro", "gemini-2.5-flash"], "{after}");
    assert_eq!(efforts, ["low", "medium", "high"], "{after}");
}
