//! Which conversation a Codex session is in: its own, never one that another session in the same folder had.
//! The fake Codex does what the real one does with its files: it reads the folder's older conversations at its start,
//! and writes its own file only at its first turn.
#[path = "fixtures/home.rs"]
mod home;
use home::{ServeGuard, spawn_serve, wait_for, wait_until};
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// Reads its orders from `say-<session>` in the core's home, one per line:
/// `turn <id> <text>` a finished turn, `busy <id>` a turn that runs, both in conversation <id>, whose file it makes when
/// it is not there; `append <id>` opens an older conversation's file to write in it.
const CODEX: &str = r#"#!/usr/bin/env python3
import glob, json, os, re, subprocess, sys, time
if '--version' in sys.argv:
    print('codex-cli 0.161.0')
    raise SystemExit
args, cwd, core = sys.argv[1:], os.getcwd(), os.environ['NUNCHIRO_HOME']
day = os.path.join(os.environ['CODEX_HOME'], 'sessions/2026/12/23')
os.makedirs(day, exist_ok=True)
older = [open(p) for p in glob.glob(day + '/*.jsonl')]
hooks = {}
for arg in args:
    m = re.match(r'hooks\.(\w+)=.*?command=("(?:[^"\\]|\\.)*")', arg)
    if m: hooks[m.group(1)] = json.loads(m.group(2))
path = lambda i: os.path.join(day, 'rollout-2026-12-23T10-00-00-%s.jsonl' % i)
now, own = None, None
def start(i, source):
    global now, own
    if now == i: return
    if own: own.close()
    if 'SessionStart' in hooks:
        said = {'hook_event_name': 'SessionStart', 'session_id': i, 'source': source, 'cwd': cwd, 'transcript_path': path(i)}
        subprocess.run(hooks['SessionStart'], shell=True, input=json.dumps(said).encode())
        time.sleep(0.6)
    fresh = not os.path.exists(path(i))
    now, own = i, open(path(i), 'a')
    if fresh: put('session_meta', {'id': i, 'cwd': cwd, 'source': 'cli'})
def put(kind, payload):
    own.write(json.dumps({'timestamp': time.strftime('%Y-%m-%dT%H:%M:%S.000Z', time.gmtime()), 'type': kind, 'payload': payload}) + '\n')
    own.flush()
if 'resume' in args: start(args[args.index('resume') + 1], 'resume')
print('READY', flush=True)
orders, done = os.path.join(core, 'say-' + os.environ['NUNCHIRO_SESSION']), 0
while True:
    lines = open(orders).read().splitlines() if os.path.exists(orders) else []
    for line in lines[done:]:
        verb, i, *text = line.split(' ', 2)
        if verb == 'append':
            own = open(path(i), 'a')
            continue
        start(i, 'clear' if now else 'startup')
        put('event_msg', {'type': 'task_started', 'turn_id': i})
        if verb == 'turn':
            put('response_item', {'type': 'message', 'role': 'assistant', 'content': [{'type': 'output_text', 'text': text[0]}]})
            put('event_msg', {'type': 'task_complete', 'turn_id': i, 'last_agent_message': text[0]})
    done = len(lines)
    time.sleep(0.02)
"#;
const A: &str = "00000000-0000-4000-8000-00000000000a";
const B: &str = "00000000-0000-4000-8000-00000000000b";
const C: &str = "00000000-0000-4000-8000-00000000000c";
const LONG: Duration = Duration::from_secs(20);

