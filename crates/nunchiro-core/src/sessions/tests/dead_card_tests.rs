//! A resume starts a new process: no card of the old one comes along, and the first message waits for the input box.
use super::*;
use std::os::unix::fs::PermissionsExt;

const CONVERSATION: &str = "conv-dead-card";

// A core restart binds holder sockets under this home: the system temp dir keeps their path short enough
// (as `reattach_tests`).
fn home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("ns-dc-{name}-{}-0", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}
fn start(
    core: &mut Sessions,
    home: &Path,
    kind: AgentKind,
    args: &[&str],
    resume: Option<&str>,
) -> String {
    let mut launch = core
        .launch(StartSession {
            account: None,
            kind,
            project: home.into(),
            worktree: false,
            label: "fixture".into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            model: None,
            effort: None,
            resume: resume.map(String::from),
            permission_mode: None,
        })
        .prepare()
        .unwrap();
    let id = core.start(&launch).unwrap().id;
    launch.committed = true;
    core.entry(&id).unwrap().meta.agent_session_id = Some(CONVERSATION.into());
    id
}
/// A shell stands in for the agent: only a card can hold a prompt to it. What it is sent lands in `typed`.
fn shell(core: &mut Sessions, home: &Path, resume: Option<&str>) -> String {
    let log = home.join("typed");
    let args = [
        "/bin/sh",
        "-c",
        r#"exec /bin/cat >> "$0""#,
        log.to_str().unwrap(),
    ];
    start(core, home, AgentKind::Shell, &args, resume)
}
fn typed(home: &Path) -> String {
    String::from_utf8_lossy(&fs::read(home.join("typed")).unwrap_or_default()).into_owned()
}
fn hook(core: &mut Sessions, id: &str, event: &str, payload: serde_json::Value) {
    core.handle(Request::Session(crate::api::SessionReq::Hook {
        id: id.into(),
        event: event.into(),
        payload,
    }))
    .unwrap();
}
fn card(core: &mut Sessions, id: &str, event: &str) {
    let payload = serde_json::json!({
        "tool_name": "Bash",
        "tool_input": {"command": "echo hi"},
        "nunchiro_event_id": event,
    });
    hook(core, id, "PermissionRequest", payload);
}
fn turn(core: &mut Sessions, id: &str) {
    hook(core, id, "UserPromptSubmit", serde_json::json!({}));
    hook(core, id, "Stop", serde_json::json!({}));
}
fn prompt(core: &mut Sessions, id: &str) -> Result<String, String> {
    match core.send("user", id, "go on".into(), vec![], true)? {
        Reply::Delivery { send } => Ok(send.status),
        _ => panic!("no delivery"),
    }
}
fn close(core: &mut Sessions, id: &str) {
    core.handle(Request::Session(crate::api::SessionReq::Close {
        id: id.into(),
    }))
    .unwrap();
}
fn restarted(core: Sessions, home: &Path) -> Sessions {
    drop(core);
    Sessions::open(home).unwrap()
}
fn done(mut core: Sessions, home: &Path) {
    let _ = core.handle(Request::Stop);
    drop(core);
    let _ = fs::remove_dir_all(home);
}

/// A session with an open card ends as `end` ends it. The run that resumes it takes a prompt.
fn resume_takes_a_prompt(name: &str, end: impl FnOnce(Sessions, &Path, &str) -> Sessions) {
    let home = home(name);
    let mut core = Sessions::open(&home).unwrap();
    let old = shell(&mut core, &home, None);
    card(&mut core, &old, "event-a");
    assert_eq!(prompt(&mut core, &old).unwrap_err(), "agent_blocked");
    let mut core = end(core, &home, &old);
    let new = shell(&mut core, &home, Some(CONVERSATION));
    assert_eq!(core.entries[&new].meta.resumed_from, vec![old]);
    assert_eq!(prompt(&mut core, &new), Ok("delivered".into()));
    wait_for("the prompt is typed", &mut || {
        typed(&home).contains("go on")
    });
    assert!(core.queue.items_of(&new).is_empty());
    done(core, &home);
}
#[test]
fn a_session_closed_with_a_card_takes_a_prompt_after_its_resume() {
    resume_takes_a_prompt("close", |mut core, _, old| {
        close(&mut core, old);
        core
    });
}
#[test]
fn a_core_restart_between_close_and_resume_brings_no_card_back() {
    resume_takes_a_prompt("restart", |mut core, home, old| {
        close(&mut core, old);
        core.leave().unwrap();
        restarted(core, home)
    });
}
#[test]
fn a_full_quit_with_a_card_leaves_none_for_the_resume() {
    resume_takes_a_prompt("quit", |mut core, home, _| {
        core.handle(Request::Stop).unwrap();
        restarted(core, home)
    });
}
#[test]
fn an_agent_that_ended_with_a_card_leaves_none_for_the_resume() {
    resume_takes_a_prompt("ended", |mut core, _, old| {
        let pid = core.entries[old].meta.pid.unwrap();
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        wait_for("the agent's end is seen", &mut || {
            core.tick().unwrap();
            let entry = &core.entries[old];
            entry.meta.state != SessionState::Running
                && !entry.pty.as_ref().is_some_and(Pty::agent_running)
        });
        core
    });
}

