use nunchiro_vocab::{
    AccessRow, AgentAccess, BrowserAccess, HandsAccess, HomeLockedAccess, OwnerAccess, PeerAccess,
    RouteKind, TokenAccess,
};
use nunchiro_wire::{ROLE_SKILL_ALL_OPS, RolePin, RoleSkillReq, RoleSkills};

fn all() -> Vec<RoleSkillReq> {
    let lists = RoleSkills {
        always: vec![RolePin {
            name: "first".into(),
            sha256: "ab".repeat(32),
        }],
        when_needed: vec![],
    };
    vec![
        RoleSkillReq::RoleSkillRead {
            name: "first".into(),
            file: Some("more.md".into()),
        },
        RoleSkillReq::RoleSkills {
            operation: "set".into(),
            role: "builder".into(),
            skills: Some(lists.clone()),
            seen: lists,
        },
    ]
}

#[test]
fn role_skill_requests_round_trip_and_refuse_what_they_do_not_know() {
    let ops: Vec<&str> = all().iter().map(RoleSkillReq::op_name).collect();
    assert_eq!(ops, ROLE_SKILL_ALL_OPS);
    for req in all() {
        let json = serde_json::to_string(&req).unwrap();
        assert_eq!(serde_json::from_str::<RoleSkillReq>(&json).unwrap(), req);
        let extra = json.replacen('{', r#"{"extra":1,"#, 1);
        assert!(serde_json::from_str::<RoleSkillReq>(&extra).is_err());
    }
    let short = r#"{"op":"role_skills","operation":"preview","role":"builder"}"#;
    assert_eq!(
        serde_json::from_str::<RoleSkillReq>(short).unwrap(),
        RoleSkillReq::RoleSkills {
            operation: "preview".into(),
            role: "builder".into(),
            skills: None,
            seen: RoleSkills::default(),
        }
    );
    let err = serde_json::from_str::<RoleSkillReq>(r#"{"op":"role_nope"}"#).unwrap_err();
    assert!(
        err.to_string()
            .contains("unknown variant `role_nope`, expected `role_skill_read` or `role_skills`"),
        "{err}"
    );
}

/// The window alone chooses; a session on this Mac only reads. Nobody else gets in.
#[test]
fn only_the_window_sets_the_skills_of_a_role() {
    let rows: Vec<AccessRow> = all().iter().map(RoleSkillReq::access).collect();
    assert_eq!(rows[0].agent_session, AgentAccess::AllowWithCheck);
    assert_eq!(rows[1].agent_session, AgentAccess::Deny);
    assert_eq!(rows[1].owner, OwnerAccess::WindowOnly);
    for row in rows {
        assert_eq!(row.token_session, TokenAccess::Never);
        assert_eq!(row.home_locked, HomeLockedAccess::Deny);
        assert_eq!(row.paired_browser, BrowserAccess::Deny);
        assert_eq!(row.peer_machine, PeerAccess::LocalOnly);
        assert_eq!(row.hands, HandsAccess::Deny);
        assert_eq!(row.route, RouteKind::LocalOnly);
    }
}
