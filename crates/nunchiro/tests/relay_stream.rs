//! `nunchiro machine relay --stream`: a change of the `last_activity` clocks alone costs a few lists; any other goes at once.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const CLOCKS_ALONE_EVERY_S: u64 = 10;
/// Proves that a change came although the clocks changed all the time, and long before their 10 s.
const AT_ONCE: Duration = Duration::from_secs(5);
const SLOW: Duration = Duration::from_secs(60);

fn owner(home: &Path, request: Value) -> Reply {
    call(home, serde_json::from_value(request).unwrap()).unwrap()
}
fn start(home: &Path, kind: &str, args: &[&str]) -> String {
    let request = json!({"op":"start","session":{"kind":kind,"project":home,"args":args}});
    match owner(home, request) {
        Reply::Started { session, .. } => session.id,
        _ => panic!("not started"),
    }
}
/// Prints every 200 ms until the returned file is gone.
fn printing_shell(home: &Path) -> (String, PathBuf) {
    let print = home.join("print");
    fs::write(&print, "").unwrap();
    let script = "while [ -e \"$1\" ]; do printf .; sleep 0.2; done; printf END; exec cat";
    let args = ["/bin/sh", "-c", script, "sh", print.to_str().unwrap()];
    (start(home, "shell", &args), print)
}
fn core_clock(home: &Path, id: &str) -> u64 {
    let Reply::Snapshot { sessions, .. } = owner(home, json!({"op":"list"})) else {
        panic!("not a list");
    };
    let row = sessions.iter().find(|s| s.id == id).unwrap();
    row.attention.last_activity
}
fn row<'a>(list: &'a Value, id: &str) -> &'a Value {
    let rows = list["sessions"].as_array().unwrap();
    rows.iter().find(|s| s["id"] == id).unwrap_or(&Value::Null)
}
fn clock(list: &Value, id: &str) -> u64 {
    row(list, id)["attention"]["last_activity"]
        .as_u64()
        .unwrap_or(0)
}
fn without_clocks(list: &Value) -> Value {
    let mut list = list.clone();
    for s in list["sessions"].as_array_mut().unwrap() {
        s["attention"]["last_activity"] = 0.into();
    }
    list
}

struct Relay {
    child: Child,
    lines: mpsc::Receiver<String>,
    /// Each list and its bytes.
    seen: Vec<(usize, Value)>,
}
impl Relay {
    fn open(home: &Path) -> Self {
        let mut child = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["machine", "relay", "--stream"])
            .env("NUNCHIRO_HOME", home)
            .env_remove("NUNCHIRO_TOKEN")
            .env_remove("NUNCHIRO_MACHINE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            out.lines()
                .map_while(Result::ok)
                .try_for_each(|l| send.send(l))
        });
        Self {
            child,
            lines,
            seen: vec![],
        }
    }
    fn until(&mut self, what: &str, within: Duration, done: impl Fn(&Value) -> bool) -> Value {
        let from = self.seen.len();
        home::wait_until(what, within, || {
            for line in self.lines.try_iter() {
                let list: Value = serde_json::from_str(&line).unwrap();
                if list["type"] == "sessions" {
                    self.seen.push((line.len() + 1, list));
                }
            }
            let found = self.seen[from..].iter().find(|(_, list)| done(list));
            found
                .map(|(_, list)| list.clone())
                .ok_or(format!("{} lists", self.seen.len()))
        })
    }
}
impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_clocks_alone_cost_a_few_lists_and_still_arrive() {
    let home = home::short("relay");
    let _core = home::spawn_serve(&home, &[]);
    let (shell, print) = printing_shell(&home);
    let mut relay = Relay::open(&home);
    relay.until("the printing shell", SLOW, |l| clock(l, &shell) > 0);
    let (started, first) = (Instant::now(), relay.seen.len() - 1);
    let (mut moves, mut at) = (0, core_clock(&home, &shell));
    home::wait_until("25 moves of the clock", SLOW, || {
        let now = core_clock(&home, &shell);
        moves += u32::from(now != at);
        at = now;
        if moves >= 25 { Ok(()) } else { Err(moves) }
    });
    fs::remove_file(print).unwrap();
    home::wait_for("the shell's end", SLOW, || {
        let read = owner(&home, json!({"op":"read","id":shell,"after":0}));
        matches!(read, Reply::Output { data, .. } if data.ends_with(b"END"))
    });
    // No later change can carry the last clock over.
    relay.until("the last clock", SLOW, |l| {
        clock(l, &shell) == core_clock(&home, &shell)
    });
    let lists = &relay.seen[first..];
    let clocks_alone: usize = lists
        .windows(2)
        .filter(|w| without_clocks(&w[0].1) == without_clocks(&w[1].1))
        .map(|w| w[1].0)
        .sum();
    let full = lists.iter().map(|(bytes, _)| *bytes).max().unwrap();
    let budget = full * (2 + started.elapsed().as_secs() / CLOCKS_ALONE_EVERY_S) as usize;
    let took = started.elapsed();
    let said = format!(
        "{clocks_alone} bytes for the clocks alone in {took:?}, budget {budget}, a full list {full}"
    );
    println!("{said}");
    assert!(clocks_alone <= budget, "{said}");
}

#[test]
fn a_real_change_does_not_wait_for_the_clocks() {
    use std::os::unix::fs::PermissionsExt;
    let home = home::short("relay");
    let bin = home.join("bin");
    fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    fs::write(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo '99.0.0 fixture'; exit; fi\nprintf '\\342\\235\\257 \\n'\nexec cat >/dev/null\n",
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let _core = home::spawn_serve(&home, &[("PATH", path.as_str())]);
    let (works, asks) = (start(&home, "claude", &[]), start(&home, "claude", &[]));
    let (shell, _print) = printing_shell(&home);
    let mut relay = Relay::open(&home);
    let mut last = relay.until("all three sessions", SLOW, |l| {
        clock(l, &shell) > 0 && !row(l, &works).is_null() && !row(l, &asks).is_null()
    });
    let command = json!({"tool_name":"Bash","tool_input":{"command":"true"}});
    let question = json!({"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Red or blue?"}]}});
    type Shown = fn(&Value) -> bool;
    let working: Shown = |s| s["attention"]["working"] == true;
    let card: Shown = |s| s["pending"][0]["kind"] == "permission";
    let asked: Shown = |s| s["pending"][0]["kind"] == "question";
    // Each list restarts the 10 s, so a held change would come 10 s after it.
    for (what, id, event, payload, shown) in [
        (
            "the new state",
            &works,
            "UserPromptSubmit",
            json!({}),
            working,
        ),
        ("the card", &works, "PermissionRequest", command, card),
        ("the question", &asks, "PreToolUse", question, asked),
    ] {
        home::wait_for("the shell's clock to move", SLOW, || {
            core_clock(&home, &shell) > clock(&last, &shell)
        });
        let now = core_clock(&home, &shell);
        thread::scope(|scope| {
            // A permission hook holds its reply for the answer.
            let hook = json!({"op":"hook","id":id,"event":event,"payload":payload});
            scope.spawn(|| owner(&home, hook));
            last = relay.until(what, AT_ONCE, |l| shown(row(l, id)));
        });
        assert!(clock(&last, &shell) >= now, "{what} came with an old clock");
    }
}
