//! End-to-end CLI tests for conversational-lead (`next` hints on `agent start` and `task staff`,
//! `agent wait` stderr-only hint contract, and end-to-end parent wake delivery).
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use nunchiro_core::api::{Reply, Request, SessionReq};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

fn write_fake_claude(bin_dir: &Path) {
    fs::create_dir_all(bin_dir).unwrap();
    let fake_claude = bin_dir.join("claude");
    // Prints its token/session when started, displays a clean Claude prompt, and stays alive until stop.
    // Supports `--version` so version checks pass immediately.
    let script = concat!(
        "#!/bin/sh\n",
        "if [ \"$1\" = \"--version\" ]; then echo \"2.1.76 (Claude Code)\"; exit 0; fi\n",
        "stty -icrnl -echo -icanon 2>/dev/null || true\n",
        "if [ -n \"$NUNCHIRO_SESSION\" ] && [ -n \"$NUNCHIRO_TOKEN\" ]; then\n",
        "  printf '%s\\n' \"$NUNCHIRO_TOKEN\" > \"$NUNCHIRO_HOME/tok-$NUNCHIRO_SESSION\"\n",
        "fi\n",
        "printf '\\n❯ '\n",
        "blocked=0\n",
        "i=0\n",
        "while [ ! -f \"$NUNCHIRO_HOME/stop\" ] && [ ! -f \"$NUNCHIRO_HOME/exit-$NUNCHIRO_SESSION\" ] && [ $i -lt 1200 ]; do\n",
        "  if [ \"$blocked\" = \"0\" ] && [ -f \"$NUNCHIRO_HOME/block-$NUNCHIRO_SESSION\" ]; then\n",
        "    printf '\\033[2J\\033[HDo you want to proceed?\\r\\n1. Yes\\r\\n2. No\\r\\n'\n",
        "    blocked=1\n",
        "  fi\n",
        "  sleep 0.05\n",
        "  i=$((i+1))\n",
        "done\n",
    );
    fs::write(&fake_claude, home::signed_in_fake(script)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn spawn_core_with_fake_claude(tag: &str) -> (home::ServeGuard, PathBuf) {
    let h = home::short(tag);
    let proj = h.join("proj");
    let bin_dir = h.join("fakebin");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    write_fake_claude(&bin_dir);
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let guard = home::spawn_serve(&h, &[("PATH", &path_env)]);
    // `task staff` picks a signed-in plan account that trusts the folder.
    home::claude_lists(&h.join("user/.claude"), &proj);
    home::own_plans(&h);
    (guard, proj)
}

fn cli_out(home: &Path, token: Option<&str>, session: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
    cmd.args(args)
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .env_remove("NUNCHIRO_SESSION")
        .env_remove("NUNCHIRO_MACHINE");
    if let Some(t) = token {
        cmd.env("NUNCHIRO_TOKEN", t);
    }
    if let Some(s) = session {
        cmd.env("NUNCHIRO_SESSION", s);
    }
    cmd.output().unwrap()
}

fn start_fake_lead(home: &Path, proj: &Path) -> (String, String) {
    let out = cli_out(
        home,
        None,
        None,
        &[
            "agent",
            "start",
            "lead",
            "--kind",
            "claude",
            "--project",
            proj.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "start lead failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = v["session"]["id"].as_str().unwrap().to_string();
    let tok_path = home.join(format!("tok-{id}"));
    let token = home::wait_until("lead token file", Duration::from_secs(10), || {
        fs::read_to_string(&tok_path)
            .map(|s| s.trim().to_string())
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.is_empty() {
                    Err("empty".into())
                } else {
                    Ok(s)
                }
            })
    });
    (id, token)
}

fn fire_hook(home: &Path, session: &str, token: &str, event: &str, body: &str) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["hook", event])
        .env("NUNCHIRO_HOME", home)
        .env("NUNCHIRO_SESSION", session)
        .env("NUNCHIRO_TOKEN", token)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "hook {event} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn agent_start_next_matches_the_wake_reality() {
    let (guard, proj) = spawn_core_with_fake_claude("nextstart");
    let h = &guard.home;
    let p = proj.to_str().unwrap();

    // 1. Owner shell (no NUNCHIRO_TOKEN): no `next` key.
    let owner_out = cli_out(
        h,
        None,
        None,
        &[
            "agent",
            "start",
            "w-owner",
            "--kind",
            "claude",
            "--project",
            p,
        ],
    );
    assert!(
        owner_out.status.success(),
        "{}",
        String::from_utf8_lossy(&owner_out.stderr)
    );
    let owner_json: Value = serde_json::from_slice(&owner_out.stdout).unwrap();
    assert!(
        owner_json.get("next").is_none(),
        "owner shell must not receive `next`: {owner_json}"
    );

    // 2. Inside a lead session: local child without --prompt -> READY next hint.
    let (lead_id, lead_tok) = start_fake_lead(h, &proj);
    let ready_out = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &[
            "agent",
            "start",
            "w-ready",
            "--kind",
            "claude",
            "--project",
            p,
        ],
    );
    assert!(
        ready_out.status.success(),
        "{}",
        String::from_utf8_lossy(&ready_out.stderr)
    );
    let ready_json: Value = serde_json::from_slice(&ready_out.stdout).unwrap();
    let ready_id = ready_json["session"]["id"].as_str().unwrap();
    let ready_next = ready_json["next"].as_str().expect("next key present");
    assert_eq!(
        ready_next,
        format!(
            "Worker w-ready is ready and has no task yet. Send it with: nunchiro agent prompt {ready_id} \"<task>\". Then end your turn. Nunchiro sends one line to this session when w-ready ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it."
        )
    );

    // 3. Inside a lead session: local child with --prompt -> PROMPTED next hint.
    let prompted_out = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &[
            "agent",
            "start",
            "w-prompted",
            "--kind",
            "claude",
            "--project",
            p,
            "--prompt",
            "Say hi",
        ],
    );
    assert!(
        prompted_out.status.success(),
        "{}",
        String::from_utf8_lossy(&prompted_out.stderr)
    );
    let prompted_json: Value = serde_json::from_slice(&prompted_out.stdout).unwrap();
    let prompted_id = prompted_json["session"]["id"].as_str().unwrap();
    let prompted_next = prompted_json["next"].as_str().expect("next key present");
    assert_eq!(
        prompted_next,
        format!(
            "Worker w-prompted is running. Start any other workers now, tell the user in one line what you started, then end your turn. Nunchiro sends one line to this session when w-prompted ends a turn, asks a question, fails or exits. Do not wait, sleep or poll for it. When that line comes, read the result with: nunchiro agent read {prompted_id}"
        )
    );

    // 4. Inside a Shell parent session: wake.rs never wakes a Shell parent, so NO `next` key and NO `agent wait` stderr wake hint.
    let shell_script = h.join("shell-parent.sh");
    fs::write(
        &shell_script,
        "#!/bin/sh\nstty -icrnl -echo -icanon 2>/dev/null || true\nif [ -n \"$NUNCHIRO_SESSION\" ] && [ -n \"$NUNCHIRO_TOKEN\" ]; then\n  printf '%s\\n' \"$NUNCHIRO_TOKEN\" > \"$NUNCHIRO_HOME/tok-$NUNCHIRO_SESSION\"\nfi\ni=0; while [ ! -f \"$NUNCHIRO_HOME/stop\" ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&shell_script, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let shell_start = cli_out(
        h,
        None,
        None,
        &[
            "agent",
            "start",
            "sh-parent",
            "--kind",
            "shell",
            "--project",
            p,
            "--",
            shell_script.to_str().unwrap(),
        ],
    );
    assert!(
        shell_start.status.success(),
        "start shell parent failed: {}",
        String::from_utf8_lossy(&shell_start.stderr)
    );
    let shell_id = serde_json::from_slice::<Value>(&shell_start.stdout).unwrap()["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let shell_tok_path = h.join(format!("tok-{shell_id}"));
    let shell_tok = home::wait_until("shell parent token", Duration::from_secs(10), || {
        fs::read_to_string(&shell_tok_path)
            .map(|s| s.trim().to_string())
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.is_empty() {
                    Err("empty".into())
                } else {
                    Ok(s)
                }
            })
    });
    let from_shell = cli_out(
        h,
        Some(&shell_tok),
        Some(&shell_id),
        &[
            "agent",
            "start",
            "w-from-shell",
            "--kind",
            "claude",
            "--project",
            p,
        ],
    );
    assert!(
        from_shell.status.success(),
        "{}",
        String::from_utf8_lossy(&from_shell.stderr)
    );
    let from_shell_json: Value = serde_json::from_slice(&from_shell.stdout).unwrap();
    assert!(
        from_shell_json.get("next").is_none(),
        "Shell parent must not receive a `next` wake promise: {from_shell_json}"
    );
    let shell_child_id = from_shell_json["session"]["id"].as_str().unwrap();
    let shell_wait = cli_out(
        h,
        Some(&shell_tok),
        Some(&shell_id),
        &["agent", "wait", shell_child_id, "--until", "idle"],
    );
    assert_eq!(shell_wait.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&shell_wait.stderr).contains("hint:"),
        "Shell parent must not receive `agent wait` stderr wake hint: {}",
        String::from_utf8_lossy(&shell_wait.stderr)
    );
}

