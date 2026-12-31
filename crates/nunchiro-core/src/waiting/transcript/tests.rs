use super::*;
use crate::api::SessionState;

fn session(kind: AgentKind, cwd: &Path, config_dir: Option<PathBuf>) -> Session {
    serde_json::from_value(json!({
            "id": "s", "kind": kind, "project": cwd, "cwd": cwd, "label": "", "state": SessionState::Running,
            "agent_session_id": "0123456789abcdef0123456789abcdef", "agent_version": null, "untested": false,
            "pid": null, "config_dir": config_dir,
        }))
        .unwrap()
}

// Ticket 1056: a Code Mode shell call's virtual record is no Stop; a real record with the same stop_reason is.
#[test]
fn a_virtual_record_ends_no_turn() {
    let mut v = json!({"type":"assistant","isVirtual":true,"message":{"model":"<synthetic>","role":"assistant",
            "stop_reason":"stop_sequence","content":[{"type":"tool_use","id":"repl_1","name":"Bash","input":{}}]}});
    assert!(
        events(AgentKind::Claude, &v)
            .iter()
            .all(|(e, _)| e != "Stop")
    );
    v["isVirtual"] = false.into();
    assert!(
        events(AgentKind::Claude, &v)
            .iter()
            .any(|(e, _)| e == "Stop")
    );
}

// Ticket 1059: the /context table record starts no turn, so the session never reads as working after /context.
#[test]
fn t1059_context_record_is_no_prompt() {
    let v = crate::session_context::context_record();
    assert_eq!(events(AgentKind::Claude, &v), vec![]);
}

// Look 11-17 N0: Claude's interrupt record ends the turn; it never starts a new one.
#[test]
fn n0_claude_interrupt_record_is_no_prompt() {
    for text in [
        "[Request interrupted by user]",
        "[Request interrupted by user for tool use]",
    ] {
        let v = json!({"type":"user","uuid":"u1","message":{"role":"user","content":[{"type":"text","text":text}]}});
        assert_eq!(
            events(AgentKind::Claude, &v),
            vec![("Interrupted".to_string(), json!({}))]
        );
    }
}

// V2-2b acceptance `adapters_use_config_dir`: transcript lookup and the hook path check resolve under the
// session's account folder when set, under "Your own" (the core's variable, else HOME's default) when not.
#[test]
fn adapters_use_config_dir() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("adapters-{}", std::process::id()));
    let cwd = root.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let (root, cwd) = (root.canonicalize().unwrap(), cwd.canonicalize().unwrap());
    let account = root.join("accounts/codex/a1");
    let id = "0123456789abcdef0123456789abcdef";

    let claude = session(AgentKind::Claude, &cwd, Some(account.clone()));
    let dashed: String = cwd
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    assert_eq!(
        locate(&claude).unwrap(),
        account
            .join("projects")
            .join(&dashed)
            .join(format!("{id}.jsonl"))
    );
    let own_claude = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".claude"));
    assert_eq!(
        locate(&session(AgentKind::Claude, &cwd, None)).unwrap(),
        own_claude
            .join("projects")
            .join(&dashed)
            .join(format!("{id}.jsonl"))
    );

    let rollout = account.join(format!("sessions/2026/10/27/rollout-x-{id}.jsonl"));
    fs::create_dir_all(rollout.parent().unwrap()).unwrap();
    fs::write(
        &rollout,
        format!(
            "{}\n",
            json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}})
        ),
    )
    .unwrap();
    let codex = session(AgentKind::Codex, &cwd, Some(account.clone()));
    assert_eq!(locate(&codex).unwrap(), rollout);
    assert_eq!(validate_path(&codex, &rollout).unwrap(), rollout);
    // "Your own" never finds or accepts the account's transcript.
    let own_codex = session(AgentKind::Codex, &cwd, None);
    assert_ne!(locate(&own_codex).as_ref(), Some(&rollout));
    assert!(validate_path(&own_codex, &rollout).is_err());
    // An account session never accepts a transcript outside its folder.
    let other = root.join(format!("elsewhere/sessions/rollout-x-{id}.jsonl"));
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::copy(&rollout, &other).unwrap();
    assert!(validate_path(&codex, &other).is_err());
    fs::remove_dir_all(&root).unwrap();
}
// A confined Codex Home seat writes its transcripts in its own Codex home, never the account folder: lookup and
// the hook path check use that home only.
#[test]
fn confined_codex_seat_transcript_is_read_from_its_own_codex_home() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("seat-transcript-{}", std::process::id()));
    let cwd = root.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let (root, cwd) = (root.canonicalize().unwrap(), cwd.canonicalize().unwrap());
    let account = root.join("accounts/codex/a1");
    let seat = root.join("codex-seats/seat-1");
    let id = "0123456789abcdef0123456789abcdef";
    let meta = format!(
        "{}\n",
        json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}})
    );
    let rollout = seat.join(format!("sessions/2026/12/10/rollout-x-{id}.jsonl"));
    let in_account = account.join(format!("sessions/2026/12/10/rollout-x-{id}.jsonl"));
    for path in [&rollout, &in_account] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &meta).unwrap();
    }
    let mut codex = session(AgentKind::Codex, &cwd, Some(account.clone()));
    codex.home_lock = true;
    codex.codex_home = Some(seat.clone());
    assert_eq!(locate(&codex), Some(rollout.clone()));
    assert_eq!(validate_path(&codex, &rollout).unwrap(), rollout);
    assert!(validate_path(&codex, &in_account).is_err());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn codex_search_reports_errors_and_missing_sessions() {
    use std::os::unix::fs::PermissionsExt;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("codex-search-{}", std::process::id()));
    let cwd = root.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let (root, cwd) = (root.canonicalize().unwrap(), cwd.canonicalize().unwrap());
    let id = "0123456789abcdef0123456789abcdef";
    let meta = format!(
        "{}\n",
        json!({"type":"session_meta","payload":{"id":id,"cwd":cwd}})
    );
    let acct = |name: &str| {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        (dir.clone(), session(AgentKind::Codex, &cwd, Some(dir)))
    };

    let (_, missing) = acct("missing");
    assert_eq!(search(&missing), Ok(None));

    let (dir, unread) = acct("unread");
    let good = dir.join(format!("sessions/a/rollout-{id}.jsonl"));
    let locked = dir.join("sessions/locked");
    fs::create_dir_all(good.parent().unwrap()).unwrap();
    fs::create_dir_all(&locked).unwrap();
    fs::write(&good, &meta).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let got = search(&unread);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(got.is_err_and(|e| !e.is_empty()));

    let (dir, bad_line) = acct("bad-line");
    let bad = dir.join(format!("sessions/rollout-{id}.jsonl"));
    fs::create_dir_all(bad.parent().unwrap()).unwrap();
    fs::write(&bad, "").unwrap();
    assert_eq!(search(&bad_line), Err(NO_FIRST_LINE.into()));

    let (dir, dup) = acct("dup");
    for sub in ["a", "b"] {
        let p = dir.join(format!("sessions/{sub}/rollout-{id}.jsonl"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, &meta).unwrap();
    }
    assert_eq!(
        search(&dup),
        Err("two records name this conversation".into())
    );
    fs::remove_dir_all(&root).unwrap();
}
