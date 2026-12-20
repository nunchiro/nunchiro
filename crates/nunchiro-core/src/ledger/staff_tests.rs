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
        home.join("roles.seeded.json"),
        serde_json::json!({
            "version": 1,
            "seeded": ["builder", "reviewer", "lead", "scout"]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        home.join("settings.json"),
        serde_json::json!({
            "features": {
                crate::team::LEVELS_KEY: {
                    "codex": {
                        "standard": { "model": "model-light", "effort": "low" }
                    },
                    "acp:antigravity": {
                        "standard": { "model": "model-deep", "effort": "high" }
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
    .expect_err("an ACP model list alone is not proof of plan billing");
    assert!(reply.contains("Agy reviewer"));
    let preview = launch_plan::explain(&sessions, &home, &task, "Agy reviewer", None).unwrap();
    let candidate = preview["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["harness"] == "acp:antigravity")
        .unwrap();
    assert_eq!(candidate["model"], "model-deep");
    assert_eq!(candidate["effort"], "high");
    assert!(
        candidate["codes"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("overflow_off"))
    );
    let role = staff_role(&home, "Agy reviewer", None, None).unwrap();
    let args = staff_args(&home, &Ledger::open(&home), &task, &role);
    assert_eq!(args.first().map(String::as_str), Some("antigravity"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_coordinating_role_is_not_staffed_on_a_task() {
    let home = temp_home("coord-refused");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    std::fs::write(
        home.join("roles.seeded.json"),
        serde_json::json!({
            "version": 1,
            "seeded": ["builder", "reviewer", "lead", "scout"]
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

#[test]
fn legacy_acp_role_without_agent_loads_list_and_fails_closed_at_staff() {
    let home = temp_home("legacy-acp-no-agent");
    let proj = home.join("repo");
    std::fs::create_dir_all(&proj).unwrap();

    std::fs::write(
        home.join("roles.json"),
        serde_json::json!({
            "version": 1,
            "roles": [
                {
                    "name": "Builder",
                    "job": "Builds tasks.",
                    "kind": "claude",
                    "writes": true
                },
                {
                    "name": "Legacy ACP",
                    "job": "Older ACP preset saved before agent field existed.",
                    "kind": "acp",
                    "writes": false
                }
            ]
        })
        .to_string(),
    )
    .unwrap();

    let roles = crate::roles::Roles::open(&home);
    let listed = roles
        .list()
        .expect("legacy ACP row without agent must not brick roles.json");
    let legacy = listed
        .iter()
        .find(|r| r.name == "Legacy ACP")
        .expect("legacy ACP role should be present in list");
    assert_eq!(legacy.kind, crate::api::AgentKind::Acp);
    assert_eq!(legacy.agent, None);
    assert!(roles.get("Builder").is_some(), "unaffected roles load");

    let sessions = Mutex::new(crate::sessions::Sessions::open(&home).unwrap());
    let (task, _) = Ledger::open(&home)
        .make(&proj, None, "Staff legacy ACP", &[], false, 1)
        .unwrap();

    let err = staff_plan(
        &sessions,
        &home,
        &task,
        "Legacy ACP",
        None,
        None,
        None,
        None,
        None,
        StaffFor::Request(None),
    )
    .expect_err("staffing an ACP role without an agent must fail closed");
    assert!(
        err.contains("ACP") && err.contains("agent"),
        "unexpected error: {err}"
    );

    let after = roles
        .remove("Legacy ACP")
        .expect("user can remove legacy ACP row");
    assert!(!after.iter().any(|r| r.name == "Legacy ACP"));
    let _ = std::fs::remove_dir_all(&home);
}