#[test]
fn task_staff_prints_next_last() {
    let (guard, proj) = spawn_core_with_fake_claude("nextstaff");
    let h = &guard.home;
    let p = proj.to_str().unwrap();

    // Create two tasks.
    let t1_out = cli_out(h, None, None, &["task", "new", "Task one", "--project", p]);
    assert!(
        t1_out.status.success(),
        "{}",
        String::from_utf8_lossy(&t1_out.stderr)
    );
    let t2_out = cli_out(h, None, None, &["task", "new", "Task two", "--project", p]);
    assert!(
        t2_out.status.success(),
        "{}",
        String::from_utf8_lossy(&t2_out.stderr)
    );

    // Owner shell: no `next:` line.
    let owner_staff = cli_out(
        h,
        None,
        None,
        &["task", "staff", "t1", "Builder", "--project", p],
    );
    assert!(
        owner_staff.status.success(),
        "{}",
        String::from_utf8_lossy(&owner_staff.stderr)
    );
    let owner_stdout = String::from_utf8_lossy(&owner_staff.stdout);
    let owner_lines: Vec<&str> = owner_stdout.lines().collect();
    assert!(
        owner_lines[0].starts_with("started "),
        "first line unchanged: {owner_stdout}"
    );
    assert!(
        !owner_lines.iter().any(|l| l.starts_with("next: ")),
        "owner shell must not print next line: {owner_stdout}"
    );

    // Lead session: register as project coordinator, then staff; first line unchanged, `next: <text>` is last line.
    let (lead_id, lead_tok) = start_fake_lead(h, &proj);
    let set_coord = cli_out(
        h,
        None,
        None,
        &["task", "coordinator", &lead_id, "--project", p],
    );
    assert!(
        set_coord.status.success(),
        "set coordinator failed: {}",
        String::from_utf8_lossy(&set_coord.stderr)
    );
    let lead_staff = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &[
            "task",
            "staff",
            "t2",
            "Reviewer",
            "--project",
            p,
            "--prompt",
            "Review feature",
        ],
    );
    assert!(
        lead_staff.status.success(),
        "{}",
        String::from_utf8_lossy(&lead_staff.stderr)
    );
    let lead_stdout = String::from_utf8_lossy(&lead_staff.stdout);
    let lead_lines: Vec<&str> = lead_stdout.lines().collect();
    assert!(
        lead_lines.len() >= 2,
        "expected started line + next line: {lead_stdout}"
    );
    assert!(
        lead_lines[0].starts_with("started "),
        "first line unchanged: {lead_stdout}"
    );
    let last = *lead_lines.last().unwrap();
    assert!(
        last.starts_with("next: Worker ")
            && last.contains("is running.")
            && last.contains("Do not wait, sleep or poll for it.")
            && last.contains("nunchiro agent read "),
        "last line must be next hint: {lead_stdout}"
    );
}

