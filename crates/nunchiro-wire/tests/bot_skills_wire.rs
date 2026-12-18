use nunchiro_vocab::{AgentAccess, BrowserAccess, HandsAccess, PeerAccess, RouteKind, TokenAccess};
use nunchiro_wire::{
    AttachedBotSkill, BOT_SKILL_ALL_OPS, BotSkillReply, BotSkillReq, DisabledGlobalSkill,
    LocalSkillCandidate, LocalSkillSource, SkillAttachMode,
};

#[test]
fn bot_skill_req_roundtrip_and_strict_owner_only_access() {
    let cases = vec![
        BotSkillReq::BotSkillsList {
            bot_id: "bot-1".into(),
        },
        BotSkillReq::BotLocalSkillsScan {
            bot_id: Some("bot-1".into()),
        },
        BotSkillReq::BotLocalSkillsScan { bot_id: None },
        BotSkillReq::BotSkillAttach {
            bot_id: "bot-1".into(),
            source_kind: LocalSkillSource::Claude,
            name: "daily-triage".into(),
            mode: SkillAttachMode::MoveGlobal,
        },
        BotSkillReq::BotSkillRemove {
            bot_id: "bot-1".into(),
            name: "daily-triage".into(),
            restore_global: true,
        },
        BotSkillReq::BotSkillRestoreGlobal {
            source_kind: LocalSkillSource::Agents,
            name: "release-notes".into(),
            bot_id: Some("bot-1".into()),
        },
    ];

    for req in cases {
        let json = serde_json::to_string(&req).unwrap();
        let back: BotSkillReq = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);
        assert!(BOT_SKILL_ALL_OPS.contains(&req.op_name()));

        let row = req.access();
        assert_eq!(row.agent_session, AgentAccess::Deny);
        assert_eq!(row.token_session, TokenAccess::Never);
        assert_eq!(row.paired_browser, BrowserAccess::Deny);
        assert_eq!(row.peer_machine, PeerAccess::LocalOnly);
        assert_eq!(row.hands, HandsAccess::Deny);
        assert_eq!(row.route, RouteKind::LocalOnly);
    }

    assert!(serde_json::from_str::<BotSkillReq>(r#"{"op":"bot_skill_nope"}"#).is_err());
    assert!(
        serde_json::from_str::<BotSkillReq>(r#"{"op":"bot_skills_list","bot_id":"b","extra":1}"#)
            .is_err()
    );
}

#[test]
fn bot_skill_reply_roundtrip() {
    let sample_disabled = DisabledGlobalSkill {
        source_kind: LocalSkillSource::Claude,
        name: "daily-triage".into(),
        display_path: "~/.claude/skills/daily-triage".into(),
        attached_bots: vec!["bot-1".into()],
        moved_at_ms: 1_700_000_000_000,
    };
    let replies = vec![
        BotSkillReply::BotSkills {
            bot_id: "bot-1".into(),
            skills: vec![AttachedBotSkill {
                name: "daily-triage".into(),
                bytes: 512,
                description: "Summarize PRs.".into(),
                moved_from: Some(LocalSkillSource::Claude),
                moved_from_path: Some("~/.claude/skills/daily-triage".into()),
                can_restore_global: true,
            }],
            max_skills: 12,
            disabled_globals: vec![sample_disabled.clone()],
        },
        BotSkillReply::BotLocalSkills {
            skills: vec![LocalSkillCandidate {
                name: "release-notes".into(),
                source_kind: LocalSkillSource::Agents,
                display_path: "~/.agents/skills/release-notes".into(),
                bytes: 420,
                description: "Draft release notes.".into(),
                is_symlink: true,
                already_attached: false,
                extra_files_count: 2,
                ineligible_reason: None,
            }],
            disabled_globals: vec![sample_disabled],
        },
        BotSkillReply::BotSkillRestored {
            source_kind: LocalSkillSource::Agents,
            name: "release-notes".into(),
            restored_path: "~/.agents/skills/release-notes".into(),
            skills: Some(vec![]),
            disabled_globals: vec![],
        },
    ];
    for reply in replies {
        let json = serde_json::to_string(&reply).unwrap();
        let back: BotSkillReply = serde_json::from_str(&json).unwrap();
        assert_eq!(back, reply);
    }
}
