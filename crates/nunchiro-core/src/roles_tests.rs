use super::*;
use nunchiro_vocab::{Billing, Harness, Maker, PoolId, RouteStamp};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct OldStored {
    version: u32,
    roles: Vec<OldRole>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct OldRole {
    name: String,
    job: String,
    kind: AgentKind,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    writes: bool,
}

fn temp_home(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("roles-open-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn an_older_build_reads_the_new_roles_file() {
    let home = temp_home("v1-compat");
    let roles = Roles::open(&home);
    let listed = roles.list().unwrap();
    let names: Vec<&str> = listed.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Builder", "Reviewer", "Lead", "Scout"]);

    let raw = std::fs::read(home.join("roles.json")).unwrap();
    let old: OldStored = serde_json::from_slice(&raw).expect("v1 build reads new roles.json");
    assert_eq!(old.version, 1);
    assert_eq!(old.roles.len(), 4);
    assert_eq!(old.roles[0].name, "Builder");
    assert_eq!(old.roles[1].name, "Reviewer");
    assert_eq!(old.roles[2].name, "Lead");
    assert_eq!(old.roles[3].name, "Scout");

    let doc: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    let arr = doc["roles"].as_array().unwrap();
    assert_eq!(arr[1]["verdict"], serde_json::json!(true));
    assert_eq!(arr[2]["coordinates"], serde_json::json!(true));
    assert_eq!(arr[3]["level"], serde_json::json!("light"));
    let _ = std::fs::remove_dir_all(&home);
}

fn one_skill(name: &str) -> RoleSkills {
    RoleSkills {
        always: vec![crate::library::role_skills::RolePin {
            name: name.into(),
            sha256: "a".repeat(64),
        }],
        when_needed: vec![],
    }
}

#[test]
fn an_older_build_reads_roles_with_skills() {
    let home = temp_home("skills-compat");
    let roles = Roles::open(&home);
    roles.list().unwrap();
    let without = std::fs::read_to_string(home.join("roles.json")).unwrap();
    assert!(!without.contains("skills"), "no list, no key: {without}");
    let builder = roles
        .set_skills("builder", one_skill("first"), &RoleSkills::default())
        .unwrap();
    assert_eq!(builder.skills, one_skill("first"));
    let raw = std::fs::read(home.join("roles.json")).unwrap();
    let old: OldStored = serde_json::from_slice(&raw).expect("an older build reads the lists");
    assert_eq!(old.roles.len(), 4);
    let doc: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(doc["roles"][0]["skills_always"][0]["name"], "first");
    assert_eq!(doc["version"], 1);
    // The lists taken off again: the file is as it was.
    roles
        .set_skills("Builder", RoleSkills::default(), &one_skill("first"))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(home.join("roles.json")).unwrap(),
        without
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_older_save_keeps_the_lists() {
    let home = temp_home("skills-save");
    let roles = Roles::open(&home);
    let plain = roles.get("builder").unwrap();
    roles
        .set_skills("builder", one_skill("first"), &RoleSkills::default())
        .unwrap();
    roles.save(plain.clone()).unwrap();
    assert_eq!(roles.get("builder").unwrap().skills, one_skill("first"));
    // Nor does a save put a list on a role: only `set_skills` does.
    let other = Role {
        id: None,
        name: "Other".into(),
        skills: one_skill("smuggled"),
        ..plain
    };
    roles.save(other).unwrap();
    assert!(roles.get("other").unwrap().skills.is_empty());
    assert_eq!(
        roles.set_skills("builder", one_skill("second"), &RoleSkills::default()),
        Err("the skills of this role changed while you chose; look at them again".into())
    );
    assert_eq!(roles.get("builder").unwrap().skills, one_skill("first"));
    let many = RoleSkills {
        always: vec![one_skill("x").always.remove(0); 4],
        when_needed: vec![],
    };
    assert_eq!(
        roles.set_skills("builder", many, &one_skill("first")),
        Err("a role can carry 3 skills \"always\" and 8 \"when needed\"".into())
    );
    assert!(
        roles
            .set_skills("nobody", one_skill("x"), &RoleSkills::default())
            .is_err()
    );
    roles.remove("builder").unwrap();
    assert!(roles.get("builder").is_none());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_removed_seed_role_is_not_seeded_again() {
    let home = temp_home("no-reseed");
    let roles = Roles::open(&home);
    let initial = roles.list().unwrap();
    assert!(initial.iter().any(|r| r.name == "Scout"));

    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.join("roles.seeded.json")).unwrap()).unwrap();
    let seeded = marker["seeded"]
        .as_array()
        .expect("roles.seeded.json seeded array written");
    assert!(seeded.iter().any(|v| v == "scout"));

    let after = roles.remove("Scout").unwrap();
    assert!(!after.iter().any(|r| r.name == "Scout"));

    // Simulate an older build rewriting roles.json (dropping new fields) without touching roles.seeded.json.
    let stripped = serde_json::json!({
        "version": 1,
        "roles": after.iter().map(|r| serde_json::json!({
            "name": r.name,
            "job": r.job,
            "kind": r.kind,
            "writes": r.writes,
        })).collect::<Vec<_>>()
    });
    std::fs::write(home.join("roles.json"), stripped.to_string()).unwrap();

    let reloaded = roles.list().unwrap();
    assert!(
        !reloaded.iter().any(|r| r.name == "Scout"),
        "removed seed role must not be re-seeded"
    );
    assert!(
        reloaded
            .iter()
            .find(|r| r.name == "Reviewer")
            .is_some_and(|r| r.verdict),
        "legacy Reviewer row without verdict key reads as verdict: true"
    );

    // Even if roles.json is deleted, the marker in roles.seeded.json prevents resurrection.
    std::fs::remove_file(home.join("roles.json")).unwrap();
    let empty = roles.list().unwrap();
    assert!(
        empty.is_empty(),
        "marker in roles.seeded.json prevents re-seeding after file removal"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn verdict_on_writing_role_is_refused() {
    let raw = serde_json::json!({
        "name": "Bad reviewer",
        "job": "Writes code and tries to pass review.",
        "kind": "claude",
        "writes": true,
        "verdict": true
    });
    let role: Role = serde_json::from_value(raw).unwrap();
    let err = checked(role).expect_err("verdict && writes must be refused");
    assert!(
        err.contains("verdict") || err.contains("writing"),
        "unexpected error: {err}"
    );
}

#[test]
fn role_validation_checks_agent_id_tags_and_limit() {
    let home = temp_home("validation");
    let roles = Roles::open(&home);

    let base = Role {
        id: Some("sec-audit".into()),
        name: "Security audit".into(),
        job: "Audit security boundaries.".into(),
        kind: AgentKind::Claude,
        agent: None,
        model: None,
        effort: None,
        writes: false,
        verdict: false,
        coordinates: false,
        route: RouteRule::Pinned,
        level: Some(Level::Deep),
        tags: vec!["security".into(), "review".into()],
        skills: RoleSkills::default(),
    };
    assert!(checked(base.clone()).is_ok());

    // verdict && coordinates is refused
    assert!(
        checked(Role {
            verdict: true,
            coordinates: true,
            ..base.clone()
        })
        .is_err()
    );
    // ACP requires valid agent; non-ACP refuses agent
    assert!(
        checked(Role {
            kind: AgentKind::Acp,
            agent: None,
            ..base.clone()
        })
        .is_err()
    );
    assert!(
        checked(Role {
            kind: AgentKind::Acp,
            agent: Some("Bad Agent".into()),
            ..base.clone()
        })
        .is_err()
    );
    assert!(
        checked(Role {
            kind: AgentKind::Claude,
            agent: Some("antigravity".into()),
            ..base.clone()
        })
        .is_err()
    );
    // invalid id and invalid/excess tags are refused
    assert!(
        checked(Role {
            id: Some("Bad ID".into()),
            ..base.clone()
        })
        .is_err()
    );
    assert!(
        checked(Role {
            tags: (0..9).map(|i| format!("tag{i}")).collect(),
            ..base.clone()
        })
        .is_err()
    );
    assert!(
        checked(Role {
            tags: vec!["Uppercase".into()],
            ..base.clone()
        })
        .is_err()
    );
    assert!(
        checked(Role {
            tags: vec!["a".repeat(25)],
            ..base.clone()
        })
        .is_err()
    );

    // Duplicate id across different role names is refused
    roles.save(base.clone()).unwrap();
    let dup = Role {
        name: "Another audit".into(),
        ..base.clone()
    };
    assert!(roles.save(dup).is_err());

    // ROLES_MAX is raised past 30 (to 200)
    for i in 0..35 {
        roles
            .save(Role {
                id: Some(format!("custom-{i}")),
                name: format!("Custom {i}"),
                ..base.clone()
            })
            .unwrap();
    }
    assert!(roles.list().unwrap().len() >= 40);

    // RouteStamp JSON round-trip check
    let stamp = RouteStamp {
        harness: Harness("codex".into()),
        maker: Maker("openai".into()),
        pool: PoolId("codex:own".into()),
        billing: Billing::Plan,
        model: Some("model-alpha".into()),
        effort: Some("high".into()),
        level: Some("deep".into()),
        machine: "local".into(),
        bot: None,
        bot_rev: None,
        rule: "cross_maker".into(),
        why: "other maker than the builder".into(),
        style: "balanced".into(),
        at_ms: 99,
        work: None,
        row: None,
        protected: None,
        maker_seen: None,
    };
    let encoded = serde_json::to_string(&stamp).unwrap();
    for absent in ["bot", "work", "row", "protected"] {
        assert!(!encoded.contains(&format!("\"{absent}\"")), "{encoded}");
    }
    assert_eq!(serde_json::from_str::<RouteStamp>(&encoded).unwrap(), stamp);

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn explicit_verdict_false_on_reviewer_survives_reload() {
    let home = temp_home("verdict-false-reviewer");
    let roles = Roles::open(&home);
    let _ = roles.list().unwrap();

    let mut reviewer = roles.get("reviewer").unwrap();
    assert!(!reviewer.writes);
    assert!(reviewer.verdict);
    reviewer.verdict = false;
    roles.save(reviewer).unwrap();

    let reloaded = Roles::open(&home).get("reviewer").unwrap();
    assert!(
        !reloaded.writes && !reloaded.verdict,
        "explicit verdict: false on read-only Reviewer must survive reload"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn seed_marker_lives_outside_settings_json_and_survives_roles_rewrite() {
    let home = temp_home("seed-marker-file");
    let roles = Roles::open(&home);
    let initial = roles.list().unwrap();
    assert!(initial.iter().any(|r| r.name == "Scout"));
    assert!(
        !home.join("settings.json").exists(),
        "roles seeding must not create or mutate settings.json"
    );

    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.join("roles.seeded.json")).unwrap()).unwrap();
    assert_eq!(marker["version"], serde_json::json!(1));
    assert!(
        marker["seeded"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "scout")),
        "roles.seeded.json must record seeded presets"
    );

    let after = roles.remove("Scout").unwrap();
    assert!(!after.iter().any(|r| r.name == "Scout"));

    // Simulate an older build rewriting roles.json without new fields.
    let stripped = serde_json::json!({
        "version": 1,
        "roles": after.iter().map(|r| serde_json::json!({
            "name": r.name,
            "job": r.job,
            "kind": r.kind,
            "writes": r.writes,
        })).collect::<Vec<_>>()
    });
    std::fs::write(home.join("roles.json"), stripped.to_string()).unwrap();

    let reloaded = roles.list().unwrap();
    assert!(
        !reloaded.iter().any(|r| r.name == "Scout"),
        "removed seed role must not resurrect after older-build roles.json rewrite"
    );

    // Marker write failures must propagate on remove (never silently discarded).
    std::fs::remove_file(home.join("roles.seeded.json")).unwrap();
    std::fs::create_dir(home.join("roles.seeded.json")).unwrap();
    assert!(
        roles.remove("Lead").is_err(),
        "remove must propagate roles.seeded.json write failure"
    );
    let _ = std::fs::remove_dir_all(&home);
}