#[test]
fn agent_wait_contract_is_unchanged() {
    let (guard, proj) = spawn_core_with_fake_claude("waitcontract");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let (lead_id, lead_tok) = start_fake_lead(h, &proj);

    // Start an own local child under the lead.
    let start = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &[
            "agent",
            "start",
            "w-wait",
            "--kind",
            "claude",
            "--project",
            p,
        ],
    );
    assert!(start.status.success());
    let child_id = serde_json::from_slice::<Value>(&start.stdout).unwrap()["session"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let child_tok_path = h.join(format!("tok-{child_id}"));
    let child_tok = home::wait_until("child token", Duration::from_secs(10), || {
        fs::read_to_string(&child_tok_path)
            .map(|s| s.trim().to_string())
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.is_empty() {
                    Err("empty".into())
                } else {
                    Ok(s)
                }
            })
    });

    // Exit 0 (idle): owner shell gets stdout JSON and NO stderr hint.
    let owner_ok = cli_out(
        h,
        None,
        None,
        &["agent", "wait", &child_id, "--until", "idle"],
    );
    assert_eq!(owner_ok.status.code(), Some(0));
    let owner_v: Value = serde_json::from_slice(&owner_ok.stdout).unwrap();
    assert_eq!(owner_v["id"], child_id);
    assert_eq!(owner_v["status"], "idle");
    assert!(
        !String::from_utf8_lossy(&owner_ok.stderr).contains("hint:"),
        "owner wait must print no hint: {}",
        String::from_utf8_lossy(&owner_ok.stderr)
    );

    // Exit 0 (idle): inside lead with NUNCHIRO_SESSION set on own local child -> stderr hint, identical stdout JSON.
    let lead_ok = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &["agent", "wait", &child_id, "--until", "idle"],
    );
    assert_eq!(lead_ok.status.code(), Some(0));
    let lead_v: Value = serde_json::from_slice(&lead_ok.stdout).unwrap();
    assert_eq!(lead_v["id"], child_id);
    assert_eq!(lead_v["status"], "idle");
    let lead_ok_err = String::from_utf8_lossy(&lead_ok.stderr);
    assert!(
        lead_ok_err.contains("hint: the user cannot talk with you while this waits. This worker wakes this session by itself; you can end your turn now."),
        "expected before-loop hint on stderr: {lead_ok_err}"
    );

    // Without NUNCHIRO_SESSION set: no hint.
    let no_sess = cli_out(
        h,
        Some(&lead_tok),
        None,
        &["agent", "wait", &child_id, "--until", "idle"],
    );
    assert_eq!(no_sess.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&no_sess.stderr).contains("hint:"),
        "missing NUNCHIRO_SESSION must print no hint"
    );

    // Another session's child (not own child): no stderr hint.
    let (other_lead_id, other_lead_tok) = start_fake_lead(h, &proj);
    let other_child_wait = cli_out(
        h,
        Some(&other_lead_tok),
        Some(&other_lead_id),
        &["agent", "wait", &child_id, "--until", "idle"],
    );
    assert_eq!(other_child_wait.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&other_child_wait.stderr).contains("hint:"),
        "waiting on another session's child must print no hint: {}",
        String::from_utf8_lossy(&other_child_wait.stderr)
    );

    // Put child in `working` via UserPromptSubmit hook, then test exit 1 (timeout).
    fire_hook(
        h,
        &child_id,
        &child_tok,
        "UserPromptSubmit",
        r#"{"prompt":"hi"}"#,
    );
    home::wait_for("child working", Duration::from_secs(5), || {
        let Ok(Reply::Agent { session }) = nunchiro_core::server::call(
            h,
            Request::Session(SessionReq::AgentGet {
                id: child_id.clone(),
            }),
        ) else {
            return false;
        };
        session.attention.working
    });

    // While child is working and lead is at rest, live snapshot genuinely reports
    // `waiting_for_children == true`, while persisted sessions.json and queue.json never store it.
    home::wait_for(
        "lead waiting_for_children in live snapshot",
        Duration::from_secs(5),
        || {
            let Ok(Reply::Snapshot { sessions, .. }) = nunchiro_core::server::call(
                h,
                Request::Session(SessionReq::AgentList { mine: false }),
            ) else {
                return false;
            };
            sessions
                .iter()
                .find(|s| s.id == lead_id)
                .is_some_and(|s| s.attention.waiting_for_children)
        },
    );
    let sessions_json = fs::read_to_string(h.join("sessions.json")).unwrap();
    assert!(
        !sessions_json.contains("waiting_for_children"),
        "live sessions.json must never store waiting_for_children"
    );
    let queue_json = fs::read_to_string(h.join("queue.json")).unwrap();
    assert!(
        !queue_json.contains("waiting_for_children"),
        "live queue.json must never store waiting_for_children"
    );

    // --until working: matches immediately, exit 0, NO hint (only done/idle print the hint).
    let until_working = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &["agent", "wait", &child_id, "--until", "working"],
    );
    assert_eq!(until_working.status.code(), Some(0));
    assert!(
        !String::from_utf8_lossy(&until_working.stderr).contains("hint:"),
        "--until working must not print hint"
    );

    // Exit 1 (timeout): own local child gets both before-loop and timeout hints on stderr; stdout empty.
    let timeout_out = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &[
            "agent",
            "wait",
            &child_id,
            "--until",
            "done",
            "--timeout",
            "150",
        ],
    );
    assert_eq!(timeout_out.status.code(), Some(1));
    assert!(
        timeout_out.stdout.is_empty(),
        "timeout stdout must be empty"
    );
    let timeout_err = String::from_utf8_lossy(&timeout_out.stderr);
    assert!(timeout_err.contains("agent_wait_timeout"), "{timeout_err}");
    assert!(
        timeout_err.contains("hint: the user cannot talk with you while this waits."),
        "{timeout_err}"
    );
    assert!(
        timeout_err
            .contains("hint: the worker still runs. End your turn; you are told when it ends."),
        "{timeout_err}"
    );

    // Put child in `blocked` by having its fake terminal display a permission prompt, then test exit 2.
    fs::write(h.join(format!("block-{child_id}")), "1").unwrap();
    home::wait_for("child blocked", Duration::from_secs(5), || {
        let Ok(Reply::Agent { session }) = nunchiro_core::server::call(
            h,
            Request::Session(SessionReq::AgentGet {
                id: child_id.clone(),
            }),
        ) else {
            return false;
        };
        nunchiro_core::delivery::blocked(&session.pending)
    });
    let blocked_out = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &["agent", "wait", &child_id, "--until", "done"],
    );
    assert_eq!(blocked_out.status.code(), Some(2));
    let blocked_v: Value = serde_json::from_slice(&blocked_out.stdout).unwrap();
    assert_eq!(blocked_v["id"], child_id);
    assert_eq!(blocked_v["status"], "blocked");
    let blocked_err = String::from_utf8_lossy(&blocked_out.stderr);
    assert!(blocked_err.contains("agent_blocked:"), "{blocked_err}");
    assert!(
        blocked_err.contains("hint: the user cannot talk with you while this waits."),
        "{blocked_err}"
    );
}

