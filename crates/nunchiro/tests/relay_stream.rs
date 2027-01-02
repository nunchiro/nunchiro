//! `nunchiro machine relay --stream`: a change of the `last_activity` clocks alone costs a few lists; any other goes at once.
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use nunchiro_core::{api::*, server::call};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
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
/// The rows as `session list` gives them, in the form of a pushed list.
fn core_list(home: &Path) -> Value {
    let Reply::Snapshot { sessions, .. } = owner(home, json!({"op":"list"})) else {
        panic!("not a list");
    };
    json!({"sessions": sessions})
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
    // With its number, no list equals another and the clocks would seem to cost nothing.
    list.as_object_mut().unwrap().remove("seq");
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

/// A receiver of single rows, on purpose without the product's own code.
struct Rows {
    relay: Relay,
    list: Value,
    seq: u64,
    whole: bool,
    lists: usize,
    bytes: usize,
}
impl Rows {
    fn open(home: &Path) -> Self {
        let mut relay = Relay::open(home);
        // Not a valid machine id: the request does not depend on it.
        let input = relay.child.stdin.as_mut().unwrap();
        input.write_all(b"unknown\nrows 1\n").unwrap();
        Self {
            relay,
            list: json!({"sessions": []}),
            seq: 0,
            whole: false,
            lists: 0,
            bytes: 0,
        }
    }
    fn read(&mut self) {
        let lines: Vec<String> = self.relay.lines.try_iter().collect();
        for line in lines {
            self.bytes += line.len() + 1;
            self.take(serde_json::from_str(&line).unwrap());
        }
    }
    fn take(&mut self, mut line: Value) {
        if line["type"] == "hello" {
            return;
        }
        match line["seq"].as_u64() {
            Some(seq) => {
                assert_eq!(seq, self.seq + 1, "{line}");
                self.seq = seq;
            }
            // An older relay: the test then fails with its bytes.
            None => assert!(
                self.seq == 0 && line["type"] == "sessions",
                "no number: {line}"
            ),
        }
        self.whole = line["more"] != true;
        if line["type"] == "sessions" {
            self.lists += 1;
            self.list = json!({"sessions": line["sessions"].take()});
            return;
        }
        let rows = self.list["sessions"].as_array_mut().unwrap();
        match line["type"].as_str().unwrap() {
            "row" => {
                let mut new = line["row"].take();
                let old = rows.iter_mut().find(|r| r["id"] == new["id"]);
                if line["keep_log"] == true {
                    new["send_log"] = old.as_ref().unwrap()["send_log"].clone();
                }
                match old {
                    Some(old) => *old = new,
                    None => rows.push(new),
                }
            }
            "gone" => rows.retain(|r| r["id"] != line["id"]),
            "clocks" => {
                for (id, at) in line["at"].as_object().unwrap() {
                    let row = rows.iter_mut().find(|r| r["id"] == *id).unwrap();
                    row["attention"]["last_activity"] = at.clone();
                }
            }
            other => panic!("{other}"),
        }
    }
    fn until(&mut self, what: &str, within: Duration, done: impl Fn(&Value) -> bool) {
        home::wait_for(what, within, || {
            self.read();
            self.whole && done(&self.list)
        });
    }
}

#[test]
fn a_link_with_only_terminal_output_carries_clocks_alone() {
    let home = home::short("relay");
    let _core = home::spawn_serve(&home, &[]);
    let (shell, _print) = printing_shell(&home);
    let mut link = Rows::open(&home);
    link.until("the printing shell", SLOW, |l| clock(l, &shell) > 0);
    let before = clock(&link.list, &shell);
    (link.bytes, link.lists) = (0, 0);
    let started = Instant::now();
    link.until("a clock after terminal output", SLOW, |l| {
        clock(l, &shell) > before
    });
    let (bytes, took) = (link.bytes, started.elapsed());
    // A clock is about 90 bytes, the full list about 800.
    let budget = 150 * (2 + took.as_secs() / CLOCKS_ALONE_EVERY_S) as usize;
    let said = format!("{bytes} bytes in {took:?}, budget {budget}");
    println!("{said}");
    assert_eq!(link.lists, 0, "{said}");
    assert!(clock(&link.list, &shell) > before, "no clock came");
    assert!(bytes <= budget, "{said}");
}

#[test]
fn a_busy_session_with_a_long_log_sends_neither_the_log_nor_the_other_sessions() {
    let home = home::short("relay");
    let _core = home::spawn_serve(&home, &[]);
    let (printer, _print) = printing_shell(&home);
    for _ in 0..13 {
        printing_shell(&home);
    }
    let busy = start(&home, "shell", &["/bin/cat"]);
    let text = format!("{}\n", "x".repeat(71)).repeat(50);
    for _ in 0..5 {
        owner(&home, json!({"op":"agent_send","id":busy,"text":text}));
    }
    let mut link = Rows::open(&home);
    link.until("the 18 KB log", SLOW, |l| {
        l["sessions"].as_array().unwrap().len() == 15
            && row(l, &busy)["send_queue"] == json!([])
            && row(l, &busy)["send_log"].to_string().len() > 18_000
    });
    let before_clock = clock(&link.list, &printer);
    (link.bytes, link.lists) = (0, 0);
    let started = Instant::now();
    for step in 0..5 {
        let target = format!("step {step}");
        owner(&home, json!({"op":"label","id":busy,"label":target}));
        link.until("the label change", AT_ONCE, |l| {
            row(l, &busy)["label"] == json!(target)
        });
    }
    // Keep a longer sample covering at least one periodic clock resend while 14 shells print.
    link.until("a periodic clock resend", SLOW, |l| {
        clock(l, &printer) > before_clock
    });
    owner(&home, json!({"op":"label","id":busy,"label":"step 5"}));
    link.until("the label change after resend", AT_ONCE, |l| {
        row(l, &busy)["label"] == json!("step 5")
    });
    let (bytes, took) = (link.bytes, started.elapsed());
    // A change is 1.1 KB (6 changes + 1 periodic clock resend), with the log 19 KB.
    let budget = 3_000 * 6;
    let said = format!("{bytes} bytes in {took:?}, budget {budget}");
    println!("{said}");
    assert_eq!(link.lists, 0, "{said}");
    assert!(bytes <= budget, "{said}");
    let label = row(&core_list(&home), &busy)["label"].clone();
    link.until("the last change", AT_ONCE, |l| {
        row(l, &busy)["label"] == label
    });
}

fn claude_core(home: &Path) -> home::ServeGuard {
    use std::os::unix::fs::PermissionsExt;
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
    home::spawn_serve(home, &[("PATH", path.as_str())])
}

#[test]
fn single_rows_build_the_same_list_at_once_after_every_change() {
    let home = home::short("relay");
    let _core = claude_core(&home);
    let (works, asks) = (start(&home, "claude", &[]), start(&home, "claude", &[]));
    let cat = start(&home, "shell", &["/bin/cat"]);
    let (shell, print) = printing_shell(&home);
    let mut link = Rows::open(&home);
    let same = |l: &Value| without_clocks(l) == without_clocks(&core_list(&home));
    link.until("all sessions", SLOW, |l| {
        clock(l, &shell) > 0 && l["sessions"].as_array().unwrap().len() == 4 && same(l)
    });
    let command = json!({"tool_name":"Bash","tool_input":{"command":"true"}});
    let question = json!({"tool_name":"AskUserQuestion","tool_input":{"questions":[{"question":"Red or blue?"}]}});
    let hook = |id: &str, event: &str, payload: Value| json!({"op":"hook","id":id,"event":event,"payload":payload});
    type Shown = fn(&Value) -> bool;
    let steps: [(&str, &str, Value, Shown); 6] = [
        (
            "a new name",
            &cat,
            json!({"op":"label","id":cat,"label":"named"}),
            |s| s["label"] == "named",
        ),
        (
            "a new state",
            &works,
            hook(&works, "UserPromptSubmit", json!({})),
            |s| s["attention"]["working"] == true,
        ),
        (
            "a card",
            &works,
            hook(&works, "PermissionRequest", command),
            |s| s["pending"][0]["kind"] == "permission",
        ),
        (
            "a question",
            &asks,
            hook(&asks, "PreToolUse", question),
            |s| s["pending"][0]["kind"] == "question",
        ),
        (
            "a message",
            &cat,
            json!({"op":"agent_send","id":cat,"text":"one line\n"}),
            |s| s["send_log"][0]["content"] == "one line\n",
        ),
        (
            "a closed session",
            &cat,
            json!({"op":"close","id":cat}),
            |s| s.is_null() || s["state"] != "running",
        ),
    ];
    link.lists = 0;
    for (what, id, request, shown) in steps {
        // A permission hook holds its reply for the answer.
        let at = home.clone();
        thread::spawn(move || call(&at, serde_json::from_value(request).unwrap()));
        link.until(what, AT_ONCE, |l| shown(row(l, id)) && same(l));
    }
    for _ in 0..8 {
        let late = start(&home, "shell", &["/bin/cat"]);
        link.until("a new session", AT_ONCE, |l| {
            !row(l, &late).is_null() && same(l)
        });
    }
    assert_eq!(link.lists, 0, "a change sent the full list");
    fs::remove_file(print).unwrap();
    link.until("the last clocks", SLOW, |l| {
        l["sessions"] == core_list(&home)["sessions"]
    });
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