/// A core restart is no resume: the process lives, its question is still on its screen, and the card holds prompts.
#[test]
fn a_card_of_a_living_process_blocks_after_a_core_restart() {
    let home = home("living");
    let mut core = Sessions::open(&home).unwrap();
    let id = shell(&mut core, &home, None);
    card(&mut core, &id, "event-a");
    core.leave().unwrap();
    let mut core = restarted(core, &home);
    assert_eq!(core.entries[&id].meta.state, SessionState::Running);
    assert_eq!(core.queue.items_of(&id).len(), 1);
    assert_eq!(prompt(&mut core, &id).unwrap_err(), "agent_blocked");
    assert_eq!(typed(&home), "");
    done(core, &home);
}

#[test]
fn a_card_the_resumed_process_asks_again_shows_and_blocks() {
    let home = home("again");
    let mut core = Sessions::open(&home).unwrap();
    let old = shell(&mut core, &home, None);
    card(&mut core, &old, "event-a");
    close(&mut core, &old);
    let new = shell(&mut core, &home, Some(CONVERSATION));
    card(&mut core, &new, "event-b");
    let items = core.queue.items_of(&new);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].actionable && !items[0].reconciled, "{items:?}");
    assert_eq!(prompt(&mut core, &new).unwrap_err(), "agent_blocked");
    assert_eq!(typed(&home), "");
    done(core, &home);
}

/// A Claude that draws its input box once the file `box` exists, and writes what it is sent to `typed`.
fn fake_claude(home: &Path) {
    let bin = home.join("bin/claude");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let script = r#"#!/usr/bin/python3
import os, select, sys, tty
if sys.argv[1:2] == ['--version']:
    print('2.1.326 (Claude Code)')
    sys.exit(0)
tty.setraw(0)
drawn = False
with open('HOME/typed', 'ab', buffering=0) as log:
    while True:
        if not drawn and os.path.exists('HOME/box'):
            drawn = True
            rule = '─' * 40
            os.write(1, ('\x1b[2J\x1b[H' + rule + '\r\n❯ \r\n' + rule + '\r\n').encode())
        if select.select([0], [], [], 0.05)[0]:
            got = os.read(0, 4096)
            if not got:
                break
            log.write(got)
"#
    .replace("HOME", home.to_str().unwrap());
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let kind = AgentKind::Claude;
    let path = bin.to_str().unwrap().to_string();
    let check = crate::approval::command_check(home, kind, path, vec![], vec![]).unwrap();
    crate::approval::command_grant(home, kind, check.hash.as_deref().unwrap()).unwrap();
}
/// A resume of a Claude run that finished one turn. Its process has drawn nothing yet.
fn resumed_claude(core: &mut Sessions, home: &Path) -> String {
    let old = start(core, home, AgentKind::Claude, &[], None);
    turn(core, &old);
    close(core, &old);
    let new = start(core, home, AgentKind::Claude, &[], Some(CONVERSATION));
    assert_eq!(core.queue.attention(&new).completion_seq, 1, "it is kept");
    new
}
fn ticks(core: &mut Sessions) {
    for _ in 0..10 {
        core.tick().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
fn waits(core: &Sessions, id: &str) -> usize {
    core.entries[id].meta.send_queue.len()
}

/// The finished turns of the earlier run say nothing about this start: its questions may still come, and the Enter of
/// a message typed now would answer them. The message is not refused; it waits for the box and goes in once.
#[test]
fn the_first_message_after_a_resume_waits_for_the_input_box() {
    let home = home("box");
    fake_claude(&home);
    let mut core = Sessions::open(&home).unwrap();
    let id = resumed_claude(&mut core, &home);
    assert_eq!(prompt(&mut core, &id), Ok("queued".into()));
    ticks(&mut core);
    assert_eq!((waits(&core, &id), typed(&home)), (1, String::new()));
    fs::write(home.join("box"), "").unwrap();
    wait_for("the message goes in", &mut || {
        core.tick().unwrap();
        typed(&home).contains("go on")
    });
    turn(&mut core, &id);
    ticks(&mut core);
    assert_eq!(typed(&home).matches("go on").count(), 1);
    assert_eq!(waits(&core, &id), 0);
    done(core, &home);
}

/// The core cannot read the input box of every agent version. There a message waits for the first turn that ends in
/// this process (the owner types it in the terminal), after a resume as after a fresh start.
#[test]
fn with_no_readable_box_a_resume_waits_no_longer_than_a_fresh_start() {
    for resumed in [false, true] {
        let home = home(&format!("no-box-{resumed}"));
        fake_claude(&home);
        let mut core = Sessions::open(&home).unwrap();
        let id = if resumed {
            resumed_claude(&mut core, &home)
        } else {
            start(&mut core, &home, AgentKind::Claude, &[], None)
        };
        assert_eq!(prompt(&mut core, &id), Ok("queued".into()), "{resumed}");
        ticks(&mut core);
        assert_eq!(waits(&core, &id), 1, "{resumed}");
        turn(&mut core, &id);
        wait_for("the message goes in after a turn", &mut || {
            core.tick().unwrap();
            typed(&home).contains("go on")
        });
        done(core, &home);
    }
}