#[test]
fn a_lead_that_follows_next_is_woken() {
    let (guard, proj) = spawn_core_with_fake_claude("leadwake");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let (lead_id, lead_tok) = start_fake_lead(h, &proj);

    // Lead starts worker, checks `next`, and ends its turn without calling `agent wait`.
    let start = cli_out(
        h,
        Some(&lead_tok),
        Some(&lead_id),
        &["agent", "start", "w1", "--kind", "claude", "--project", p],
    );
    assert!(start.status.success());
    let start_json: Value = serde_json::from_slice(&start.stdout).unwrap();
    let child_id = start_json["session"]["id"].as_str().unwrap().to_string();
    assert!(
        start_json["next"]
            .as_str()
            .is_some_and(|s| s.contains("Do not wait, sleep or poll for it.")),
        "{start_json}"
    );
    let child_tok_path = h.join(format!("tok-{child_id}"));
    let child_tok = home::wait_until("child token", Duration::from_secs(10), || {
        fs::read_to_string(&child_tok_path)
            .map(|s| s.trim().to_string())
            .map_err(|e| e.to_string())
            .and_then(|s| {
                if s.is_empty() {
                    Err("empty".into())
                } else {
                    Ok(s)
                }
            })
    });

    // Worker runs and finishes a turn via Stop hook.
    fire_hook(
        h,
        &child_id,
        &child_tok,
        "UserPromptSubmit",
        r#"{"prompt":"do work"}"#,
    );
    fire_hook(h, &child_id, &child_tok, "Stop", r#"{}"#);

    // Lead receives exactly one wake line naming w1.
    let wakes = home::wait_until("one wake line on lead", Duration::from_secs(10), || {
        let Ok(Reply::Agent { session }) = nunchiro_core::server::call(
            h,
            Request::Session(SessionReq::AgentGet {
                id: lead_id.clone(),
            }),
        ) else {
            return Err("get lead failed".to_string());
        };
        let rows: Vec<String> = session
            .send_log
            .iter()
            .chain(session.send_queue.iter())
            .filter(|r| r.content.starts_with("worker w1 "))
            .map(|r| r.content.clone())
            .collect();
        if rows.is_empty() {
            Err("no wake row yet".to_string())
        } else {
            Ok(rows)
        }
    });
    assert_eq!(wakes.len(), 1, "expected exactly one wake line: {wakes:?}");
    assert!(
        wakes[0].starts_with("worker w1 ended a turn"),
        "unexpected wake line: {wakes:?}"
    );

    // Fire a duplicate Stop hook and let another tick cycle run: full wake log must stay strictly 1.
    fire_hook(h, &child_id, &child_tok, "Stop", r#"{}"#);
    std::thread::sleep(Duration::from_millis(250));
    let Reply::Agent {
        session: lead_after,
    } = nunchiro_core::server::call(
        h,
        Request::Session(SessionReq::AgentGet {
            id: lead_id.clone(),
        }),
    )
    .expect("get lead after duplicate stop")
    else {
        panic!("expected Reply::Agent");
    };
    let all_wakes: Vec<String> = lead_after
        .send_log
        .iter()
        .chain(lead_after.send_queue.iter())
        .filter(|r| r.content.starts_with("worker w1 "))
        .map(|r| r.content.clone())
        .collect();
    assert_eq!(
        all_wakes.len(),
        1,
        "duplicate Stop must not emit a second wake line: {all_wakes:?}"
    );
}

#[test]
fn remote_child_next_and_wait_have_no_wake_promise() {
    let remote_home = home::short("clrem-r");
    let remote_proj = remote_home.join("remote-repo");
    fs::create_dir_all(&remote_proj).unwrap();
    let remote_bin = remote_home.join("fakebin");
    write_fake_claude(&remote_bin);
    let remote_path = format!(
        "{}:{}",
        remote_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let _remote_guard = home::spawn_serve(&remote_home, &[("PATH", &remote_path)]);
    let remote_proj = fs::canonicalize(&remote_proj).unwrap();

    let local_home = home::short("clrem-l");
    let local_proj = local_home.join("local-repo");
    fs::create_dir_all(&local_proj).unwrap();
    let local_proj = fs::canonicalize(&local_proj).unwrap();
    let local_bin = local_home.join("fakebin");
    write_fake_claude(&local_bin);
    let ssh = local_home.join("ssh");
    let fake_ssh =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/scenario/fake-ssh");
    fs::write(
        &ssh,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", fake_ssh.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let settings = serde_json::json!({
        "machines": {
            "other": {
                "access": "full",
                "projects": {
                    local_proj.to_str().unwrap(): remote_proj.to_str().unwrap()
                }
            }
        }
    });
    fs::write(local_home.join("settings.json"), settings.to_string()).unwrap();

    let local_path = format!(
        "{}:{}",
        local_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let ssh_str = ssh.to_str().unwrap().to_string();
    let remote_home_str = remote_home.to_str().unwrap().to_string();
    let _local_guard = home::spawn_serve(
        &local_home,
        &[
            ("PATH", &local_path),
            ("NUNCHIRO_SSH", &ssh_str),
            ("NUNCHIRO_FAKE_REMOTE_HOME", &remote_home_str),
            ("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro")),
        ],
    );

    let (lead_id, lead_tok) = start_fake_lead(&local_home, &local_proj);
    let mut start_cmd = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
    let start_out = start_cmd
        .args([
            "agent",
            "start",
            "w-rem",
            "--kind",
            "claude",
            "--project",
            local_proj.to_str().unwrap(),
            "--machine",
            "other",
        ])
        .env("NUNCHIRO_HOME", &local_home)
        .env("NUNCHIRO_TOKEN", &lead_tok)
        .env("NUNCHIRO_SESSION", &lead_id)
        .env("NUNCHIRO_SSH", &ssh_str)
        .env("NUNCHIRO_FAKE_REMOTE_HOME", &remote_home_str)
        .env("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro"))
        .env_remove("NUNCHIRO_MACHINE")
        .output()
        .unwrap();
    assert!(
        start_out.status.success(),
        "remote start failed: {}",
        String::from_utf8_lossy(&start_out.stderr)
    );
    let start_json: Value = serde_json::from_slice(&start_out.stdout).unwrap();
    let rem_id = start_json["session"]["id"].as_str().unwrap();
    let rem_next = start_json["next"]
        .as_str()
        .expect("remote start must include non-wake `next`");
    assert_eq!(
        rem_next,
        format!(
            "Worker w-rem runs on other. This session is not woken when it ends. Tell the user what you started and end your turn. Check it later with: nunchiro agent get {rem_id} --json"
        )
    );

    // Waiting on the remote child from inside the lead must NOT print a local-wake stderr hint.
    let mut wait_cmd = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
    let wait_out = wait_cmd
        .args(["agent", "wait", rem_id, "--until", "idle"])
        .env("NUNCHIRO_HOME", &local_home)
        .env("NUNCHIRO_TOKEN", &lead_tok)
        .env("NUNCHIRO_SESSION", &lead_id)
        .env("NUNCHIRO_SSH", &ssh_str)
        .env("NUNCHIRO_FAKE_REMOTE_HOME", &remote_home_str)
        .env("NUNCHIRO_BIN", env!("CARGO_BIN_EXE_nunchiro"))
        .env_remove("NUNCHIRO_MACHINE")
        .output()
        .unwrap();
    assert_eq!(
        wait_out.status.code(),
        Some(0),
        "remote wait failed: {}",
        String::from_utf8_lossy(&wait_out.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&wait_out.stderr).contains("hint:"),
        "remote child wait must print no wake hint: {}",
        String::from_utf8_lossy(&wait_out.stderr)
    );
}
