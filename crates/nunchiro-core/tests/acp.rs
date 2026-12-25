//! V2-4a: the ACP client in the core against a fake ACP v1 agent (`fixtures/acp/fake_agent.py`), through a real
//! `serve` over the owner socket. Tests compare tokens and never print them.
#[path = "fixtures/home.rs"]
mod home;
use home::cli;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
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
    /// Extra environment for `serve` (round 2: a test HOME).
    env: Vec<(String, PathBuf)>,
    home: PathBuf,
    project: PathBuf,
    log: PathBuf,
    process: Option<Child>,
}
impl Core {
    /// A core whose `agents.toml` holds `toml` (`{fake}` is replaced by a fake agent entry's command and args).
    fn new(tag: &str, toml: &str) -> Self {
        Self::with_env(tag, toml, |_| vec![])
    }
    fn with_env(tag: &str, toml: &str, env: impl Fn(&Path) -> Vec<(String, PathBuf)>) -> Self {
        let home = home::short(tag);
        // The project is not inside the core's home: an ACP agent never reaches that (round 2).
        let project = home::short(&format!("{tag}p"));
        let env = env(&project);
        let log = home.join("agent.log");
        let fake = format!(
            "command = \"/usr/bin/python3\"\nargs = [{:?}, {:?}",
            fixture().display().to_string(),
            log.display().to_string()
        );
        // `{slow}`: the same fake behind a shim that holds each permission request back 3 s (see `SLOW_AGENT`).
        let slow = fake.replacen(
            "args = [",
            &format!(
                "args = [{:?}, ",
                home.join("slow_agent.py").display().to_string()
            ),
            1,
        ) + ", \"3\"";
        fs::write(home.join("slow_agent.py"), SLOW_AGENT).unwrap();
        fs::write(
            home.join("agents.toml"),
            toml.replace("{fake}", &fake).replace("{slow}", &slow),
        )
        .unwrap();
        let mut core = Self {
            home,
            project,
            log,
            process: None,
            env,
        };
        core.serve();
        core
    }
    fn serve(&mut self) {
        let process = home::git_env::scrubbed(cli())
            .arg("serve")
            .env("NUNCHIRO_HOME", &self.home)
            .env("CLAUDE_CONFIG_DIR", self.home.join("claude-home"))
            .env("CODEX_HOME", self.home.join("codex-home"))
            .env("PATH", "/usr/bin:/bin")
            .env("ACP_TEST_ALLOWED", "yes")
            .env("ACP_TEST_SECRET", "must-not-reach-the-agent")
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_WINDOW_ORIGINS")
            .env("NUNCHIRO_SSH", "/usr/bin/false")
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(self.home.join("core.log")).unwrap())
            .spawn()
            .unwrap();
        self.process = Some(process);
        let until = Instant::now() + Duration::from_secs(30);
        while self.raw(json!({"op":"snapshot"}))["Ok"]["type"] != "snapshot" {
            assert!(Instant::now() < until, "core did not become ready");
            thread::sleep(Duration::from_millis(20));
        }
    }
    fn stop(&mut self) {
        let _ = self.raw(json!({"op":"stop"}));
        if let Some(mut process) = self.process.take() {
            let until = Instant::now() + Duration::from_secs(10);
            while process.try_wait().unwrap().is_none() && Instant::now() < until {
                thread::sleep(Duration::from_millis(20));
            }
            let _ = process.kill();
            let _ = process.wait();
        }
    }
    fn raw(&self, request: Value) -> Value {
        let token = fs::read_to_string(self.home.join("core.token")).unwrap_or_default();
        self.raw_as(&token, request)
    }
    fn raw_as(&self, token: &str, request: Value) -> Value {
        let Ok(mut s) = UnixStream::connect(self.home.join("core.sock")) else {
            return Value::Null;
        };
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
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
    fn approve(&self, name: &str) -> String {
        let view = self.ok(json!({"op":"acp_agent_status","name":name}))["view"].clone();
        let hash = view["hash"].as_str().unwrap().to_string();
        self.ok(json!({"op":"acp_agent_grant","name":name,"hash":hash}));
        hash
    }
    fn start(&self, name: &str, resume: Option<&str>) -> Value {
        self.raw(
            json!({"op":"start","session":{"kind":"acp","project":self.project,"args":[name],
            "model":null,"effort":null,"resume":resume}}),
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
    fn prompt(&self, id: &str, text: &str) {
        self.ok(json!({"op":"agent_prompt","id":id,"text":text}));
    }
    /// The first pending item of `id` not in `seen`, and how long the test thread waited for it. The 30x test
    /// measures the product claim from the item's own `observed_at`, not from this figure.
    fn next_item(&self, id: &str, seen: &[String]) -> (Value, Duration) {
        self.next_item_within(id, seen, STALL)
    }
    fn next_item_within(&self, id: &str, seen: &[String], stall: Duration) -> (Value, Duration) {
        let began = Instant::now();
        let item = wait_until(&format!("a queue item for {id}"), stall, || {
            let session = self.session(id);
            let item = session["pending"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|i| !seen.contains(&i["id"].as_str().unwrap().to_string()))
                .cloned();
            // Progress: the agent log grew, the queue changed, or the chat moved.
            let mark = format!(
                "log {} / pending {} / chat {}",
                self.log_len(),
                session["pending"],
                self.chat(id).len()
            );
            (item, mark)
        });
        (item, began.elapsed())
    }
    fn log_len(&self) -> u64 {
        fs::metadata(&self.log).map_or(0, |m| m.len())
    }
    /// Responses the agent got from the client (lines with an id and no method), in order.
    fn responses(&self) -> Vec<Value> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|m| m.get("method").is_none() && m.get("id").is_some())
            .collect()
    }
    fn logged(&self, method: &str) -> Vec<Value> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|m| m["method"] == method)
            .collect()
    }
    fn wait_responses(&self, count: usize) -> Vec<Value> {
        // Progress: the agent log grew (the core delivered something more).
        wait_until(&format!("{count} agent responses"), STALL, || {
            let responses = self.responses();
            let mark = format!("log {} / responses {}", self.log_len(), responses.len());
            ((responses.len() >= count).then_some(responses), mark)
        })
    }
    fn answer(&self, item: &Value, answer: &str) {
        // V2-8e: the window's allow of an ACP request (always risky) is the card's confirmed one.
        self.ok(json!({"op":"answer","item":item["id"],"answer":{"type":answer},"confirmed":true}));
    }
    /// The last agent text chunk the chat shows for `id`.
    fn chat(&self, id: &str) -> Vec<Value> {
        self.ok(json!({"op":"chat_page","id":id}))["page"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["data"].clone())
            .collect()
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        self.stop();
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.home);
            let _ = fs::remove_dir_all(&self.project);
        }
    }
}

/// How long a wait may see nothing move (agent log, queue, chat) before it gives up. Not a total budget: a wait that
/// keeps making progress under load is never cut off (V2.5-47).
const STALL: Duration = Duration::from_secs(20);

/// Polls `step` (its value when done, plus a mark of everything that can move) until it is done. Gives up only after
/// `stall` with an unchanged mark, naming what it waited for and the last mark; a hang with no progress still fails.
fn wait_until<T>(what: &str, stall: Duration, mut step: impl FnMut() -> (Option<T>, String)) -> T {
    let (mut last, mut moved) = (String::new(), Instant::now());
    loop {
        let (done, mark) = step();
        if let Some(done) = done {
            return done;
        }
        if mark != last {
            (last, moved) = (mark, Instant::now());
        }
        assert!(
            moved.elapsed() < stall,
            "no progress for {stall:?} waiting for {what}; last state: {last}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// A shim in front of the fake agent: it holds each `session/request_permission` back 3 s and sends one tool-call
/// update halfway, so the core shows progress before the late request.
const SLOW_AGENT: &str = r#"
import json, subprocess, sys, time
fixture, log, delay = sys.argv[1], sys.argv[2], float(sys.argv[3])
child = subprocess.Popen([sys.executable, fixture, log], stdout=subprocess.PIPE, text=True)
for line in child.stdout:
    if '"session/request_permission"' in line:
        time.sleep(delay / 2)
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": json.loads(line)["params"]["sessionId"],
            "update": {"sessionUpdate": "tool_call", "toolCallId": "slow", "title": "working"}}}) + "\n")
        sys.stdout.flush()
        time.sleep(delay / 2)
    sys.stdout.write(line)
    sys.stdout.flush()
"#;

/// Wall clock in ms, the unit of a queue item's `observed_at`.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// How long the core took to raise `item` after `sent` (the call that caused the request): the core's own
/// `observed_at`, so a starved test thread polling late does not count against the measurement.
fn reached(item: &Value, sent: u64) -> Duration {
    Duration::from_millis(item["observed_at"].as_u64().unwrap().saturating_sub(sent))
}

const FAKE: &str = "[[agent]]\nname = \"fake\"\n{fake}]\nenv = [\"ACP_TEST_ALLOWED\"]\n";

const SLOW: &str = "[[agent]]\nname = \"fake\"\n{slow}]\nenv = [\"ACP_TEST_ALLOWED\"]\n";

fn started(core: &Core) -> String {
    core.approve("fake");
    let reply = core.start("fake", None);
    reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string()
}

