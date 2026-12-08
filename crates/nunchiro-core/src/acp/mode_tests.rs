use crate::api::{AgentKind, PermissionChoice, StartSession};
use crate::sessions::Sessions;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn acp_permission_mode_applies_within_ceiling_and_clamps_readonly_and_non_owner() {
    let dir = TempDir(std::env::temp_dir().join(format!(
        "nunchiro-acp-perm-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    )));
    let home = dir.0.join("home");
    let proj = dir.0.join("proj");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&proj).unwrap();

    let log = dir.0.join("acp.log");
    let script = dir.0.join("fake_acp_mode.py");
    fs::write(
        &script,
        r#"import sys, json
log_path = sys.argv[1]
mode = "default"
def opts():
    return [
        {"id": "model", "category": "model", "type": "select", "currentValue": "gemini-4-neon",
         "options": [{"value": "gemini-4-neon", "name": "Gemini 4 Neon"}]},
        {"id": "thinking_level", "category": "thought_level", "type": "select", "currentValue": "high",
         "options": [{"value": "high", "name": "High"}]},
        {"id": "mode", "category": "mode", "type": "select", "currentValue": mode,
         "options": [
            {"value": "default", "name": "Default"},
            {"value": "auto_edit", "name": "Auto Edit"},
            {"value": "yolo", "name": "YOLO"}
         ]},
    ]
for line in sys.stdin:
    msg = json.loads(line)
    with open(log_path, "a") as f:
        f.write(json.dumps(msg) + "\n")
    m = msg.get("method")
    rid = msg.get("id")
    if m == "initialize":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}}
    elif m == "session/new":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"sessionId": "sess-1", "configOptions": opts()}}
    elif m == "session/set_config_option":
        if msg["params"]["configId"] == "mode":
            mode = msg["params"]["value"]
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"configOptions": opts()}}
    elif m == "session/prompt":
        resp = {"jsonrpc": "2.0", "id": rid, "result": {"stopReason": "end_turn"}}
    else:
        continue
    sys.stdout.write(json.dumps(resp) + "\n")
    sys.stdout.flush()
"#,
    )
    .unwrap();

    let toml = format!(
        "[[agent]]\nname = \"fake_mode\"\ncommand = \"/usr/bin/python3\"\nargs = [{:?}, {:?}]\nenv = []\n",
        script.display().to_string(),
        log.display().to_string(),
    );
    fs::write(home.join("agents.toml"), &toml).unwrap();
    let hash = crate::approval::agent_status(&home, "fake_mode")
        .unwrap()
        .hash;
    crate::approval::grant_agent(&home, "fake_mode", &hash).unwrap();

    let wait_ready = |core: &mut Sessions, id: &str, expect_mode: &str| {
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            core.tick().unwrap();
            let s = core.session_of(id).unwrap();
            if s.agent_session_id.is_some() && s.ran_mode.as_deref() == Some(expect_mode) {
                return s;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let s = core.session_of(id).unwrap();
        let logged = fs::read_to_string(&log).unwrap_or_default();
        panic!(
            "session {id} did not settle (expected {expect_mode:?}): state={:?} sid={:?} ran={:?} problem={:?} log={logged}",
            s.state, s.agent_session_id, s.ran_mode, s.problem
        );
    };

    let make_start = |with_model: bool| StartSession {
        kind: AgentKind::Acp,
        project: proj.clone(),
        worktree: false,
        label: "lead".into(),
        args: vec!["fake_mode".into()],
        model: with_model.then(|| "gemini-4-neon".into()),
        effort: with_model.then(|| "high".into()),
        resume: None,
        account: None,
    };

    // 1) Owner start with default agents.permission (FullAccess) switches mode -> yolo before prompt.
    let mut core = Sessions::open(&home).unwrap();
    let launch = core
        .launch(make_start(true))
        .owner_start()
        .prepare()
        .unwrap();
    let s1 = core.start(&launch).unwrap();
    core.prompt_as_user(&s1.id, "hi".into()).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        core.tick().unwrap();
        let s = core.session_of(&s1.id).unwrap();
        if !s.send_log.is_empty() && core.seat_idle(&s1.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let settled = wait_ready(&mut core, &s1.id, "bypass permissions");
    assert_eq!(settled.ran_mode.as_deref(), Some("bypass permissions"));
    let s1_log = fs::read_to_string(&log).unwrap();
    assert!(
        s1_log.find("session/prompt").unwrap() > s1_log.rfind("session/set_config_option").unwrap(),
        "prompt must wait until mode is set: {s1_log}"
    );
    core.close(&s1.id, true, true).unwrap();

    // 2) Owner start with read_only = true stays clamped at Ask (default), never widens to yolo.
    let _ = fs::remove_file(&log);
    let mut ro_start = make_start(true);
    ro_start.args.push(crate::api::READ_ONLY_ARG.into());
    let launch_ro = core.launch(ro_start).owner_start().prepare().unwrap();
    let s2 = core.start(&launch_ro).unwrap();
    let settled_ro = wait_ready(&mut core, &s2.id, "manual");
    assert_eq!(settled_ro.ran_mode.as_deref(), Some("manual"));
    let ro_log = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !ro_log.contains("\"yolo\""),
        "read-only seat must never set yolo: {ro_log}"
    );
    core.close(&s2.id, true, true).unwrap();

    // 3) Non-owner start (child / internal) stays clamped at Ask even when default is FullAccess.
    let _ = fs::remove_file(&log);
    let launch_child = core.launch(make_start(false)).prepare().unwrap();
    let s_child = core.start(&launch_child).unwrap();
    let settled_child = wait_ready(&mut core, &s_child.id, "manual");
    assert_eq!(settled_child.ran_mode.as_deref(), Some("manual"));
    let child_log = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        !child_log.contains("\"yolo\""),
        "non-owner seat must never set yolo: {child_log}"
    );
    core.close(&s_child.id, true, true).unwrap();

    // 4) Owner start with agents.permission.fake_mode = accept_edits sets auto_edit and refuses yolo.
    let _ = fs::remove_file(&log);
    let mut features = BTreeMap::new();
    features.insert(
        crate::agent_permission::FEATURE_KEY.into(),
        json!({"fake_mode": PermissionChoice::AcceptEdits}),
    );
    let patch = crate::api::LifetimePatch {
        features: Some(features),
        ..Default::default()
    };
    core.quit_settings(patch).unwrap();
    let launch_edits = core
        .launch(make_start(true))
        .owner_start()
        .prepare()
        .unwrap();
    let s3 = core.start(&launch_edits).unwrap();
    let settled_edits = wait_ready(&mut core, &s3.id, "accept edits");
    assert_eq!(settled_edits.ran_mode.as_deref(), Some("accept edits"));
    let edits_log = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        edits_log.contains("\"auto_edit\""),
        "expected auto_edit: {edits_log}"
    );
    assert!(
        !edits_log.contains("\"yolo\""),
        "must not exceed AcceptEdits: {edits_log}"
    );
    core.close(&s3.id, true, true).unwrap();
}