struct Core {
    guard: ServeGuard,
    home: PathBuf,
    path: String,
}
impl Core {
    fn new(hooks: bool) -> Self {
        let home = home::short("cconv");
        fs::write(
            home.join("settings.json"),
            json!({ "disable_hook_injection": !hooks }).to_string(),
        )
        .unwrap();
        let bin = home.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("codex"), home::codex_fake(CODEX)).unwrap();
        fs::set_permissions(bin.join("codex"), fs::Permissions::from_mode(0o700)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        Self {
            guard: Self::serve(&home, &path),
            home,
            path,
        }
    }
    fn serve(home: &Path, path: &str) -> ServeGuard {
        let codex = home.join("codex-home");
        spawn_serve(
            home,
            &[("PATH", path), ("CODEX_HOME", codex.to_str().unwrap())],
        )
    }
    fn start(&self, resume: Option<&str>) -> String {
        let work = self.home.join("work");
        fs::create_dir_all(&work).unwrap();
        let reply = call(
            &self.home,
            Request::Session(SessionReq::Start {
                receipt: None,
                env: Default::default(),
                folder: None,
                session: StartSession {
                    account: None,
                    kind: AgentKind::Codex,
                    project: work.canonicalize().unwrap(),
                    worktree: false,
                    label: "reviewer".into(),
                    args: vec![],
                    model: None,
                    effort: None,
                    resume: resume.map(Into::into),
                    permission_mode: None,
                },
            }),
        );
        match reply.unwrap() {
            Reply::Started { session, .. } => session.id,
            r => panic!("wrong reply {r:?}"),
        }
    }
    fn say(&self, session: &str, order: &str) {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.home.join(format!("say-{session}")))
            .unwrap();
        writeln!(file, "{order}").unwrap();
    }
    fn row(&self, session: &str) -> Value {
        let Reply::Snapshot { sessions, .. } =
            call(&self.home, Request::Session(SessionReq::Snapshot)).unwrap()
        else {
            panic!("wrong reply")
        };
        let row = sessions.into_iter().find(|s| s.id == session).unwrap();
        serde_json::to_value(row).unwrap()
    }
    fn page(&self, session: &str) -> String {
        let page = call(
            &self.home,
            Request::Chat(ChatReq::ChatPage {
                id: session.into(),
                before: None,
                after: None,
                generation: None,
            }),
        );
        serde_json::to_string(&page.unwrap()).unwrap()
    }
    fn wait_in(&self, session: &str, conversation: &str) {
        wait_until("the session's conversation", LONG, || {
            let id = self.row(session)["agent_session_id"].clone();
            (id == conversation).then_some(()).ok_or(id)
        });
    }
    fn wait_says(&self, session: &str, text: &str) {
        wait_for(text, LONG, || self.page(session).contains(text));
    }
    /// Through many looks of the identity watch (one each 200 ms at first): the session's conversation is not known, and
    /// it shows neither a text nor a finished turn.
    fn stays_unknown(&self, session: &str) {
        for _ in 0..20 {
            let row = self.row(session);
            assert_eq!(row["agent_session_id"], Value::Null, "{row}");
            assert_eq!(row["completion_seq"], 0, "{row}");
            let page = self.page(session);
            assert!(!page.contains("ANSWER"), "{page}");
            assert!(page.contains("has not reported its session id"), "{page}");
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn close(&self, session: &str) {
        let id = session.to_string();
        call(&self.home, Request::Session(SessionReq::Close { id })).unwrap();
    }
    /// A first session that did its work in conversation A and was closed.
    fn first_is_closed(&self) {
        let first = self.start(None);
        self.say(&first, &format!("turn {A} ANSWER-A"));
        self.wait_in(&first, A);
        self.wait_says(&first, "ANSWER-A");
        self.close(&first);
    }
    fn is_only_in(&self, session: &str, conversation: &str, text: &str) {
        self.wait_in(session, conversation);
        self.wait_says(session, text);
        for other in ["ANSWER-A", "ANSWER-B", "ANSWER-C"] {
            assert!(other == text || !self.page(session).contains(other));
        }
    }
}

fn after_a_closed_one(hooks: bool) {
    let core = Core::new(hooks);
    core.first_is_closed();
    let second = core.start(None);
    core.stays_unknown(&second);
    core.say(&second, &format!("busy {B}"));
    core.wait_in(&second, B);
    wait_until("the second works", LONG, || {
        let row = core.row(&second);
        (row["attention"]["working"] == true)
            .then_some(())
            .ok_or(row)
    });
    assert_eq!(core.row(&second)["completion_seq"], 0);
    core.say(&second, &format!("turn {B} ANSWER-B"));
    core.is_only_in(&second, B, "ANSWER-B");
}
#[test]
fn a_new_session_never_takes_the_conversation_of_a_closed_one() {
    after_a_closed_one(false);
}
#[test]
fn a_new_session_with_hooks_never_takes_the_conversation_of_a_closed_one() {
    after_a_closed_one(true);
}

#[test]
fn two_sessions_that_start_together_each_keep_their_own() {
    let core = Core::new(false);
    let (one, two) = (core.start(None), core.start(None));
    core.say(&one, &format!("turn {A} ANSWER-A"));
    core.is_only_in(&one, A, "ANSWER-A");
    core.stays_unknown(&two);
    core.say(&two, &format!("turn {B} ANSWER-B"));
    core.is_only_in(&two, B, "ANSWER-B");
    core.is_only_in(&one, A, "ANSWER-A");
}

#[test]
fn a_resumed_session_keeps_its_conversation() {
    let core = Core::new(false);
    core.first_is_closed();
    let again = core.start(Some(A));
    core.is_only_in(&again, A, "ANSWER-A");
}

fn second_conversation(hooks: bool) {
    let core = Core::new(hooks);
    let session = core.start(None);
    core.say(&session, &format!("turn {A} ANSWER-A"));
    core.is_only_in(&session, A, "ANSWER-A");
    core.say(&session, &format!("turn {C} ANSWER-C"));
    core.is_only_in(&session, C, "ANSWER-C");
}
#[test]
fn a_second_conversation_of_the_session_is_followed() {
    second_conversation(false);
}
#[test]
fn a_second_conversation_of_the_session_is_followed_with_hooks() {
    second_conversation(true);
}

#[test]
fn a_core_restart_before_the_first_turn_loses_nothing() {
    let mut core = Core::new(false);
    core.first_is_closed();
    let second = core.start(None);
    core.guard.child.kill().unwrap();
    core.guard.child.wait().unwrap();
    let next = Core::serve(&core.home, &core.path);
    // Its drop would stop the new core and remove the home.
    std::mem::forget(std::mem::replace(&mut core.guard, next));
    core.stays_unknown(&second);
    core.say(&second, &format!("turn {B} ANSWER-B"));
    core.is_only_in(&second, B, "ANSWER-B");
}

#[test]
fn a_codex_nunchiro_did_not_start_is_never_taken() {
    let core = Core::new(false);
    let session = core.start(None);
    let mut other = Command::new(core.home.join("bin/codex"))
        .current_dir(core.home.join("work").canonicalize().unwrap())
        .env("NUNCHIRO_HOME", &core.home)
        .env("NUNCHIRO_SESSION", "outside")
        .env("CODEX_HOME", core.home.join("codex-home"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    core.say("outside", &format!("turn {A} ANSWER-A"));
    core.stays_unknown(&session);
    other.kill().unwrap();
    other.wait().unwrap();
}

/// A Codex that writes in the file of a conversation another session had (Codex can, for its own upkeep).
#[test]
fn a_file_that_another_session_had_is_not_taken() {
    let core = Core::new(false);
    core.first_is_closed();
    let second = core.start(None);
    core.say(&second, &format!("append {A}"));
    core.stays_unknown(&second);
    core.say(&second, &format!("turn {B} ANSWER-B"));
    core.is_only_in(&second, B, "ANSWER-B");
}

/// What the agent's own report may say, and that a look which was still on its way never replaces it.
#[test]
fn only_the_agents_own_report_of_its_own_conversation_counts() {
    let core = Core::new(false);
    let session = core.start(None);
    let hook = |said: Value| {
        let (id, event) = (session.clone(), "SessionStart".to_string());
        let payload = said;
        call(
            &core.home,
            Request::Session(SessionReq::Hook { id, event, payload }),
        )
    };
    let file = |id: &str| {
        let day = core.home.join("codex-home/sessions/2026/12/24");
        day.join(format!("rollout-2026-12-24T10-00-00-{id}.jsonl"))
    };
    // A file that is not there yet must at least carry the name of the conversation it is said to hold.
    assert!(hook(json!({"session_id": C, "transcript_path": file(A)})).is_err());
    assert_eq!(core.row(&session)["agent_session_id"], Value::Null);
    hook(json!({"session_id": B, "transcript_path": file(B)})).unwrap();
    core.wait_in(&session, B);
    // A helper of Codex, and a look that began before the report.
    let _ = hook(json!({"session_id": C, "agent_id": "helper"}));
    assert_eq!(core.row(&session)["agent_session_id"], B);
    let _ = hook(json!({"session_id": C, "nunchiro_found": true}));
    assert_eq!(core.row(&session)["agent_session_id"], B);
}