/// OpenCode 2.2.5's wire: a write (new file) whose diff is only the in_progress update's rawInput, a read, and an edit
/// whose completed update carries a diff item. One edit card for each file change, none for the read.
#[test]
fn acp_edit_card_for_each_file_change_wherever_the_diff_is() {
    let core = Core::new("acpoc", FAKE);
    let id = started(&core);
    let dir = core.project.display().to_string();
    core.prompt(&id, &format!("opencode:{dir}"));
    wait_completion(&core, &id, 1);
    let edits: Vec<Value> = core
        .chat(&id)
        .into_iter()
        .filter(|d| d["kind"] == "edit")
        .map(|d| json!({"tool_id": d["tool_id"], "path": d["path"], "added": d["added"], "removed": d["removed"]}))
        .collect();
    assert_eq!(
        edits,
        [
            json!({"tool_id": "w", "path": format!("{dir}/hello.txt"), "added": 1, "removed": null}),
            json!({"tool_id": "e", "path": format!("{dir}/notes.txt"), "added": 3, "removed": 3}),
        ]
    );
}

/// The permission answers the agent got: only allow_once / reject_once option ids or `cancelled`, never an always.
fn assert_once_only(responses: &[Value]) {
    for r in responses {
        let outcome = &r["result"]["outcome"];
        if outcome.is_object() {
            match outcome["outcome"].as_str() {
                Some("selected") => assert!(
                    matches!(outcome["optionId"].as_str(), Some("once" | "no")),
                    "{r}"
                ),
                Some("cancelled") => {}
                _ => panic!("unexpected outcome {r}"),
            }
        }
    }
}

#[test]
fn acp_requests_reach_queue_30x() {
    let core = Core::new("acpq", FAKE);
    let id = started(&core);
    let mut seen = vec![];
    let mut latencies = vec![];
    let mut answered = 0;
    for run in 0..30 {
        // A permission with no prompt in flight (the turn already ended).
        let sent = now_ms();
        core.prompt(&id, "later");
        let (item, _) = core.next_item(&id, &seen);
        latencies.push(reached(&item, sent));
        assert_eq!(item["kind"], "permission", "run {run}: {item}");
        seen.push(item["id"].as_str().unwrap().into());
        core.answer(&item, "allow_once");
        answered += 1;
        let last = core.wait_responses(answered).last().cloned().unwrap();
        assert_eq!(last["result"]["outcome"]["optionId"], "once", "run {run}");

        // An elicitation.
        let sent = now_ms();
        core.prompt(&id, "elicit");
        let (item, _) = core.next_item(&id, &seen);
        latencies.push(reached(&item, sent));
        seen.push(item["id"].as_str().unwrap().into());
        core.answer(&item, "deny");
        answered += 1;
        let last = core.wait_responses(answered).last().cloned().unwrap();
        assert_eq!(last["result"]["action"], "decline", "run {run}");

        // A request during cancel: the first one answers `cancelled`, the one the cancel raised reaches the queue.
        let sent = now_ms();
        core.prompt(&id, "cancel-me");
        let (first, _) = core.next_item(&id, &seen);
        latencies.push(reached(&first, sent));
        seen.push(first["id"].as_str().unwrap().into());
        let sent = now_ms();
        core.ok(json!({"op":"agent_keys","id":id,"keys":["esc"]}));
        answered += 1;
        let last = core.wait_responses(answered).last().cloned().unwrap();
        assert_eq!(
            last["result"]["outcome"]["outcome"], "cancelled",
            "run {run}"
        );
        let (during, _) = core.next_item(&id, &seen);
        latencies.push(reached(&during, sent));
        seen.push(during["id"].as_str().unwrap().into());
        core.answer(&during, "deny");
        answered += 1;
        let last = core.wait_responses(answered).last().cloned().unwrap();
        assert_eq!(last["result"]["outcome"]["optionId"], "no", "run {run}");
        assert_eq!(core.logged("session/cancel").len(), run + 1);
    }
    // Ticket 1114 (lead decision): keep a hard regression bound under build load; report ticket 16's 1 s target
    // separately. This interval includes socket dispatch and scheduling the fake agent as well as queue ingestion.
    latencies.sort_unstable();
    let median = latencies[latencies.len() / 2];
    let slowest = *latencies.last().unwrap();
    eprintln!("ACP queue latency: median {median:?}, slowest {slowest:?}; target median < 1s");
    assert!(slowest < Duration::from_secs(5), "slowest item {slowest:?}");
    assert_once_only(&core.responses());
}

/// The wait takes a 3 s late request that shows progress (a tool-call update at 1.5 s) although it is longer than the stall.
#[test]
fn acp_queue_wait_follows_progress() {
    let core = Core::new("acpp", SLOW);
    let id = started(&core);
    let stall = Duration::from_millis(2500);
    core.prompt(&id, "later");
    let (item, took) = core.next_item_within(&id, &[], stall);
    assert_eq!(item["kind"], "permission", "{item}");
    assert!(
        took > stall,
        "the request came after {took:?}: the test must outlast the stall"
    );
}

