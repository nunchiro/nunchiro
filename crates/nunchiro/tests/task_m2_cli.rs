//! End-to-end CLI tests for M2 O2-06 (§3.7 `task` subcommands, additive `agent start` flags,
//! `task show --json` fields, stale ask refusal, idempotent `--request`, and pre-write redaction).
#[path = "../../nunchiro-core/tests/fixtures/home.rs"]
mod home;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn cli(home: &Path, args: &[&str]) -> (bool, String, String) {
    let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
        .args(args)
        .env("NUNCHIRO_HOME", home)
        .env_remove("NUNCHIRO_TOKEN")
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn ok_cli(home: &Path, args: &[&str]) -> String {
    let (ok, out, err) = cli(home, args);
    assert!(ok, "args={args:?}\nstdout={out}\nstderr={err}");
    out
}

fn spawn_core(tag: &str) -> (home::ServeGuard, std::path::PathBuf) {
    let h = home::short(tag);
    let proj = h.join("proj");
    fs::create_dir_all(&proj).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    let guard = home::spawn_serve(&h, &[]);
    (guard, proj)
}

fn spawn_core_with_fake_claude(tag: &str) -> (home::ServeGuard, std::path::PathBuf) {
    let h = home::short(tag);
    let proj = h.join("proj");
    let bin_dir = h.join("fakebin");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();
    let fake_claude = bin_dir.join("claude");
    fs::write(
        &fake_claude,
        home::signed_in_fake(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"2.1.76 (Claude Code)\"; exit 0; fi\nstty raw -echo 2>/dev/null || true\ni=0; while [ ! -f \"$NUNCHIRO_HOME/stop\" ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n",
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let guard = home::spawn_serve(&h, &[("PATH", &path_env)]);
    // `task staff` and `task review` pick a signed-in plan account that trusts the folder.
    home::claude_lists(&h.join("user/.claude"), &proj);
    home::own_plans(&h);
    (guard, proj)
}

#[test]
fn task_cli_m2_item_ops_and_redaction() {
    let (guard, proj) = spawn_core_with_fake_claude("m2ops");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let secret = format!("{}{}", "sk-ant-", "api03-CLISECRET0123456789abcdef");

    // 1. task new --parent --ref --request (idempotent)
    ok_cli(h, &["task", "new", "Parent epic", "--project", p]);
    let child1: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "new",
            "Ship O2-06",
            "--parent",
            "t1",
            "--ref",
            "docs/cli.md",
            "--request",
            "req-cli-1",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let child2: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "new",
            "Ship O2-06 retry",
            "--request",
            "req-cli-1",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(child1["tasks"][0]["id"], "t2");
    assert_eq!(child2["tasks"][0]["id"], "t2");
    assert_eq!(child1["tasks"][0]["parent"], "t1");

    // 2. task link / unlink (URL credentials redacted)
    let gh_tok = format!("{}{}", "ghp_", "abcdef0123456789abcdef0123456789abcd");
    let url = format!("url:https://bot:{gh_tok}@github.com/nunchiro/nunchiro/pull/484");
    ok_cli(h, &["task", "link", "t2", &url, "--project", p]);
    ok_cli(
        h,
        &[
            "task",
            "link",
            "t2",
            "pr:nunchiro/nunchiro#484",
            "--project",
            p,
        ],
    );
    ok_cli(h, &["task", "unlink", "t2", "2", "--project", p]);
    // The words on the card: a note, and a line with another operation than its own is refused.
    ok_cli(
        h,
        &[
            "task",
            "note",
            "t2",
            "One list, no new store",
            "--project",
            p,
        ],
    );
    let shown = ok_cli(h, &["task", "show", "t2", "--project", p]);
    assert!(shown.contains("<<<One list, no new store>>>"), "{shown}");
    let (ok, _, err) = cli(h, &["task", "drop", "t2", "--now", "x", "--project", p]);
    assert!(!ok && err.contains("task new and task wait"), "{err}");

    // 3. task settle (redacts secrets + idempotent by --request)
    let note = format!("done with {secret}");
    let settled1: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "settle",
            "t2",
            "--outcome",
            "done",
            "--note",
            &note,
            "--request",
            "req-settle-cli-1",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let settled2: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "settle",
            "t2",
            "--outcome",
            "done",
            "--note",
            "retry note",
            "--request",
            "req-settle-cli-1",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(settled1["tasks"][0]["seq"], settled2["tasks"][0]["seq"]);
    assert_eq!(
        settled1["tasks"][0]["signal"]["at"],
        settled2["tasks"][0]["signal"]["at"]
    );
    // Unsupported ops refuse --request cleanly.
    let (bad_req_ok, _, bad_req_err) = cli(
        h,
        &[
            "task",
            "wait",
            "t2",
            "--on",
            "other",
            "--note",
            "ci",
            "--request",
            "req-bad",
            "--project",
            p,
        ],
    );
    assert!(
        !bad_req_ok && bad_req_err.contains("--request"),
        "{bad_req_err}"
    );

    // 4. task wait / resume (redacts secrets)
    let wait_note = format!("CI waiting token={secret}");
    ok_cli(
        h,
        &[
            "task",
            "wait",
            "t2",
            "--on",
            "pr:484",
            "--note",
            &wait_note,
            "--project",
            p,
        ],
    );
    let shown_wait: Value = serde_json::from_str(&ok_cli(
        h,
        &["task", "show", "t2", "--json", "--project", p],
    ))
    .unwrap();
    assert_eq!(shown_wait["tasks"][0]["status"], "waiting");
    assert_eq!(shown_wait["tasks"][0]["next_actor"], "external");
    ok_cli(h, &["task", "resume", "t2", "--project", p]);

    // 5. task ask / answer (stale ask refused with item_changed)
    let q = format!("Approve {secret}?");
    let asked1: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "ask",
            "t2",
            &q,
            "--accept",
            "Yes",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let ask1 = asked1["tasks"][0]["ask"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let asked2: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "ask",
            "t2",
            "Updated question?",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let ask2 = asked2["tasks"][0]["ask"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (stale_ok, _, stale_err) = cli(
        h,
        &[
            "task",
            "answer",
            "t2",
            "--ask",
            &ask1,
            "Yes",
            "--project",
            p,
        ],
    );
    assert!(
        !stale_ok && stale_err.contains("item_changed"),
        "{stale_err}"
    );
    ok_cli(
        h,
        &[
            "task",
            "answer",
            "t2",
            "--ask",
            &ask2,
            "Go ahead",
            "--project",
            p,
        ],
    );

    // 6. task take / hand + task profile
    ok_cli(h, &["task", "take", "t2", "--project", p]);
    let taken: Value = serde_json::from_str(&ok_cli(
        h,
        &["task", "show", "t2", "--json", "--project", p],
    ))
    .unwrap();
    assert_eq!(taken["tasks"][0]["custody"]["holder"], "owner");
    assert_eq!(taken["tasks"][0]["next_actor"], "owner");
    let handed: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "hand",
            "t2",
            "--to",
            "new",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let handed_sid = handed["tasks"][0]["custody"]["by"]
        .as_str()
        .expect("hand --to new records started seat id");
    assert_ne!(handed_sid, "new");
    assert!(
        handed["tasks"][0]["seats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["session"] == handed_sid && s["writes"] == true),
        "hand --to new must start and seat a new writing seat"
    );
    assert!(
        handed["tasks"][0]["lead"].is_null(),
        "hand --to new must not write a bare session id into Task.lead"
    );
    let _ = fs::write(h.join("stop"), "");
    let _ = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
        .args(["session", "close", handed_sid])
        .env("NUNCHIRO_HOME", h)
        .env_remove("NUNCHIRO_TOKEN")
        .output();
    let (ok, _, err) = cli(h, &["task", "profile", "unattended", "--project", p]);
    assert!(!ok && err.contains("Work modes are gone."), "{err}");
    let prof = ok_cli(h, &["task", "profile", "interactive", "--project", p]);
    assert_eq!(prof.trim(), "This project has no old mode.");
    let rows = ok_cli(h, &["task", "policy", "list", "--project", p]);
    assert!(rows.contains(": nothing is refused by time\n"), "{rows}");
    let (ok, _, err) = cli(h, &["task", "policy", "show", "--project", p]);
    assert!(!ok && err.contains("policy takes list"), "{err}");
    let (ok, _, err) = cli(h, &["schedule", "set", "nope", "--precheck", "true"]);
    assert!(!ok && err.contains("no such schedule"), "{err}");

    // 7. Raw ledger.json contains no raw secrets.
    let disk = fs::read_to_string(h.join("ledger.json")).unwrap();
    assert!(!disk.contains(&secret), "secret leaked to ledger.json");
    assert!(!disk.contains(&gh_tok), "gh token leaked to ledger.json");
}

#[test]
fn agent_start_additive_item_read_only_follows_and_keep_open_flags() {
    let (guard, proj) = spawn_core("m2start");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let script = h.join("idle.sh");
    fs::write(
        &script,
        "#!/bin/sh\nstty raw -echo\ni=0; while [ ! -f stop ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let sh = script.to_str().unwrap();

    // MF-3: `--follows` names an earlier seat of the same item that no longer runs.
    let first: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "agent",
            "start",
            "auditor-0",
            "--kind",
            "shell",
            "--project",
            p,
            "--item",
            "new:Verify audit flow",
            "--read-only",
            "--",
            sh,
        ],
    ))
    .unwrap();
    let item_id = first["item"].as_str().expect("item id in start output");
    let prev = first["session"]["id"].as_str().unwrap();
    ok_cli(h, &["session", "close", prev]);
    let started: Value = home::wait_until(
        "the first seat to end",
        std::time::Duration::from_secs(10),
        || {
            let (ok, out, err) = cli(
                h,
                &[
                    "agent",
                    "start",
                    "auditor-1",
                    "--kind",
                    "shell",
                    "--project",
                    p,
                    "--item",
                    item_id,
                    "--read-only",
                    "--keep-open",
                    "--follows",
                    prev,
                    "--",
                    sh,
                ],
            );
            match ok {
                true => Ok(serde_json::from_str::<Value>(&out).unwrap()),
                // A start refused while the first seat still runs leaves its own session: close it and try again.
                false if err.contains("still runs") => {
                    if let Some(id) = err
                        .split("started session ")
                        .nth(1)
                        .and_then(|r| r.split_whitespace().next())
                    {
                        let _ = cli(h, &["session", "close", id]);
                    }
                    Err(err)
                }
                false => panic!("auditor-1 start failed: {err}"),
            }
        },
    );
    let sid = started["session"]["id"].as_str().unwrap();

    let shown: Value = serde_json::from_str(&ok_cli(
        h,
        &["task", "show", item_id, "--json", "--project", p],
    ))
    .unwrap();
    let task = &shown["tasks"][0];
    assert_eq!(task["title"], "Verify audit flow");
    let seat = task["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session"] == sid)
        .expect("auditor-1's seat");
    assert_eq!(
        seat["writes"], false,
        "--read-only must stamp writes=false even for non-reviewer name"
    );
    assert_eq!(seat["follows"], prev);
    assert_eq!(seat["keep_open"], true);
    assert_eq!(task["workers"][0]["root"], prev);
    assert_eq!(task["workers"][0]["current"], sid);

    // Post-start assign failure must report the started session id so the caller never loses track of it.
    let (bad_ok, _, bad_err) = cli(
        h,
        &[
            "agent",
            "start",
            "orphan-check",
            "--kind",
            "shell",
            "--project",
            p,
            "--item",
            "t999",
            "--",
            sh,
        ],
    );
    assert!(!bad_ok, "assigning to nonexistent item t999 must fail");
    assert!(
        bad_err.contains("started session ") && bad_err.contains("orphan-check"),
        "post-start assign error must include started session id and label: {bad_err}"
    );
    let orphan_id = bad_err
        .split("started session ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("session id in error");

    let _ = fs::write(h.join("stop"), "");
    for close_id in [sid, orphan_id] {
        let _ = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["session", "close", close_id])
            .env("NUNCHIRO_HOME", h)
            .env_remove("NUNCHIRO_TOKEN")
            .output();
    }
}

#[test]
fn start_prompt_refusal_names_the_started_session() {
    let (guard, proj) = spawn_core("start-prompt-err");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let sh = "/bin/sh";

    let (ok, _out, err) = cli(
        h,
        &[
            "agent",
            "start",
            "prompt-orphan",
            "--kind",
            "shell",
            "--project",
            p,
            "--prompt",
            "bad\x07text",
            "--",
            sh,
        ],
    );
    assert!(!ok, "refused --prompt must exit non-zero");
    assert!(
        err.contains("started session ")
            && err.contains("(prompt-orphan), but its prompt was refused:"),
        "prompt refusal must name the started session id and label: {err}"
    );
    let started_id = err
        .split("started session ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("session id in prompt refusal error");
    assert!(
        !started_id.is_empty(),
        "started session id must not be empty: {err}"
    );

    let (close_ok, _, close_err) = cli(h, &["session", "close", started_id]);
    assert!(
        close_ok,
        "reported session id {started_id} should be closeable: {close_err}"
    );
}

#[test]
fn start_prompt_refusal_preserves_agent_blocked_exit_code_and_empty_label() {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };

    let (guard, proj) = spawn_core("start-prompt-code");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let sh = "/bin/sh";

    let run_with_code = |args: &[&str]| {
        let out = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"))
            .args(args)
            .env("NUNCHIRO_HOME", h)
            .env_remove("NUNCHIRO_TOKEN")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    // 1. Start a session with a fixed receipt, then put it into `blocked` state via AskUserQuestion hook.
    let receipt = "start-prompt-blocked-rcpt";
    let started: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "agent",
            "start",
            "blocked-worker",
            "--kind",
            "shell",
            "--project",
            p,
            "--receipt",
            receipt,
            "--",
            sh,
        ],
    ))
    .unwrap();
    let sid = started["session"]["id"]
        .as_str()
        .expect("started session id");

    let token = fs::read_to_string(h.join("core.token")).unwrap();
    let mut sock = UnixStream::connect(h.join("core.sock")).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    writeln!(
        sock,
        "{}",
        serde_json::json!({
            "token": token,
            "request": {
                "op": "hook",
                "id": sid,
                "event": "PreToolUse",
                "payload": {"tool_name": "AskUserQuestion", "tool_input": {"questions": []}}
            }
        })
    )
    .unwrap();
    let mut reply_line = String::new();
    BufReader::new(sock).read_line(&mut reply_line).unwrap();
    let reply: Result<Value, String> = serde_json::from_str(&reply_line).unwrap();
    reply.expect("AskUserQuestion hook must succeed");

    // 2. Re-running `agent start --receipt ... --prompt ...` returns the blocked session and hits `agent_blocked`.
    //    The wrapped error must preserve the leading `agent_blocked:` code so the CLI exits with code 2.
    let (code, _out, err) = run_with_code(&[
        "agent",
        "start",
        "blocked-worker",
        "--kind",
        "shell",
        "--project",
        p,
        "--receipt",
        receipt,
        "--prompt",
        "hello",
        "--",
        sh,
    ]);
    assert_eq!(
        code,
        Some(2),
        "agent_blocked on start --prompt must exit with code 2: {err}"
    );
    assert!(
        err.starts_with(&format!(
            "nunchiro: agent_blocked: started session {sid} (blocked-worker), but its prompt was refused:"
        )),
        "stderr must lead with agent_blocked and name the started session: {err}"
    );

    // 3. Empty label must format cleanly without empty parentheses `()`.
    let (empty_code, _out, empty_err) = run_with_code(&[
        "agent",
        "start",
        "",
        "--kind",
        "shell",
        "--project",
        p,
        "--prompt",
        "bad\x07text",
        "--",
        sh,
    ]);
    assert_eq!(empty_code, Some(1), "uncoded refusal exits 1: {empty_err}");
    assert!(
        empty_err.contains("started session ")
            && empty_err.contains(", but its prompt was refused:")
            && !empty_err.contains("()"),
        "empty label must not emit (): {empty_err}"
    );
    let empty_sid = empty_err
        .split("started session ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .expect("session id in empty-label refusal");

    for close_id in [sid, empty_sid] {
        let (close_ok, _, close_err) = cli(h, &["session", "close", close_id]);
        assert!(
            close_ok,
            "session {close_id} should be closeable: {close_err}"
        );
    }
}

#[test]
fn task_review_starts_core_briefed_read_only_seat_that_may_verdict() {
    let h = home::short("m2rev");
    let proj = h.join("proj");
    let bin_dir = h.join("fakebin");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();
    let proj = fs::canonicalize(&proj).unwrap();

    // Fake `claude` CLI on PATH that answers `--version` and idles until stopped.
    let fake_claude = bin_dir.join("claude");
    fs::write(
        &fake_claude,
        home::signed_in_fake(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"2.1.76 (Claude Code)\"; exit 0; fi\nstty raw -echo 2>/dev/null || true\ni=0; while [ ! -f \"$NUNCHIRO_HOME/stop\" ] && [ $i -lt 1200 ]; do sleep 0.05; i=$((i+1)); done\n",
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let guard = home::spawn_serve(&h, &[("PATH", &path_env)]);
    // `task staff` and `task review` pick a signed-in plan account that trusts the folder.
    home::claude_lists(&h.join("user/.claude"), &proj);
    home::own_plans(&h);
    let p = proj.to_str().unwrap();

    ok_cli(
        &guard.home,
        &[
            "task",
            "new",
            "Implement K5 review",
            "--accept",
            "checks pass",
            "--project",
            p,
        ],
    );
    // Start a writer seat on t1.
    let started: Value = serde_json::from_str(&ok_cli(
        &guard.home,
        &[
            "agent",
            "start",
            "writer-1",
            "--kind",
            "claude",
            "--project",
            p,
            "--item",
            "t1",
        ],
    ))
    .unwrap();
    let writer_id = started["session"]["id"].as_str().unwrap().to_string();

    // The writer is a Claude, and "a reviewer from another model family" (on by default) starts no Claude to
    // review its work: the owner turns that rule off for this place.
    ok_cli(
        &guard.home,
        &["task", "reviewer-family", "off", "--project", p],
    );
    // Request `task review t1 --kind claude --level standard` (core-authored read-only reviewer).
    let rev_started: Value = serde_json::from_str(&ok_cli(
        &guard.home,
        &[
            "task",
            "review",
            "t1",
            "--kind",
            "claude",
            "--level",
            "standard",
            "--note",
            "Implemented cleanly",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    let rev_id = rev_started["session"]["id"].as_str().unwrap().to_string();
    assert_ne!(rev_id, writer_id);

    let shown: Value = serde_json::from_str(&ok_cli(
        &guard.home,
        &["task", "show", "t1", "--json", "--project", p],
    ))
    .unwrap();
    let seats = shown["tasks"][0]["seats"].as_array().unwrap();
    let rev_seat = seats
        .iter()
        .find(|s| s["session"] == rev_id)
        .expect("reviewer seated");
    assert_eq!(rev_seat["writes"], false);
    assert_eq!(rev_seat["briefed_by"], "core");

    let _ = fs::write(guard.home.join("stop"), "");
    for sid in [&writer_id, &rev_id] {
        let _ = Command::new(env!("CARGO_BIN_EXE_nunchiro"))
            .args(["session", "close", sid])
            .env("NUNCHIRO_HOME", &guard.home)
            .env_remove("NUNCHIRO_TOKEN")
            .output();
    }
}

#[test]
fn task_cli_o2_08_prove_proof_rule_receipt_and_open_work_show() {
    let (guard, proj) = spawn_core("m2o208");
    let h = &guard.home;
    let p = proj.to_str().unwrap();

    // Initialize a real git repo in proj so `task prove` can run the judge at HEAD.
    let git = |args: &[&str]| {
        let out = home::git_env::scrubbed("git")
            .current_dir(&proj)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    fs::write(proj.join("marker.txt"), "ready\n").unwrap();
    git(&["add", "marker.txt"]);
    git(&["commit", "-qm", "init"]);

    // Owner configures judge and proof = core.
    ok_cli(
        h,
        &["task", "judge", "grep -q ready marker.txt", "--project", p],
    );
    ok_cli(h, &["task", "proof", "core", "--project", p]);
    ok_cli(h, &["task", "new", "Ship O2-08", "--project", p]);
    ok_cli(
        h,
        &[
            "task",
            "link",
            "t1",
            "pr:nunchiro/nunchiro#499",
            "--project",
            p,
        ],
    );

    // `task show t1 --json` exposes `open_work` (including PR #499 with seen=unknown).
    let shown: Value = serde_json::from_str(&ok_cli(
        h,
        &["task", "show", "t1", "--json", "--project", p],
    ))
    .unwrap();
    let open = shown["tasks"][0]["open_work"]
        .as_array()
        .expect("open_work array");
    assert!(
        open.iter()
            .any(|b| b["kind"] == "pr" && b["number"] == 499 && b["seen"] == "unknown"),
        "{shown}"
    );

    // `task prove t1` runs the place judge in the sandbox and stores Receipt{by: core}.
    let proved: Value = serde_json::from_str(&ok_cli(
        h,
        &["task", "prove", "t1", "--project", p, "--json"],
    ))
    .unwrap();
    assert_eq!(proved["tasks"][0]["receipt"]["by"], "core");
    assert_eq!(proved["tasks"][0]["receipt"]["result"], "pass");

    // Owner close is never refused even with open PR #499, and surfaces one confirm line!
    let done_out = ok_cli(h, &["task", "done", "t1", "--project", p]);
    assert!(
        done_out.contains("confirm: closed with open work: PR #499 (unknown)"),
        "{done_out}"
    );

    // `task drop --receipt` accepts the three-part receipt format and stores Receipt{by: seat}.
    ok_cli(h, &["task", "new", "Drop with receipt", "--project", p]);
    let dropped: Value = serde_json::from_str(&ok_cli(
        h,
        &[
            "task",
            "drop",
            "t2",
            "--receipt",
            "deadbeef · cargo test · 0 failed",
            "--project",
            p,
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(dropped["tasks"][0]["receipt"]["by"], "seat");
    assert_eq!(dropped["tasks"][0]["receipt"]["sha"], "deadbeef");
    assert_eq!(dropped["tasks"][0]["state"], "dropped");
}

/// `task learn` sends the three parts, and tells a session how to add them while it can still do it.
#[test]
fn task_learn_sends_the_three_parts_and_says_when_they_are_missing() {
    let (guard, proj) = spawn_core("learnparts");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    ok_cli(h, &["task", "new", "Tax", "--project", p]);
    let script = "echo $NUNCHIRO_TOKEN > token.new; mv token.new token; exec sleep 60";
    let start = ["agent", "start", "tax", "--kind", "shell", "--project", p];
    let shell = ["--receipt", "learn-1", "--", "/bin/sh", "-c", script];
    let started = ok_cli(h, &[&start[..], &shell].concat());
    let started: Value = serde_json::from_str(&started).unwrap();
    let seat = started["session"]["id"].as_str().unwrap();
    ok_cli(h, &["task", "assign", "t1", seat, "--project", p]);
    home::wait_for(
        "the token of the session",
        std::time::Duration::from_secs(10),
        || proj.join("token").exists(),
    );
    let token = fs::read_to_string(proj.join("token")).unwrap();
    let learn = |token: Option<&str>, text: &str, more: &[&str]| {
        let mut run = home::git_env::scrubbed(env!("CARGO_BIN_EXE_nunchiro"));
        run.args(["task", "learn", text, "--task", "t1"]).args(more);
        run.env("NUNCHIRO_HOME", h).env_remove("NUNCHIRO_TOKEN");
        match token {
            Some(token) => run.env("NUNCHIRO_TOKEN", token.trim()),
            None => run.args(["--project", p]),
        };
        let out = run.output().unwrap();
        let said = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.success(), said(&out.stdout), said(&out.stderr))
    };
    let agent = Some(token.as_str());
    let waiting = || -> Value {
        let file = fs::read(h.join("notes.json")).unwrap();
        serde_json::from_slice::<Value>(&file).unwrap()["waiting"].clone()
    };
    let (ok, out, err) = learn(agent, "Money is cents.", &["--json"]);
    assert!(ok, "{err}");
    serde_json::from_str::<Value>(&out).expect("the record alone");
    for word in [
        "--happened",
        "--if-kept",
        "--if-not",
        "same command again",
        "Until the user has answered",
    ] {
        assert!(err.contains(word), "{err}");
    }
    // A shell that is no session could not add them later, so nobody tells it to.
    let (ok, _, err) = learn(None, "Sums are cents.", &[]);
    assert!(ok && !err.contains("same command again"), "{err}");
    let some = [
        "--evidence",
        "test_tax.py failed",
        "--happened",
        "It failed.",
    ];
    let (ok, _, err) = learn(agent, "Money is cents.", &some);
    assert!(!ok && err.contains("--if-kept, --if-not"), "{err}");
    let rest = [
        "--if-kept",
        "Sums are right.",
        "--if-not",
        "A sum can be wrong.",
    ];
    let all = [some, rest].concat();
    let (ok, _, err) = learn(None, "Sums are cents.", &all);
    assert!(!ok && err.contains("this lesson already waits"), "{err}");
    let (ok, _, err) = learn(agent, "Money is cents.", &all);
    assert!(ok && !err.contains("same command again"), "{err}");
    // Only `learn` knows the three.
    for option in ["--happened", "--if-kept", "--if-not"] {
        let (ok, _, err) = cli(h, &["task", "drop", "t1", option, "typo", "--project", p]);
        let unknown = format!("unknown task option {option}");
        assert!(!ok && err.contains(&unknown), "{err}");
    }
    assert_eq!(waiting().as_array().unwrap().len(), 2, "t1 is still open");
    assert_eq!(
        waiting()[0]["explain"],
        serde_json::json!({"happened": "It failed.", "keep": "Sums are right.", "leave": "A sum can be wrong."})
    );
    ok_cli(h, &["session", "close", seat]);
}

/// `agent start --preset <Role> --item <id>` gives the seat to that role with its skills, whatever the worker is called;
/// without an item the reply says that it has none.
#[test]
fn a_start_with_a_preset_takes_the_seat_and_the_skills_of_that_role() {
    use nunchiro_core::library::role_skills::{RolePin, RoleSkills};
    use nunchiro_core::roles::{Role, Roles};
    let (guard, proj) = spawn_core("presetskills");
    let h = &guard.home;
    let p = proj.to_str().unwrap();
    let roles = Roles::open(h);
    let designer = Role {
        id: None,
        name: "Designer".into(),
        model: None,
        effort: None,
        skills: RoleSkills::default(),
        ..roles.get("Builder").unwrap()
    };
    roles.save(designer).unwrap();
    for (role, skill) in [("Builder", "building"), ("Designer", "drawing")] {
        // Nothing is sent to the worker here, so no copy of the text is read.
        let pin = RolePin {
            name: skill.into(),
            sha256: "0".repeat(64),
        };
        let skills = RoleSkills {
            always: vec![pin],
            when_needed: vec![],
        };
        roles
            .set_skills(role, skills, &RoleSkills::default())
            .unwrap();
    }
    ok_cli(h, &["task", "new", "Header", "--project", p]);
    let start = |name: &str, more: &[&str]| -> Value {
        let head = ["agent", "start", name, "--kind", "shell", "--project", p];
        let tail = ["--preset", "designer", "--receipt", name];
        let run = ["--", "/bin/sh", "-c", "exec sleep 60"];
        let out = ok_cli(h, &[&head[..], &tail, more, &run].concat());
        serde_json::from_str(&out).unwrap()
    };
    let seated = start("header-work", &["--item", "t1"]);
    assert!(seated["role_skills"].is_null(), "{seated}");
    let id = seated["session"]["id"].as_str().unwrap();
    let shown = ok_cli(h, &["task", "show", "t1", "--json", "--project", p]);
    let shown: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(shown["tasks"][0]["seats"][0]["session"], id);
    assert_eq!(shown["tasks"][0]["seats"][0]["role"], "designer");
    let carried = |id: &str| -> Value {
        let saved = fs::read(h.join("sessions.json")).unwrap();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        let rows = saved["sessions"].as_array().unwrap();
        let row = rows.iter().find(|s| s["id"] == id);
        row.map_or(Value::Null, |s| s["role_skills"].clone())
    };
    let wait = std::time::Duration::from_secs(10);
    home::wait_for("the skills on the record", wait, || !carried(id).is_null());
    assert_eq!(carried(id)["role"], "Designer");
    assert_eq!(carried(id)["skills_always"][0]["name"], "drawing");

    let alone = start("no-item", &[]);
    assert_eq!(
        alone["role_skills"],
        "role Designer has 1 skills; without --item this worker has no seat in the role and none of them"
    );
}
