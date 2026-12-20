use super::*;
use std::sync::Mutex;

fn temp_home(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("staff-open-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

#[test]
fn an_acp_role_reads_its_own_level_row_not_codex() {
    let home = temp_home("acp-level");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({
            "features": {
                "roles.seeded": ["builder", "reviewer", "lead", "scout"],
                crate::team::LEVELS_KEY: {
                    "codex": {
                        "standard": { "model": "gpt-codex-wrong", "effort": "low" }
                    },
                    "acp:antigravity": {
                        "standard": { "model": "gemini-pro-acp", "effort": "high" }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    std::fs::write(
        home.join("roles.json"),
        serde_json::json!({
            "version": 1,
            "roles": [{
                "id": "agy-reviewer",
                "name": "Agy reviewer",
                "job": "Reviews changes with Antigravity.",
                "kind": "acp",
                "agent": "antigravity",
                "writes": false,
                "verdict": true
            }]
        })
        .to_string(),
    )
    .unwrap();

    let sessions = Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let (task, _) = Ledger::open(&home)
        .make(&proj, None, "Check ACP level", &[], false, 1)
        .unwrap();

    let reply = staff_plan(
        &sessions,
        &home,
        &task,
        "Agy reviewer",
        None,
        None,
        None,
        None,
        None,
        StaffFor::Request(None),
    )
    .expect("staff_plan succeeds for ACP role");

    let crate::api::Reply::Staff { session, .. } = reply else {
        panic!("expected Reply::Staff, got {reply:?}");
    };
    assert_eq!(session.kind, crate::api::AgentKind::Acp);
    assert_eq!(
        session.model.as_deref(),
        Some("gemini-pro-acp"),
        "ACP role must read acp:antigravity level row, not codex"
    );
    assert_eq!(
        session.effort.as_deref(),
        Some("high"),
        "ACP role must read acp:antigravity effort, not codex"
    );
    assert_eq!(
        session.args.first().map(String::as_str),
        Some("antigravity"),
        "ACP role launch args must start with its agent name"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_coordinating_role_is_not_staffed_on_a_task() {
    let home = temp_home("coord-refused");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({
            "features": {
                "roles.seeded": ["builder", "reviewer", "lead", "scout"]
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        home.join("roles.json"),
        serde_json::json!({
            "version": 1,
            "roles": [{
                "id": "lead",
                "name": "Lead",
                "job": "Coordinates the place.",
                "kind": "claude",
                "writes": true,
                "coordinates": true
            }]
        })
        .to_string(),
    )
    .unwrap();

    let sessions = Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let (task, _) = Ledger::open(&home)
        .make(&proj, None, "Staff lead task", &[], false, 1)
        .unwrap();

    let err = staff_plan(
        &sessions,
        &home,
        &task,
        "Lead",
        None,
        None,
        None,
        None,
        None,
        StaffFor::Request(None),
    )
    .expect_err("coordinating role must not be staffed on a task");
    assert!(
        err.contains("coordinates a place") && err.contains("nunchiro team open"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