/// A silent agent (the turn ends, no request) fails the wait within the stall, saying what it waited for.
#[test]
fn acp_queue_wait_gives_up_without_progress() {
    let core = Core::new("acpg", FAKE);
    let id = started(&core);
    let stall = Duration::from_millis(1500);
    core.prompt(&id, "quiet");
    let began = Instant::now();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        core.next_item_within(&id, &[], stall)
    }))
    .expect_err("a silent agent must fail the wait");
    let message = failed.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        message.contains("a queue item")
            && message.contains("no progress")
            && message.contains(&id),
        "{message}"
    );
    assert!(
        began.elapsed() < stall + Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn acp_done_waits_for_open_requests_and_reads_config() {
    let core = Core::new("acpd", FAKE);
    let id = started(&core);
    core.prompt(&id, "say:hello from fake");
    let until = Instant::now() + Duration::from_secs(10);
    while core.session(&id)["attention"]["completion_seq"] != 1 {
        assert!(Instant::now() < until, "{}", core.session(&id));
        thread::sleep(Duration::from_millis(10));
    }
    let session = core.session(&id);
    assert_eq!(session["kind"], "acp");
    assert_eq!(session["acp_agent"], "fake");
    assert_eq!(session["model"], "fast");
    assert_eq!(session["effort"], "high");
    assert!(
        core.chat(&id).iter().any(|d| d["kind"] == "message"
            && d["role"] == "assistant"
            && d["text"] == "hello from fake"),
        "{:?}",
        core.chat(&id)
    );
    // `end_turn` with an open request is not done.
    core.prompt(&id, "later");
    let (item, _) = core.next_item(&id, &[]);
    assert_eq!(core.session(&id)["attention"]["waiting"], true);
    core.answer(&item, "deny");
    // Only allowed env names reach the agent.
    core.prompt(&id, "env");
    let until = Instant::now() + Duration::from_secs(10);
    let env = loop {
        if let Some(text) = core.chat(&id).iter().rev().find_map(|d| {
            d["text"]
                .as_str()
                .filter(|t| t.starts_with('['))
                .map(String::from)
        }) {
            break text;
        }
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    };
    assert!(env.contains("ACP_TEST_ALLOWED"), "{env}");
    for name in ["ACP_TEST_SECRET", "NUNCHIRO_SSH", "NUNCHIRO_HOME", "PATH"] {
        assert!(
            !env.contains(&format!("\"{name}\"")),
            "{name} leaked: {env}"
        );
    }
}

#[test]
fn acp_fs_confined() {
    let core = Core::new("acpf", FAKE);
    let id = started(&core);
    fs::write(core.project.join("inside.txt"), "inside text").unwrap();
    let outside = core.home.join("outside.txt");
    fs::write(&outside, "secret").unwrap();
    std::os::unix::fs::symlink(&outside, core.project.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(&core.home, core.project.join("linkdir")).unwrap();
    fs::hard_link(&outside, core.project.join("hard.txt")).unwrap();
    let project = core.project.display().to_string();
    // Each prompt makes the agent send one fs request, so the client sends one response.
    let mut count = 0;
    let mut ask = |text: String| -> Value {
        core.prompt(&id, &text);
        count += 1;
        core.wait_responses(count).last().cloned().unwrap()
    };
    // Inside the root: read and write work.
    let read = ask(format!("read:{project}/inside.txt"));
    assert_eq!(read["result"]["content"], "inside text", "{read}");
    let wrote = ask(format!("write:{project}/new.txt"));
    assert!(wrote.get("error").is_none(), "{wrote}");
    assert_eq!(
        fs::read_to_string(core.project.join("new.txt")).unwrap(),
        "written by fake"
    );
    // Outside, `..`, a relative path and through symlinks out: refused, nothing read or written.
    for path in [
        outside.display().to_string(),
        format!("{project}/../outside.txt"),
        "inside.txt".into(),
        format!("{project}/link.txt"),
        format!("{project}/linkdir/outside.txt"),
        "/etc/hosts".into(),
    ] {
        let read = ask(format!("read:{path}"));
        assert!(read["error"].is_object(), "read {path}: {read}");
        assert!(!read.to_string().contains("secret"));
        let wrote = ask(format!("write:{path}"));
        assert!(wrote["error"].is_object(), "write {path}: {wrote}");
    }
    // A hard link to a file outside: never written (nor truncated).
    let wrote = ask(format!("write:{project}/hard.txt"));
    assert!(wrote["error"].is_object(), "write hard link: {wrote}");
    assert_eq!(fs::read_to_string(&outside).unwrap(), "secret");
    assert!(!core.home.join("outside.txt.tmp").exists());
    // Terminals run in a core PTY in the session root.
    core.prompt(&id, "term");
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let output = core
            .responses()
            .iter()
            .find_map(|r| r["result"]["output"].as_str().map(String::from));
        if let Some(output) = output {
            assert!(output.contains("hi from pty"), "{output}");
            break;
        }
        assert!(Instant::now() < until, "{:?}", core.responses());
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn acp_unapproved_entry_no_launch() {
    let core = Core::new("acpu", FAKE);
    // Never approved.
    let reply = core.start("fake", None);
    assert!(
        reply["Err"].as_str().unwrap().contains("not approved"),
        "{reply}"
    );
    // Approved, then edited (a session agent rewrites the command): refused until approved again.
    let hash = core.approve("fake");
    let toml = fs::read_to_string(core.home.join("agents.toml")).unwrap();
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("/usr/bin/python3", "/bin/sh"),
    )
    .unwrap();
    let reply = core.start("fake", None);
    assert!(
        reply["Err"].as_str().unwrap().contains("changed"),
        "{reply}"
    );
    // An allowed env name added is a change too.
    fs::write(
        core.home.join("agents.toml"),
        toml.replace(
            "\"ACP_TEST_ALLOWED\"",
            "\"ACP_TEST_ALLOWED\", \"ACP_TEST_SECRET\"",
        ),
    )
    .unwrap();
    let reply = core.start("fake", None);
    assert!(
        reply["Err"].as_str().unwrap().contains("changed"),
        "{reply}"
    );
    // A grant quoting the old hash is refused.
    let reply = core.raw(json!({"op":"acp_agent_grant","name":"fake","hash":hash}));
    assert!(reply["Err"].is_string(), "{reply}");
    assert!(!core.log.exists(), "the agent was launched");
    // Restored and approved as it is now: launches.
    fs::write(core.home.join("agents.toml"), &toml).unwrap();
    assert!(core.start("fake", None)["Ok"].is_object());
    // A value for an env name, or an unknown key, is refused as a whole file.
    fs::write(
        core.home.join("agents.toml"),
        toml.replace("env = [", "secret = \"x\"\nenv = ["),
    )
    .unwrap();
    assert!(core.raw(json!({"op":"acp_agent_status","name":"fake"}))["Err"].is_string());
}

#[test]
fn acp_claude_needs_api_key_env() {
    let claude = |env: &str| {
        format!(
            "[[agent]]\nname = \"claude-acp\"\ncommand = \"/usr/local/bin/claude-agent-acp\"\nargs = []\nenv = [{env}]\n[[agent]]\nname = \"wrap\"\ncommand = \"/usr/bin/npx\"\nargs = [\"@agentclientprotocol/claude-agent-acp\"]\nenv = [{env}]\n"
        )
    };
    for (env, ok) in [
        ("", false),
        ("\"HOME\"", false),
        ("\"CLAUDE_CODE_USE_BEDROCK\"", false),
        ("\"CLAUDE_CODE_USE_VERTEX\"", false),
        ("\"ANTHROPIC_API_KEY\"", true),
        ("\"CLAUDE_CODE_USE_BEDROCK\", \"AWS_PROFILE\"", true),
        ("\"CLAUDE_CODE_USE_BEDROCK\", \"AWS_ACCESS_KEY_ID\"", true),
        (
            "\"CLAUDE_CODE_USE_VERTEX\", \"ANTHROPIC_VERTEX_PROJECT_ID\"",
            true,
        ),
    ] {
        let core = Core::new("acpc", &claude(env));
        for name in ["claude-acp", "wrap"] {
            let view = core.ok(json!({"op":"acp_agent_status","name":name}))["view"].clone();
            let grant = core.raw(json!({"op":"acp_agent_grant","name":name,"hash":view["hash"]}));
            let start = core.start(name, None);
            if ok {
                assert!(view["refused"].is_null(), "{env}: {view}");
                assert!(grant["Ok"].is_object(), "{env}: {grant}");
                // Accepted: it gets past the refusal and fails only because the command does not exist here.
                assert!(
                    !start.to_string().contains("ANTHROPIC_API_KEY"),
                    "{env}: {start}"
                );
            } else {
                assert!(
                    view["refused"]
                        .as_str()
                        .unwrap()
                        .contains("ANTHROPIC_API_KEY"),
                    "{env}: {view}"
                );
                assert!(grant["Err"].is_string(), "{env}: {grant}");
                assert!(
                    start["Err"].as_str().unwrap().contains("ANTHROPIC_API_KEY"),
                    "{env}: {start}"
                );
            }
        }
    }
}

#[test]
fn acp_entry_with_claude_only_in_a_folder_name_is_allowed() {
    let toml = "[[agent]]\nname = \"notes\"\ncommand = \"/usr/bin/python3\"\nargs = [\"/Users/x/claude-notes/fake_agent.py\", \"--cwd\", \"/Users/x/claude-notes/\"]\nenv = []\n";
    let core = Core::new("acpn", toml);
    let view = core.ok(json!({"op":"acp_agent_status","name":"notes"}))["view"].clone();
    assert!(view["refused"].is_null(), "{view}");
    let grant = core.raw(json!({"op":"acp_agent_grant","name":"notes","hash":view["hash"]}));
    assert!(grant["Ok"].is_object(), "{grant}");
}

#[test]
fn acp_restore_stopped_resumable() {
    for load in [true, false] {
        let toml = if load {
            FAKE.replace("{fake}", "{fake}, \"load\"")
        } else {
            FAKE.into()
        };
        let mut core = Core::new("acpr", &toml);
        let id = started(&core);
        core.prompt(&id, "say:before restart");
        let until = Instant::now() + Duration::from_secs(10);
        while core.session(&id)["attention"]["completion_seq"] != 1 {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        let agent_session = core.session(&id)["agent_session_id"].clone();
        core.stop();
        core.serve();
        let session = core.session(&id);
        assert_eq!(session["pid"], Value::Null);
        if !load {
            assert_eq!(session["state"], "exited", "{session}");
            assert_eq!(session["agent_session_id"], Value::Null);
            continue;
        }
        assert_eq!(session["state"], "resumable", "{session}");
        assert_eq!(session["agent_session_id"], agent_session);
        let resumed = core.start("fake", agent_session.as_str());
        let new = resumed["Ok"]["session"]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{resumed}"))
            .to_string();
        let until = Instant::now() + Duration::from_secs(10);
        while core.logged("session/load").is_empty() {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            core.logged("session/load")[0]["params"]["sessionId"],
            agent_session
        );
        let until = Instant::now() + Duration::from_secs(10);
        while !core.chat(&new).iter().any(|d| d["text"] == "replayed") {
            assert!(Instant::now() < until, "{:?}", core.chat(&new));
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn acp_v2_only_agent_is_refused() {
    let core = Core::new("acpv", &FAKE.replace("{fake}", "{fake}, \"v2\""));
    let id = started(&core);
    let until = Instant::now() + Duration::from_secs(10);
    while core.session(&id)["state"] == "running" {
        assert!(Instant::now() < until, "{}", core.session(&id));
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(core.session(&id)["state"], "failed");
    assert!(core.logged("session/new").is_empty());
}

// Round 2 (review MUSTs and promoted SHOULDs).

/// The agent's answer to each prompt that sends one request: the client's response to it.
fn asker(core: &Core, id: &str) -> impl FnMut(String) -> Value {
    let mut count = core.responses().len();
    move |text: String| {
        core.prompt(id, &text);
        count += 1;
        core.wait_responses(count).last().cloned().unwrap()
    }
}
fn wait_completion(core: &Core, id: &str, seq: u64) {
    let until = Instant::now() + Duration::from_secs(20);
    while core.session(id)["attention"]["completion_seq"].as_u64() < Some(seq) {
        assert!(Instant::now() < until, "{}", core.session(id));
        thread::sleep(Duration::from_millis(10));
    }
}
/// Every chat event the core still holds for `id`, oldest first, and the page's `skipped`.
fn whole_chat(core: &Core, id: &str) -> (Vec<Value>, u64) {
    let (mut events, mut after, mut skipped) = (vec![], 0u64, 0);
    loop {
        let page = core.ok(json!({"op":"chat_page","id":id,"after":after}))["page"].clone();
        skipped = page["skipped"].as_u64().unwrap_or(skipped);
        let got = page["events"].as_array().cloned().unwrap_or_default();
        if got.is_empty() {
            return (events, skipped);
        }
        after = got.last().unwrap()["cursor"].as_u64().unwrap();
        events.extend(got);
    }
}
fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}
fn gone(path: &Path) {
    let until = Instant::now() + Duration::from_secs(10);
    let pid = loop {
        if let Some(pid) = fs::read_to_string(path)
            .ok()
            .and_then(|p| p.trim().parse::<i32>().ok())
        {
            break pid;
        }
        assert!(Instant::now() < until, "no pid in {}", path.display());
        thread::sleep(Duration::from_millis(10));
    };
    let until = Instant::now() + Duration::from_secs(5);
    while alive(pid) {
        if Instant::now() > until {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("process {pid} outlived its group's end");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn acp_feed_bytes_are_capped() {
    let core = Core::new("acpb", FAKE);
    let id = started(&core);
    // 400 events of ~60 KB (24 MB) through one session.
    core.prompt(&id, "flood:400:60000");
    wait_completion(&core, &id, 1);
    let (events, skipped) = whole_chat(&core, &id);
    let bytes: usize = events.iter().map(|e| e["data"].to_string().len()).sum();
    assert!(skipped > 0, "nothing dropped");
    assert!(bytes <= 8 * 1024 * 1024, "{bytes} bytes held");
    assert!(
        events
            .iter()
            .all(|e| e["data"].to_string().len() <= 64 * 1024)
    );
    // The newest are kept: the turn's end is the last event, and cursors run on.
    assert_eq!(events.last().unwrap()["data"]["state"], "completed");
    assert!(events[0]["cursor"].as_u64().unwrap() > skipped);
    // The session still works.
    core.prompt(&id, "say:after the flood");
    wait_completion(&core, &id, 2);
}

#[test]
fn acp_large_tool_output_is_truncated() {
    let core = Core::new("acpt", FAKE);
    let id = started(&core);
    core.prompt(&id, "bigout");
    wait_completion(&core, &id, 1);
    let result = core
        .chat(&id)
        .into_iter()
        .find(|d| d["kind"] == "tool_result")
        .unwrap();
    assert_eq!(result["truncated"], true, "{}", &result.to_string()[..200]);
    assert!(result.to_string().len() <= 64 * 1024);
    assert!(result["output"].as_str().unwrap().starts_with("yyyy"));
}

/// Core threads, from the process table.
fn threads(pid: u32) -> usize {
    let out = Command::new("/bin/ps")
        .args(["-M", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .count()
        .saturating_sub(1)
}

#[test]
fn acp_many_wait_for_exit_requests_use_bounded_threads() {
    let core = Core::new("acpw", FAKE);
    let id = started(&core);
    let pid = core.process.as_ref().unwrap().id();
    let before = threads(pid);
    let answers = core.home.join("waits.json");
    core.prompt(&id, &format!("waits:200:{}", answers.display()));
    let sent = answers.with_extension("json.sent");
    let until = Instant::now() + Duration::from_secs(10);
    while !sent.exists() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(100));
    let during = threads(pid);
    assert!(during <= before + 16, "threads {before} -> {during}");
    wait_completion(&core, &id, 1);
    let answers: Vec<Value> = serde_json::from_str(&fs::read_to_string(&answers).unwrap()).unwrap();
    let exits = answers.iter().filter(|a| *a == "exit").count();
    let refused = answers.iter().filter(|a| **a == -32000).count();
    assert_eq!((exits, refused), (64, 136), "{answers:?}");
}

/// A shell session's own token (it writes it where the test reads it).
fn session_token(core: &Core) -> String {
    let path = core.home.join("session.token");
    let script = format!(
        "printf %s \"$NUNCHIRO_TOKEN\" > {}; exec sleep 60",
        path.display()
    );
    let r = core.raw(
        json!({"op":"start","session":{"kind":"shell","project":core.project,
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

#[test]
fn acp_elicitation_answer_from_session_refused_when_answers_off() {
    let core = Core::new("acpe", FAKE);
    let id = started(&core);
    let token = session_token(&core);
    core.prompt(&id, "elicit");
    let (item, _) = core.next_item(&id, &[]);
    let r = core.raw_as(
        &token,
        json!({"op":"answer","item":item["id"],"answer":{"type":"allow_once"}}),
    );
    assert!(
        r["Err"]
            .as_str()
            .unwrap_or_default()
            .contains("permission_answers_disabled"),
        "{r}"
    );
    assert!(
        core.responses().is_empty(),
        "the agent got an answer: {:?}",
        core.responses()
    );
    // Deny stays a session's to give; the owner may allow.
    let r = core.raw_as(
        &token,
        json!({"op":"answer","item":item["id"],"answer":{"type":"deny"}}),
    );
    assert!(r["Ok"].is_object(), "{r}");
    assert_eq!(core.wait_responses(1)[0]["result"]["action"], "decline");
}

#[test]
fn acp_process_groups_end_after_their_leader() {
    let core = Core::new("acpg", FAKE);
    let id = started(&core);
    // A terminal whose shell exited, leaving a child that ignores SIGHUP: release ends it.
    let left = core.home.join("term.pid");
    core.prompt(&id, &format!("term-orphan:{}", left.display()));
    wait_completion(&core, &id, 1);
    gone(&left);
    // The agent exits leaving a child behind: the session's end takes the child too.
    let orphan = core.home.join("agent.pid");
    core.prompt(&id, &format!("orphan:{}", orphan.display()));
    let until = Instant::now() + Duration::from_secs(10);
    while core.session(&id)["state"] == "running" {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
    gone(&orphan);
}

/// Ticket 1149 round 2 (Codex look): the owner never allows what the card does not show. A command whose publish
/// sits past the card's 4096 characters (`echo <4100 a>; ... npm publish`) used to get a card cut before it, and Allow
/// ran the hidden rest. It is refused instead: no card, an error to the agent, nothing runs.
#[test]
fn t1149_acp_outward_command_too_long_for_its_card_is_refused() {
    let core = Core::new("acpl", FAKE);
    let id = started(&core);
    let ran = core.home.join("published");
    core.prompt(&id, &format!("outward-long:{}", ran.display()));
    let refused = core.wait_responses(1);
    assert!(
        refused[0]["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("too long")),
        "{refused:?}"
    );
    wait_completion(&core, &id, 1);
    assert_eq!(core.session(&id)["pending"], json!([]));
    assert!(!ran.exists());
}

/// Ticket 1149: an ACP agent that asks the client to run an outward command (`terminal/create`) gets it only after the
/// owner's yes on a card. The card names the kind, is never one an "always" covers, and a deny runs nothing.
#[test]
fn t1149_acp_outward_terminal_asks_and_is_never_remembered() {
    let core = Core::new("acpo", FAKE);
    let id = started(&core);
    let ran = core.home.join("published");
    core.prompt(&id, &format!("outward:{}", ran.display()));
    let (item, _) = core.next_item(&id, &[]);
    assert_eq!(item["kind"], "permission", "{item}");
    assert!(
        item["text"].as_str().unwrap().contains("npm publish"),
        "{item}"
    );
    // Round 2: the card shows everything that decides what runs, the variables the agent set too.
    assert!(
        item["text"]
            .as_str()
            .unwrap()
            .contains("NPM_CONFIG_REGISTRY=https://registry.invalid"),
        "{item}"
    );
    assert_eq!(item["outward"], "publish", "{item}");
    assert!(item["allow_always"].is_null(), "{item}");
    assert!(
        !ran.exists(),
        "the command ran before its card was answered"
    );
    assert!(core.responses().is_empty(), "{:?}", core.responses());
    // Never remembered: an "always" is refused and the request stays open.
    let always = core.raw(
        json!({"op":"answer","item":item["id"],"answer":{"type":"allow_always"},"confirmed":true}),
    );
    assert!(always["Err"].is_string(), "{always}");
    assert!(core.responses().is_empty());
    // A deny: the agent gets an error, nothing ran.
    core.answer(&item, "deny");
    let refused = core.wait_responses(1);
    assert!(refused[0]["error"]["message"].is_string(), "{refused:?}");
    wait_completion(&core, &id, 1);
    assert!(!ran.exists());
    // The owner's allow: the terminal is made and the command runs.
    core.prompt(&id, &format!("outward:{}", ran.display()));
    let (again, _) = core.next_item(&id, &[item["id"].as_str().unwrap().to_string()]);
    core.answer(&again, "allow_once");
    let made = core.wait_responses(2);
    assert!(made[1]["result"]["terminalId"].is_string(), "{made:?}");
    wait_until("the allowed command to run", STALL, || {
        (ran.exists().then_some(()), String::new())
    });
    // A command that is not outward asks nothing (as before).
    core.prompt(&id, "term");
    wait_completion(&core, &id, 3);
    assert_eq!(core.session(&id)["pending"], json!([]));
}

/// What a stopped command answers to its agent when it goes back: fixed words, nothing from the command.
const GOES_BACK: &str = "Not run; it is neither a refusal of an act nor a permission for it. To change a file, use the edit or write tool. To read, use the read tool or one short command. Put an outward act alone in its own command, written in full; the user then gets a card for it. Do not try the same act in another form.";

fn error_text(answer: &Value) -> &str {
    answer["error"]["message"].as_str().unwrap_or_default()
}

/// a stopped command that is not one plain command goes back to its agent twice in a turn. The third
/// one is the owner's card with the whole command. Nothing runs before a yes, and the next turn starts again.
#[test]
fn a_stopped_acp_command_goes_back_twice_and_then_asks() {
    let core = Core::new("acpu", FAKE);
    let id = started(&core);
    let ran = core.home.join("ran");
    let script = format!("touch {}; true npm publish", ran.display());
    let params = json!({"command": "/bin/sh", "args": ["-c", script]});
    core.prompt(&id, &format!("terminal:3:{params}"));
    let (item, _) = core.next_item(&id, &[]);
    let back = core.wait_responses(2);
    assert_eq!(back.len(), 2, "{back:?}");
    for answer in &back {
        assert_eq!(error_text(answer), GOES_BACK, "{answer}");
    }
    assert_eq!(item["outward"], "publish", "{item}");
    assert_eq!(item["text"], format!("Allow: /bin/sh -c {script}"));
    assert!(!ran.exists());
    core.answer(&item, "deny");
    wait_completion(&core, &id, 1);
    core.prompt(&id, &format!("terminal:1:{params}"));
    let next = core.wait_responses(4);
    assert_eq!(error_text(&next[3]), GOES_BACK, "{next:?}");
    wait_completion(&core, &id, 2);
    assert_eq!(core.session(&id)["pending"], json!([]));
    assert!(!ran.exists());
}

/// One agent's returns are not another one's.
#[test]
fn each_acp_session_has_its_own_returns() {
    let core = Core::new("acpv", FAKE);
    let (first, second) = (started(&core), started(&core));
    let params = json!({"command": "/bin/sh", "args": ["-c", "true; true npm publish"]});
    for id in [&first, &second] {
        core.prompt(id, &format!("terminal:3:{params}"));
        let (item, _) = core.next_item(id, &[]);
        assert_eq!(item["outward"], "publish", "{item}");
    }
    let back = core.wait_responses(4);
    assert!(back.iter().all(|a| error_text(a) == GOES_BACK), "{back:?}");
}

/// The variables that the agent sets are read with the command, whatever their names and values. A command that is
/// stopped only for them is not plain, and one with harmless variables runs.
#[test]
fn an_acp_command_is_read_with_its_variables() {
    let core = Core::new("acpe", FAKE);
    let id = started(&core);
    let ran = core.home.join("ran");
    let script = format!("echo $V > {}", ran.display());
    let sh = |name: &str, value: &str| json!({"command": "/bin/sh", "args": ["-c", script], "env": [{"name": name, "value": value}]});
    let stopped = [
        sh("V", "npm publish"),
        sh("V", "it's; npm publish"),
        sh("BASH_FUNC_x%%", "() { npm publish; }"),
    ];
    for (n, params) in stopped.iter().enumerate() {
        core.prompt(&id, &format!("terminal:1:{params}"));
        let answers = core.wait_responses(n + 1);
        assert_eq!(error_text(&answers[n]), GOES_BACK, "{params}");
        wait_completion(&core, &id, n as u64 + 1);
    }
    assert!(!ran.exists());
    let env =
        |value: &str| json!({"command": "/usr/bin/true", "env": [{"name": "V", "value": value}]});
    core.prompt(&id, &format!("terminal:1:{}", env("wren")));
    let made = core.wait_responses(4);
    assert!(made[3]["result"]["terminalId"].is_string(), "{made:?}");
    wait_completion(&core, &id, 4);
    core.prompt(&id, &format!("terminal:3:{}", env("npm publish")));
    let (item, _) = core.next_item(&id, &[]);
    assert_eq!(item["outward"], "publish", "{item}");
    assert!(
        item["text"].as_str().unwrap().contains("V=npm publish"),
        "{item}"
    );
    let back = core.wait_responses(6);
    assert_eq!(back.len(), 6, "{back:?}");
    assert!(
        back[4..].iter().all(|a| error_text(a) == GOES_BACK),
        "{back:?}"
    );
}

/// On a Home seat every stopped command is a card at once.
#[test]
fn a_stopped_acp_command_of_a_home_seat_asks_at_once() {
    let core = Core::new("acphs", FAKE);
    core.approve("fake");
    let place = core.home.join("team/home");
    fs::create_dir_all(&place).unwrap();
    let reply = core.raw(
        json!({"op":"start","session":{"kind":"acp","project":place,"args":["fake"],
        "model":null,"effort":null,"resume":null}}),
    );
    let id = reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string();
    let params = json!({"command": "/bin/sh", "args": ["-c", "true; true npm publish"]});
    core.prompt(&id, &format!("terminal:1:{params}"));
    let (item, _) = core.next_item(&id, &[]);
    assert_eq!(item["outward"], "publish", "{item}");
    assert!(core.responses().is_empty(), "{:?}", core.responses());
}

#[test]
fn acp_forged_response_does_not_end_the_turn() {
    let core = Core::new("acpo", FAKE);
    let id = started(&core);
    // The agent holds the turn open until the gate file exists, so no load can end it early.
    let gate = core.home.join("forge.gate");
    core.prompt(&id, &format!("forge:{}", gate.display()));
    // The core logs each forged answer it drops; three of them mean it has handled all three.
    let until = Instant::now() + Duration::from_secs(20);
    while fs::read_to_string(core.home.join("core.log"))
        .unwrap_or_default()
        .matches("ignored a response to no request in flight")
        .count()
        < 3
    {
        assert!(Instant::now() < until, "forged answers never handled");
        thread::sleep(Duration::from_millis(10));
    }
    let session = core.session(&id);
    assert_eq!(session["attention"]["working"], true, "{session}");
    assert_eq!(session["attention"]["completion_seq"], 0);
    fs::write(&gate, "").unwrap();
    wait_completion(&core, &id, 1);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(core.session(&id)["attention"]["completion_seq"], 1);
}

#[test]
fn acp_hostile_agent_input() {
    let core = Core::new("acph", FAKE);
    let id = started(&core);
    core.prompt(&id, "hostile");
    wait_completion(&core, &id, 1);
    let responses = core.wait_responses(2);
    let by = |rid: &str| responses.iter().find(|r| r["id"] == rid).cloned().unwrap();
    assert_eq!(by("h-1")["error"]["code"], -32601);
    assert!(by("h-2")["error"].is_object());
    let session = core.session(&id);
    assert_eq!(session["state"], "running");
    assert!(
        session["pending"].as_array().unwrap().is_empty(),
        "{session}"
    );
    // An ACP start names no account.
    let r = core.raw(
        json!({"op":"start","session":{"kind":"acp","project":core.project,"args":["fake"],
        "model":null,"effort":null,"resume":null,"account":"work"}}),
    );
    assert!(
        r["Err"].as_str().unwrap_or_default().contains("account"),
        "{r}"
    );
    // A 17 MiB line ends the session as failed.
    core.prompt(&id, "longline");
    let until = Instant::now() + Duration::from_secs(20);
    while core.session(&id)["state"] == "running" {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(core.session(&id)["state"], "failed");
}

#[test]
fn acp_fs_refuses_agent_config_and_core_home() {
    // HOME inside the project, holding agent config; the core's home is a second root.
    let core = Core::with_env("acpk", FAKE, |project| {
        vec![("HOME".into(), project.join("u"))]
    });
    let user = core.project.join("u");
    for dir in [".claude", ".codex", "work"] {
        fs::create_dir_all(user.join(dir)).unwrap();
        fs::write(user.join(dir).join("f.txt"), "config").unwrap();
    }
    core.approve("fake");
    // HOME itself is never a root.
    let r = core.raw(
        json!({"op":"start","session":{"kind":"acp","project":user,"args":["fake"],
        "model":null,"effort":null,"resume":null}}),
    );
    assert!(
        r["Err"]
            .as_str()
            .unwrap_or_default()
            .contains("home folder"),
        "{r}"
    );
    let id = core.start("fake", None)["Ok"]["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut ask = asker(&core, &id);
    let u = user.display().to_string();
    let ok = ask(format!("read:{u}/work/f.txt"));
    assert_eq!(ok["result"]["content"], "config", "{ok}");
    for dir in [".claude", ".codex"] {
        let read = ask(format!("read:{u}/{dir}/f.txt"));
        assert!(read["error"].is_object(), "{read}");
        let wrote = ask(format!("write:{u}/{dir}/f.txt"));
        assert!(wrote["error"].is_object(), "{wrote}");
        assert_eq!(
            fs::read_to_string(user.join(dir).join("f.txt")).unwrap(),
            "config"
        );
    }
    // The core's home as the root: its token and files stay out of reach.
    let r = core.raw(
        json!({"op":"start","session":{"kind":"acp","project":core.home,"args":["fake"],
        "model":null,"effort":null,"resume":null}}),
    );
    let id = r["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{r}"))
        .to_string();
    let mut ask = asker(&core, &id);
    let h = core.home.display().to_string();
    for file in ["core.token", "agents.toml", "approvals.json"] {
        let read = ask(format!("read:{h}/{file}"));
        assert!(read["error"].is_object(), "{file}: {read}");
    }
    let wrote = ask(format!("write:{h}/agents.toml"));
    assert!(wrote["error"].is_object(), "{wrote}");
}

/// Round 3: an agent that exits right after a burst (a child keeping its stdout open, so no EOF) still has every event
/// applied, its turn's end included, before the session ends.
#[test]
fn acp_final_turn_end_survives_exit() {
    let core = Core::new("acpx", FAKE);
    let id = started(&core);
    let left = core.home.join("burst.pid");
    core.prompt(&id, &format!("exit-burst:{}", left.display()));
    let until = Instant::now() + Duration::from_secs(20);
    while core.session(&id)["state"] == "running" {
        assert!(Instant::now() < until, "{}", core.session(&id));
        thread::sleep(Duration::from_millis(10));
    }
    let session = core.session(&id);
    assert_eq!(session["state"], "exited", "{session}");
    assert_eq!(
        session["attention"]["completion_seq"], 1,
        "the turn's end was lost: {session}"
    );
    gone(&left);
}

#[test]
fn acp_exit_drain_total_cap() {
    // V2-4b A7: an exited agent whose child keeps sending updates never goes quiet; the drain still ends at 2 s.
    let toml = "[[agent]]\nname = \"fake\"\n{fake}, \"child-writes\"]\nenv = []\n";
    let core = Core::new("acp-drain-cap", toml);
    let id = started(&core);
    let began = Instant::now();
    core.prompt(&id, "go");
    let ended = loop {
        if core.session(&id)["state"] != "running" {
            break began.elapsed();
        }
        assert!(
            began.elapsed() < Duration::from_secs(8),
            "the session never ended: {}",
            core.session(&id)
        );
        thread::sleep(Duration::from_millis(20));
    };
    assert!(ended < Duration::from_secs(3), "ended after {ended:?}");
}

/// Ticket 358: the agent's row as the window reads it.
fn row(core: &Core, name: &str) -> Value {
    core.ok(json!({"op":"acp_agents"}))["acp"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .cloned()
        .unwrap()
}
fn model_of(core: &Core, id: &str, want: &str) {
    wait_until(&format!("model {want}"), STALL, || {
        let model = core.session(id)["model"].clone();
        ((model == want).then_some(()), format!("model {model}"))
    });
}

/// Ticket 358 threats 1 and 2: a pick reaches the agent as `session/set_config_option`, only with a value the agent
/// reported, and the list outlives the core.
#[test]
fn acp_model_choice_sends_set_config_option() {
    let mut core = Core::new("acpm", FAKE);
    let id = started(&core);
    model_of(&core, &id, "fast");
    let models = json!([{"value":"fast","label":"Fast"},{"value":"smart","label":"Smart"}]);
    assert_eq!(row(&core, "fake")["models"], models);

    let pick =
        |model: &str| core.raw(json!({"op":"switch_model","id":id,"model":model,"effort":null}));
    assert_eq!(
        pick("not-listed")["Err"],
        "this agent did not report that model"
    );
    assert!(core.logged("session/set_config_option").is_empty());

    assert!(pick("smart")["Ok"].is_object());
    model_of(&core, &id, "smart");
    let sent = core.logged("session/set_config_option");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["params"]["configId"], "model");
    assert_eq!(sent[0]["params"]["value"], "smart");
    assert!(
        sent[0]["params"]["sessionId"]
            .as_str()
            .unwrap()
            .starts_with("fake-")
    );

    // Picking what it already runs sends nothing; a turn in flight queues the switch without sending an RPC mid-turn.
    assert!(pick("smart")["Ok"].is_object());
    assert_eq!(core.logged("session/set_config_option").len(), 1);
    core.prompt(&id, "cancel-me");
    let queued = pick("fast");
    assert!(queued["Ok"].is_object(), "{queued}");
    assert_eq!(core.logged("session/set_config_option").len(), 1);

    core.stop();
    core.serve();
    assert_eq!(row(&core, "fake")["models"], models);
}

/// Ticket 358: the agent's refusal leaves the model as it was and says so in the chat.
#[test]
fn acp_model_refused_by_the_agent_is_said_in_the_chat() {
    let core = Core::new(
        "acpr",
        "[[agent]]\nname = \"fake\"\n{fake}, \"set-fails\"]\nenv = []\n",
    );
    let id = started(&core);
    model_of(&core, &id, "fast");
    core.ok(json!({"op":"switch_model","id":id,"model":"smart","effort":null}));
    let said = wait_until("the refusal in the chat", STALL, || {
        let chat = core.chat(&id);
        let found = chat
            .iter()
            .find(|d| d["text"] == "Model change failed: model unavailable")
            .cloned();
        (found, format!("chat {}", chat.len()))
    });
    assert_eq!(said["role"], "assistant");
    assert_eq!(core.session(&id)["model"], "fast");
}

/// Ticket 358: an agent that reports no model option has no list, and nothing can be sent to it.
#[test]
fn acp_agent_reporting_no_models_has_none_to_pick() {
    let core = Core::new(
        "acpn",
        "[[agent]]\nname = \"fake\"\n{fake}, \"nomodels\"]\nenv = []\n",
    );
    let id = started(&core);
    wait_until("the session ready", STALL, || {
        let effort = core.session(&id)["effort"].clone();
        ((effort == "high").then_some(()), format!("effort {effort}"))
    });
    assert_eq!(row(&core, "fake")["models"], json!([]));
    let reply = core.raw(json!({"op":"switch_model","id":id,"model":"fast","effort":null}));
    assert_eq!(reply["Err"], "this agent reports no models");
    assert!(core.logged("session/set_config_option").is_empty());
}

/// Ticket 358, whole bundle: a session calling the socket directly is refused every op the eight lanes added.
#[test]
fn bundle_358_ops_are_refused_to_a_session() {
    let core = Core::new("acpo", FAKE);
    let token = session_token(&core);
    for request in [
        json!({"op":"account_rename","agent":"claude","id":"a","label":"b"}),
        json!({"op":"agent_update_start","tool":"claude"}),
        json!({"op":"agent_update_cancel","tool":"claude"}),
        json!({"op":"agent_update_state"}),
        json!({"op":"acp_agent_sign_in","name":"fake","method":"m"}),
        json!({"op":"acp_agent_sign_in_state","attempt":"x"}),
        json!({"op":"acp_agent_sign_in_cancel","attempt":"x"}),
        json!({"op":"acp_agent_sign_out","name":"fake"}),
        json!({"op":"agent_command_status","agent":"claude"}),
        json!({"op":"agent_command_check","agent":"claude","path":"/bin/echo"}),
        json!({"op":"agent_command_grant","agent":"claude","hash":"00"}),
        json!({"op":"agent_command_reset","agent":"claude"}),
        json!({"op":"switch_model","id":"x","model":"fast","effort":null}),
    ] {
        let reply = core.raw_as(&token, request.clone());
        assert_eq!(
            reply["Err"], "operation not granted",
            "{request} -> {reply}"
        );
    }
}

/// The window's composer types into an ACP session as into any other: `send_text` with `composer`, then one Enter
/// `send_keys`. An ACP agent has no terminal, so the words go as one prompt through the ACP send path and the Enter
/// after them is taken as sent. A plain `send_text` (no composer) and a second Enter keep today's refusal.
#[test]
fn acp_composer_text_is_one_prompt_and_its_enter_is_taken() {
    let core = Core::new("acpcomp", FAKE);
    let id = started(&core);
    let text = "Design it with me first, every settings page";
    let sent = core.raw(json!({"op":"send_text","id":id,"text":text,"seen":[],"composer":true}));
    assert!(sent["Ok"].is_object(), "the composer's words: {sent}");
    let enter =
        core.raw(json!({"op":"send_keys","id":id,"keys":["enter"],"seen":[],"composer":true}));
    assert!(enter["Ok"].is_object(), "its Enter: {enter}");
    let prompts = wait_until("the composer's prompt", STALL, || {
        let got: Vec<String> = core
            .logged("session/prompt")
            .iter()
            .map(|m| {
                m["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect();
        let mark = got.len().to_string();
        ((!got.is_empty()).then_some(got), mark)
    });
    assert_eq!(prompts, [text], "one prompt, the words as typed");
    // Plain `send_text` on a live ACP agent sends one prompt (UX-MID-01 §5.6); a lone composer Enter is still refused.
    let plain = core.raw(json!({"op":"send_text","id":id,"text":"x"}));
    assert_eq!(plain["Ok"]["type"], "delivery", "{plain}");
    let after_plain_enter = core.raw(json!({"op":"send_keys","id":id,"keys":["enter"]}));
    assert!(after_plain_enter["Ok"].is_object(), "{after_plain_enter}");
    let lone =
        core.raw(json!({"op":"send_keys","id":id,"keys":["enter"],"seen":[],"composer":true}));
    assert!(lone["Err"].is_string(), "{lone}");
    let prompts2 = wait_until("second plain send_text prompt", STALL, || {
        let n = core.logged("session/prompt").len();
        ((n >= 2).then_some(n), n.to_string())
    });
    thread::sleep(Duration::from_millis(300));
    assert_eq!(prompts2, 2, "plain send_text + enter sent one prompt");
    assert_eq!(
        core.logged("session/prompt").len(),
        2,
        "nothing more reached the agent"
    );
}

/// Phase 3: the owner's start with the default model and level.
fn start_with(core: &Core, token: Option<&str>, model: &str, effort: &str) -> Value {
    let request = json!({"op":"start","session":{"kind":"acp","project":core.project,"args":["fake"],
        "model":model,"effort":effort,"resume":null}});
    match token {
        Some(t) => core.raw_as(t, request),
        None => core.raw(request),
    }
}

#[test]
fn an_owner_acp_start_applies_its_model_and_level_once_listed() {
    let core = Core::new("acpd1", FAKE);
    core.approve("fake");
    let reply = start_with(&core, None, "smart", "low");
    let id = reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string();
    model_of(&core, &id, "smart");
    wait_until("the level low", STALL, || {
        let effort = core.session(&id)["effort"].clone();
        ((effort == "low").then_some(()), format!("effort {effort}"))
    });
    let sent: Vec<String> = core
        .logged("session/set_config_option")
        .iter()
        .map(|m| m["params"]["value"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(sent, ["smart", "low"]);
}

#[test]
fn an_owner_acp_start_with_an_unlisted_model_says_so_and_keeps_the_agents_own() {
    let core = Core::new("acpd2", FAKE);
    core.approve("fake");
    let reply = start_with(&core, None, "not-listed", "high");
    let id = reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string();
    wait_until("the refusal in the chat", STALL, || {
        let chat = core.chat(&id);
        let found = chat
            .iter()
            .find(|d| {
                d["text"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("The model not-listed was not set"))
            })
            .cloned();
        (found, format!("chat {}", chat.len()))
    });
    assert_eq!(core.session(&id)["model"], "fast");
    assert!(core.logged("session/set_config_option").is_empty());
}

/// An agent caller's start sets the model, then the level, the way the owner's does.
#[test]
fn an_agent_callers_acp_start_applies_its_model_and_level_once_listed() {
    let core = Core::new("acpd3", FAKE);
    core.approve("fake");
    let token = session_token(&core);
    let reply = start_with(&core, Some(&token), "smart", "low");
    let id = reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string();
    model_of(&core, &id, "smart");
    wait_until("the level low", STALL, || {
        let effort = core.session(&id)["effort"].clone();
        ((effort == "low").then_some(()), format!("effort {effort}"))
    });
    let sent: Vec<String> = core
        .logged("session/set_config_option")
        .iter()
        .map(|m| m["params"]["value"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(sent, ["smart", "low"]);
}

/// An agent caller's unlisted model still starts the seat and says so in the chat.
#[test]
fn an_agent_callers_acp_start_with_an_unlisted_model_says_so() {
    let core = Core::new("acpd4", FAKE);
    core.approve("fake");
    let token = session_token(&core);
    let reply = start_with(&core, Some(&token), "not-listed", "high");
    let id = reply["Ok"]["session"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("start: {reply}"))
        .to_string();
    wait_until("the refusal in the chat", STALL, || {
        let chat = core.chat(&id);
        let found = chat
            .iter()
            .find(|d| {
                d["text"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("The model not-listed was not set"))
            })
            .cloned();
        (found, format!("chat {}", chat.len()))
    });
    assert_eq!(core.session(&id)["model"], "fast");
    assert!(core.logged("session/set_config_option").is_empty());
}

/// `agent read` of `id` as the session that holds `token` (the owner when `None`): the reply's text, or its error.
fn agent_read(
    core: &Core,
    token: Option<&str>,
    id: &str,
    source: &str,
    lines: u64,
) -> Result<String, String> {
    let request = json!({"op":"agent_read","id":id,"source":source,"lines":lines});
    let reply = match token {
        Some(token) => core.raw_as(token, request),
        None => core.raw(request),
    };
    match reply["Ok"]["text"].as_str() {
        Some(text) => Ok(text.to_string()),
        None => Err(reply["Err"]
            .as_str()
            .unwrap_or(&reply.to_string())
            .to_string()),
    }
}
/// An ACP seat that answered `replies` in turn (`say:` prompts), each turn ended.
fn replied(core: &Core, replies: &[&str]) -> String {
    let id = started(core);
    for (n, reply) in replies.iter().enumerate() {
        core.prompt(&id, &format!("say:{reply}"));
        wait_completion(core, &id, n as u64 + 1);
    }
    id
}

#[test]
fn acp_agent_read_screen_returns_last_assistant_reply() {
    let core = Core::new("acpr1", FAKE);
    let id = replied(&core, &["first reply", "last reply"]);
    // An ACP seat has no terminal: its screen is its chat, newest last, then the turn state.
    let screen = agent_read(&core, None, &id, "screen", 2);
    assert_eq!(screen.as_deref(), Ok("assistant: last reply\nturn: idle"));
    let whole = agent_read(&core, None, &id, "screen", 50).unwrap();
    assert!(
        whole.contains("user: say:first reply\nassistant: first reply\n"),
        "{whole}"
    );
}

#[test]
fn acp_agent_read_screen_replaces_control_characters() {
    let core = Core::new("acpr9", FAKE);
    // The agent's reply holds a colour, a clipboard write (OSC 52, ended by BEL), a C1 CSI that clears the screen, a
    // carriage return and DEL: a terminal that prints the read must get none of them.
    let id = started(&core);
    core.prompt(&id, "say-control");
    wait_completion(&core, &id, 1);
    let screen = agent_read(&core, None, &id, "screen", 50).unwrap();
    let control = |c: char| c.is_control() && c != '\n' && c != '\t';
    assert!(!screen.chars().any(control), "{screen:?}");
    // Each control character is shown as U+FFFD; the rest of the text stays.
    assert!(
        screen.contains(
            "assistant: red\u{fffd}[31mX\u{fffd}]52;c;aGk=\u{fffd} \u{fffd}2J\u{fffd}fake\u{fffd}\tend"
        ),
        "{screen:?}"
    );
}

#[test]
fn acp_agent_read_transcript_returns_feed_events_bounded_by_lines() {
    let core = Core::new("acpr2", FAKE);
    let id = replied(&core, &["one", "two", "three"]);
    let (events, _) = whole_chat(&core, &id);
    let text = agent_read(&core, None, &id, "transcript", 3).unwrap();
    let rows: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows, events[events.len() - 3..], "{text}");
}

#[test]
fn acp_agent_read_after_agent_exit_says_chat_not_kept() {
    let core = Core::new("acpr3", FAKE);
    let id = replied(&core, &["before the end"]);
    let left = core.home.join("orphan.pid");
    core.prompt(&id, &format!("orphan:{}", left.display()));
    wait_until("the agent's end", STALL, || {
        let state = core.session(&id)["state"].clone();
        ((state != "running").then_some(()), state.to_string())
    });
    gone(&left);
    for source in ["screen", "transcript"] {
        assert_eq!(
            agent_read(&core, None, &id, source, 10),
            Err("ACP chat is not kept after the agent ended".into()),
            "{source}"
        );
    }
}

#[test]
fn acp_agent_read_marks_reader_when_acp_seat_is_outside_marked() {
    use nunchiro_core::team::{Source, mark_outside, outside};
    let core = Core::new("acpr4", FAKE);
    let id = replied(&core, &["from the mail"]);
    mark_outside(&core.home, &id, Source::Mail).unwrap();
    let mut readers: Vec<String> = vec![];
    for source in ["screen", "transcript"] {
        // A fresh reader for each source, so the mark comes from this read alone.
        let _ = fs::remove_file(core.home.join("session.token"));
        let token = session_token(&core);
        let reader = core.ok(json!({"op":"snapshot"}))["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["kind"] == "shell")
            .map(|s| s["id"].as_str().unwrap().to_string())
            .find(|s| !readers.contains(s))
            .unwrap();
        let reader_ids = std::slice::from_ref(&reader);
        assert_eq!(outside(&core.home, reader_ids), None, "{source}");
        let text = agent_read(&core, Some(&token), &id, source, 50).unwrap();
        assert!(text.contains("from the mail"), "{source}: {text}");
        // As for a terminal seat: reading a marked seat marks the reader with the same source.
        assert_eq!(
            outside(&core.home, reader_ids),
            Some(Source::Mail),
            "{source}"
        );
        readers.push(reader);
    }
}

#[test]
fn acp_agent_read_outside_token_project_refused_like_pty() {
    let core = Core::new("acpr5", FAKE);
    let id = replied(&core, &["not yours"]);
    let pty = core.ok(
        json!({"op":"start","session":{"kind":"shell","project":core.project,
        "args":["/bin/cat"],"model":null,"effort":null,"resume":null}}),
    )["session"]["id"]
        .clone();
    let elsewhere = core.home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let made = core.ok(json!({"op":"token_create","scope":"read","project":elsewhere}));
    let token = made["secret"].as_str().unwrap();
    for source in ["screen", "transcript"] {
        let terminal = agent_read(&core, Some(token), pty.as_str().unwrap(), source, 10);
        assert_eq!(
            terminal,
            Err("outside the token's project".into()),
            "{source}"
        );
        assert_eq!(
            agent_read(&core, Some(token), &id, source, 10),
            terminal,
            "{source}"
        );
    }
}

#[test]
fn acp_agent_read_lines_out_of_range_refused() {
    let core = Core::new("acpr6", FAKE);
    let id = replied(&core, &["hi"]);
    for source in ["screen", "transcript"] {
        for lines in [0, 10001] {
            assert_eq!(
                agent_read(&core, None, &id, source, lines),
                Err("lines must be 1..10000".into()),
                "{source} {lines}"
            );
        }
    }
}

#[test]
fn acp_agent_read_reply_capped_at_max_bytes() {
    let core = Core::new("acpr7", FAKE);
    let id = started(&core);
    // 40 events of ~60 KB: about 2.4 MB of chat, more than one read gives.
    core.prompt(&id, "flood:40:60000");
    wait_completion(&core, &id, 1);
    let (events, _) = whole_chat(&core, &id);
    let text = agent_read(&core, None, &id, "transcript", 10000).unwrap();
    assert!(text.len() <= 1024 * 1024, "{} bytes", text.len());
    let rows: Vec<Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(
        rows.len() > 1 && rows.len() < events.len(),
        "{} of {}",
        rows.len(),
        events.len()
    );
    // The newest are the ones kept.
    assert_eq!(rows[..], events[events.len() - rows.len()..]);
}

fn ws_ok(core: &Core, req_body: Value) -> Value {
    use tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};
    let info = core.ok(json!({"op": "window_auth"}));
    let port = info["port"].as_u64().unwrap() as u16;
    let token = info["token"].as_str().unwrap();
    let mut req = format!("ws://127.0.0.1:{port}/ws")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static("tauri://localhost"));
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&format!("nunchiro.v1, nunchiro.token.{token}")).unwrap(),
    );
    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut ws = tungstenite::client(req, stream).unwrap().0;
    ws.send(Message::Text(
        json!({"id": 7, "request": req_body}).to_string().into(),
    ))
    .unwrap();
    loop {
        if let Message::Text(t) = ws.read().unwrap() {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["id"] == 7 {
                return v["response"]["Ok"].clone();
            }
        }
    }
}

#[test]
fn acp_usage_update_sets_context_use() {
    let core = Core::new("acpu1", FAKE);
    let id = started(&core);
    // Graceful fallback before any usage_update is emitted: no guessed context %.
    let before = ws_ok(&core, json!({"op": "session_context", "id": id}));
    assert_eq!(
        before["type"], "unknown",
        "expected unknown before usage_update: {before}"
    );

    core.prompt(&id, "usage:45000:200000");
    wait_completion(&core, &id, 1);

    let got = ws_ok(&core, json!({"op": "session_context", "id": id}));
    assert_eq!(got["type"], "session_context", "{got}");
    assert_eq!(got["used"], 45000, "{got}");
    assert_eq!(got["window"], 200000, "{got}");
}

#[test]
fn context_drop_on_compaction_adds_no_tokens() {
    let core = Core::new("acpu2", FAKE);
    // Seed a real non-empty Claude transcript so the ledger starts > 0 (proving before == after, not 0 == 0).
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let days = now_secs.div_euclid(86_400);
    let rem = now_secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + i64::from(mo <= 2);
    let ts = format!(
        "{yr:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    );
    let proj_dir = core.home.join("claude-home/projects/p");
    fs::create_dir_all(&proj_dir).unwrap();
    fs::write(
        proj_dir.join("seed.jsonl"),
        format!(
            "{}\n",
            json!({
                "type": "assistant",
                "timestamp": ts,
                "cwd": core.project,
                "sessionId": "seed-s1",
                "message": {
                    "id": "seed-m1",
                    "model": "claude-sonnet-4-20250514",
                    "usage": {"input_tokens": 50_000, "output_tokens": 10_000}
                }
            })
        ),
    )
    .unwrap();

    let before = ws_ok(&core, json!({"op": "usage_detail", "days": 90}));
    let before_tokens = before["detail"]["total"]["tokens"].as_u64().unwrap();
    let before_cost = before["detail"]["total"]["cost_micro"].as_u64().unwrap();
    assert_eq!(before_tokens, 60_000, "seeded ledger tokens: {before}");
    assert!(before_cost > 0, "seeded ledger cost must be > 0: {before}");

    let id = started(&core);

    core.prompt(&id, "usage-cost:160000:200000:1.25");
    wait_completion(&core, &id, 1);
    let high = ws_ok(&core, json!({"op": "session_context", "id": id}));
    assert_eq!(high["type"], "session_context", "{high}");
    assert_eq!(high["used"], 160000, "{high}");

    // Compaction drops context occupancy: ContextUse updates downward, never summed into 90d ledger.
    core.prompt(&id, "usage:32000:200000");
    wait_completion(&core, &id, 2);
    let low = ws_ok(&core, json!({"op": "session_context", "id": id}));
    assert_eq!(low["type"], "session_context", "{low}");
    assert_eq!(low["used"], 32000, "{low}");
    assert_eq!(low["window"], 200000, "{low}");

    let after = ws_ok(&core, json!({"op": "usage_detail", "days": 90}));
    assert_eq!(
        after["detail"]["total"]["tokens"].as_u64().unwrap(),
        before_tokens,
        "ACP usage_update must never sum into 90d ledger: {after}"
    );
    assert_eq!(
        after["detail"]["total"]["cost_micro"].as_u64().unwrap(),
        before_cost,
        "ACP usage_update cost must never sum into 90d ledger: {after}"
    );
}

#[test]
fn acp_prompt_usage_appends_to_ledger_and_aggregates_in_usage_detail() {
    const AGY_FAKE: &str = "[[agent]]\nname = \"antigravity\"\n{fake}, \"load\"]\n";
    let core = Core::new("acpledg", AGY_FAKE);
    core.approve("antigravity");
    let start = core.start("antigravity", None);
    let id = start["Ok"]["session"]["id"].as_str().unwrap().to_string();
    wait_until("antigravity session ready", STALL, || {
        let s = core.session(&id);
        (s["model"].is_string().then_some(()), s.to_string())
    });

    // 1. Direct per-turn usage on session/prompt result.
    core.prompt(&id, "prompt-usage:gemini-2.5-pro:10000:2000:4000:500");
    wait_completion(&core, &id, 1);

    // 2. Monotonic cumulative totals on session/prompt result: first establishes baseline & adds delta,
    //    second adds only the delta, third drops (compaction/reset) and adds 0!
    core.prompt(&id, "prompt-cum-usage:gemini-2.5-pro:1000:500:0:0");
    wait_completion(&core, &id, 2);
    core.prompt(&id, "prompt-cum-usage:gemini-2.5-pro:3000:1500:1000:0");
    wait_completion(&core, &id, 3);
    core.prompt(&id, "prompt-cum-usage:gemini-2.5-pro:500:100:0:0");
    wait_completion(&core, &id, 4);

    // Verify ledger file exists with 0600 permissions under <home>/usage/acp.jsonl.
    let ledger = core.home.join("usage/acp.jsonl");
    let meta = fs::symlink_metadata(&ledger).expect("usage/acp.jsonl written");
    assert!(meta.file_type().is_file());
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    // Expected totals:
    // Turn 1: in=10000, out=2000, cache_read=4000, thinking=500 -> 16500 tokens
    // Turn 2 (cum): in=1000, out=500 -> 1500 tokens
    // Turn 3 (cum delta): in=2000, out=1000, cache_read=1000 -> 4000 tokens
    // Turn 4 (cum drop): 0 tokens
    // Total = 22000 tokens; parts = [13000, 4000, 0, 5000]
    for days in [1u32, 7, 30, 90] {
        let got = ws_ok(&core, json!({"op": "usage_detail", "days": days}));
        let detail = &got["detail"];
        assert_eq!(
            detail["total"]["tokens"].as_u64(),
            Some(22_000),
            "days={days}: {got}"
        );
        assert!(
            detail["total"]["cost_micro"].as_u64().unwrap_or(0) > 0,
            "days={days}: {got}"
        );
        let agy_sum: u64 = detail["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["antigravity"]["tokens"].as_u64().unwrap_or(0))
            .sum();
        assert_eq!(
            agy_sum, 22_000,
            "series antigravity split days={days}: {got}"
        );
        let agy_agent = detail["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["key"] == "antigravity")
            .expect("antigravity in agents");
        assert_eq!(agy_agent["tokens"].as_u64(), Some(22_000));
        assert_eq!(agy_agent["sessions"].as_u64(), Some(1));
        assert!(
            detail["models"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["key"] == "gemini-2.5-pro" && m["tokens"].as_u64() == Some(22_000)),
            "gemini-2.5-pro in models: {got}"
        );
        let folder = detail["folders"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["by_provider"]["antigravity"]["tokens"].as_u64() == Some(22_000));
        assert!(
            folder.is_some(),
            "antigravity in folders by_provider: {got}"
        );
    }

    // Scope "Nunchiro only" using this session's agent_session_id matches the same 22000 tokens!
    let agent_sid = core.session(&id)["agent_session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let scoped = ws_ok(
        &core,
        json!({"op": "usage_detail", "days": 30, "sessions": [agent_sid]}),
    );
    assert_eq!(
        scoped["detail"]["total"]["tokens"].as_u64(),
        Some(22_000),
        "{scoped}"
    );
    // Unrelated session filter excludes it.
    let empty = ws_ok(
        &core,
        json!({"op": "usage_detail", "days": 30, "sessions": ["other-session"]}),
    );
    assert_eq!(
        empty["detail"]["total"]["tokens"].as_u64(),
        Some(0),
        "{empty}"
    );
}

#[test]
fn acp_provider_classification_uses_antigravity_and_namespaces_others() {
    use std::os::unix::fs::PermissionsExt;
    let fake_script = format!(
        "{}/tests/fixtures/acp/fake_agent.py",
        env!("CARGO_MANIFEST_DIR")
    );
    let wrapper_dir = std::env::temp_dir().join(format!("ns-agy-alias-{}", std::process::id()));
    let _ = fs::remove_dir_all(&wrapper_dir);
    fs::create_dir_all(&wrapper_dir).unwrap();
    let agy_wrapper = wrapper_dir.join("agy");
    fs::write(
        &agy_wrapper,
        format!("#!/bin/sh\nexec python3 \"{fake_script}\" \"$@\"\n"),
    )
    .unwrap();
    fs::set_permissions(&agy_wrapper, fs::Permissions::from_mode(0o700)).unwrap();

    let toml = format!(
        concat!(
            "[[agent]]\nname = \"my-agy\"\ncommand = \"{agy}\"\nargs = [\"load\"]\n\n",
            "[[agent]]\nname = \"codex\"\n{{fake}}, \"load\"]\n\n",
            "[[agent]]\nname = \"goose\"\n{{fake}}, \"load\"]\n"
        ),
        agy = agy_wrapper.display()
    );
    let core = Core::new("acpprov", &toml);
    for name in ["my-agy", "codex", "goose"] {
        core.approve(name);
    }

    let run_one = |name: &str, prompt: &str| {
        let start = core.start(name, None);
        let id = start["Ok"]["session"]["id"].as_str().unwrap().to_string();
        wait_until(&format!("{name} ready"), STALL, || {
            let s = core.session(&id);
            (s["model"].is_string().then_some(()), s.to_string())
        });
        core.prompt(&id, prompt);
        wait_completion(&core, &id, 1);
    };

    // (a) Antigravity under custom name "my-agy" -> counted as "antigravity" (2500 tokens).
    run_one("my-agy", "prompt-usage:gemini-2.5-pro:2000:500:0:0");
    // (b) Non-Antigravity ACP agent named "codex" -> must NOT pollute Codex split.
    run_one("codex", "prompt-usage:gpt-5:4000:1000:0:0");
    // (c) Non-Antigravity ACP agent named "goose" -> must NOT drift total vs splits.
    run_one("goose", "prompt-usage:goose-1:3000:500:0:0");

    let ledger = fs::read_to_string(core.home.join("usage/acp.jsonl")).unwrap();
    assert!(
        ledger.contains(r#""provider":"antigravity""#),
        "my-agy must record canonical antigravity provider: {ledger}"
    );
    assert!(
        ledger.contains(r#""provider":"acp:codex""#),
        "non-Antigravity codex ACP agent must be namespaced: {ledger}"
    );
    assert!(
        ledger.contains(r#""provider":"acp:goose""#),
        "non-Antigravity goose ACP agent must be namespaced: {ledger}"
    );

    let got = ws_ok(&core, json!({"op": "usage_detail", "days": 7}));
    let detail = &got["detail"];
    let series = detail["series"].as_array().unwrap();
    let sum_claude: u64 = series
        .iter()
        .map(|b| b["claude"]["tokens"].as_u64().unwrap_or(0))
        .sum();
    let sum_codex: u64 = series
        .iter()
        .map(|b| b["codex"]["tokens"].as_u64().unwrap_or(0))
        .sum();
    let sum_agy: u64 = series
        .iter()
        .map(|b| b["antigravity"]["tokens"].as_u64().unwrap_or(0))
        .sum();
    assert_eq!(sum_claude, 0, "{got}");
    assert_eq!(
        sum_codex, 0,
        "ACP codex must not pollute Codex split: {got}"
    );
    assert_eq!(sum_agy, 2500, "my-agy must count as antigravity: {got}");
    assert_eq!(
        detail["total"]["tokens"].as_u64(),
        Some(sum_claude + sum_codex + sum_agy),
        "total.tokens must equal sum of provider splits: {got}"
    );
    let _ = fs::remove_dir_all(&wrapper_dir);
}
