use super::*;
use crate::api::AgentKind;
use crate::team::{Team, Teammate};
use nunchiro_wire::{LocalSkillSource, SkillAttachMode};

struct Harness {
    root: PathBuf,
    nunchiro_home: PathBuf,
    user_home: PathBuf,
    bot_id: String,
    bot_b_id: String,
}

fn make_teammate(name: &str, job: &str) -> Teammate {
    Teammate {
        id: String::new(),
        name: name.into(),
        job: job.into(),
        kind: AgentKind::Claude,
        model: None,
        effort: None,
        project: None,
        lead: false,
        level: None,
        level_max: None,
        next_level: None,
        agent: None,
    }
}

impl Harness {
    fn new(tag: &str) -> Self {
        let id = store::new_id().unwrap();
        let short = &id[..id.len().min(8)];
        let root = std::env::temp_dir().join(format!("nh-bsk-{tag}-{short}"));
        let _ = fs::remove_dir_all(&root);
        let nunchiro_home = root.join("nunchiro");
        let user_home = root.join("user");
        fs::create_dir_all(&nunchiro_home).unwrap();
        fs::create_dir_all(&user_home).unwrap();
        let team = Team::open(&nunchiro_home);
        let list = team
            .save(None, make_teammate("Scout", "Triages issues."))
            .unwrap();
        let bot_id = list[0].id.clone();
        let list2 = team
            .save(None, make_teammate("Helper", "Reviews docs."))
            .unwrap();
        let bot_b_id = list2.iter().find(|m| m.id != bot_id).unwrap().id.clone();
        Self {
            root,
            nunchiro_home,
            user_home,
            bot_id,
            bot_b_id,
        }
    }

    fn write_skill_dir(&self, source: LocalSkillSource, name: &str, body: &str) -> PathBuf {
        let dir = source_root(&self.nunchiro_home, &self.user_home, source).join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), body).unwrap();
        dir
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn valid_skill_md(name: &str, desc: &str) -> String {
    format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\n\nFollow these steps.\n")
}

#[test]
fn bot_skill_scan_and_copy_attach_keeps_global_intact() {
    let h = Harness::new("copy");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "daily-triage",
        &valid_skill_md("daily-triage", "Summarize open PRs and CI status."),
    );

    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert_eq!(scanned.len(), 1);
    let cand = &scanned[0];
    assert_eq!(cand.name, "daily-triage");
    assert_eq!(cand.source_kind, LocalSkillSource::Claude);
    assert_eq!(cand.display_path, "~/.claude/skills/daily-triage");
    assert_eq!(cand.description, "Summarize open PRs and CI status.");
    assert!(!cand.is_symlink);
    assert!(!cand.already_attached);
    assert!(cand.ineligible_reason.is_none());

    let attached = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "daily-triage",
        SkillAttachMode::Copy,
    )
    .unwrap();
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].name, "daily-triage");
    assert_eq!(attached[0].moved_from, None);
    assert!(!attached[0].can_restore_global);

    // Original global skill stays untouched in Copy mode.
    assert!(src_dir.join("SKILL.md").is_file());
    assert!(has_bot_skill(
        &h.nunchiro_home.join("team"),
        &h.bot_id,
        "daily-triage"
    ));

    // Re-scanning marks it already_attached.
    let rescanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert!(rescanned[0].already_attached);
}

#[test]
fn bot_skill_symlink_move_and_restore_preserves_target() {
    let h = Harness::new("symmove");
    let real_target = h.root.join("synced-repo").join("code-audit");
    fs::create_dir_all(&real_target).unwrap();
    fs::write(
        real_target.join("SKILL.md"),
        valid_skill_md("code-audit", "Audit diffs carefully."),
    )
    .unwrap();

    let claude_skills = h.user_home.join(".claude").join("skills");
    fs::create_dir_all(&claude_skills).unwrap();
    let link_path = claude_skills.join("code-audit");
    std::os::unix::fs::symlink(&real_target, &link_path).unwrap();

    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert_eq!(scanned.len(), 1);
    assert!(scanned[0].is_symlink);
    assert_eq!(scanned[0].extra_files_count, 0);
    assert!(scanned[0].ineligible_reason.is_none());

    // Move to bot only: unlinks symlink after persisting backup metadata, never deletes target!
    let attached = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "code-audit",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].moved_from, Some(LocalSkillSource::Claude));
    assert!(attached[0].can_restore_global);
    assert!(fs::symlink_metadata(&link_path).is_err());
    assert!(real_target.join("SKILL.md").is_file());

    // Restoring recreates the exact symlink and clears the moved_from badge.
    let (restored_path, updated) = restore_global_skill(
        &h.nunchiro_home,
        &h.user_home,
        LocalSkillSource::Claude,
        "code-audit",
        Some(&h.bot_id),
    )
    .unwrap();
    assert_eq!(restored_path, "~/.claude/skills/code-audit");
    let sym_meta = fs::symlink_metadata(&link_path).unwrap();
    assert!(sym_meta.file_type().is_symlink());
    assert_eq!(fs::read_link(&link_path).unwrap(), real_target);
    let list = updated.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].moved_from, None);
    assert!(!list[0].can_restore_global);
}

#[test]
fn bot_skill_directory_move_and_remove_with_restore() {
    let h = Harness::new("dirmove");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "release-notes",
        &valid_skill_md("release-notes", "Draft release notes."),
    );

    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "release-notes",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Fail closed if destination already exists when trying to restore.
    fs::create_dir_all(&src_dir).unwrap();
    let conflict = restore_global_skill(
        &h.nunchiro_home,
        &h.user_home,
        LocalSkillSource::Agents,
        "release-notes",
        Some(&h.bot_id),
    );
    assert!(conflict.is_err());
    assert!(conflict.unwrap_err().contains("already exists"));
    fs::remove_dir_all(&src_dir).unwrap();

    // Remove with restore_global=true removes bot skill and restores original dir.
    let remaining = remove_bot_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        "release-notes",
        true,
    )
    .unwrap();
    assert!(remaining.is_empty());
    assert!(!has_bot_skill(
        &h.nunchiro_home.join("team"),
        &h.bot_id,
        "release-notes"
    ));
    assert!(src_dir.join("SKILL.md").is_file());
}

#[test]
fn bot_skill_move_failure_rolls_back_bot_write() {
    let h = Harness::new("rollback");
    h.write_skill_dir(
        LocalSkillSource::Codex,
        "deploy-check",
        &valid_skill_md("deploy-check", "Check deploy readiness."),
    );

    // Plant an existing backup slot so disable_global_entry fails closed; or make source parent
    // read-only so rename fails AFTER write_skill succeeds.
    let codex_skills = h.user_home.join(".codex").join("skills");
    let orig_perms = fs::metadata(&codex_skills).unwrap().permissions();
    let mut ro = orig_perms.clone();
    std::os::unix::fs::PermissionsExt::set_mode(&mut ro, 0o500);
    fs::set_permissions(&codex_skills, ro).unwrap();

    let res = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Codex,
        "deploy-check",
        SkillAttachMode::MoveGlobal,
    );

    fs::set_permissions(&codex_skills, orig_perms).unwrap();
    assert!(res.is_err(), "move from read-only global dir must fail");
    assert!(
        !has_bot_skill(&h.nunchiro_home.join("team"), &h.bot_id, "deploy-check"),
        "failed move must roll back bot skill write"
    );
    assert!(
        !h.nunchiro_home
            .join("team")
            .join(&h.bot_id)
            .join("skills")
            .exists(),
        "rollback must remove newly created skills dir"
    );
    assert!(
        codex_skills.join("deploy-check").join("SKILL.md").is_file(),
        "original global skill remains intact"
    );
}

#[test]
fn bot_skill_remove_restore_restores_global_when_other_bot_has_copy() {
    let h = Harness::new("shared");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "foo",
        &valid_skill_md("foo", "Shared across bots."),
    );
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_b_id,
        LocalSkillSource::Agents,
        "foo",
        SkillAttachMode::Copy,
    )
    .unwrap();
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "foo",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Bot B has its own independent copy, so Remove & restore on Bot A must restore agents/foo
    // to global while removing Bot A's copy and leaving Bot B's copy intact.
    let remaining =
        remove_bot_skill(&h.nunchiro_home, &h.user_home, &h.bot_id, "foo", true).unwrap();
    assert!(remaining.is_empty());
    assert!(
        src_dir.join("SKILL.md").is_file(),
        "agents/foo must be restored to global when Bot A runs Remove & restore"
    );
    assert!(
        !has_bot_skill(&h.nunchiro_home.join("team"), &h.bot_id, "foo"),
        "Bot A's copy must be removed"
    );
    assert!(
        has_bot_skill(&h.nunchiro_home.join("team"), &h.bot_b_id, "foo"),
        "Bot B's independent copy must remain intact"
    );
    assert!(
        list_disabled_global_skills(&h.nunchiro_home, Some(&h.user_home))
            .unwrap()
            .is_empty(),
        "backup must be cleared after restore"
    );
}

#[test]
fn bot_skill_security_rejects_traversal_secrets_oversized_and_invalid() {
    let h = Harness::new("sec");
    // 1. Path traversal / reserved names
    for bad in ["../escape", "a/b", "..", ".", "nunchiro", "team"] {
        let err = attach_local_skill(
            &h.nunchiro_home,
            &h.user_home,
            &h.bot_id,
            LocalSkillSource::Claude,
            bad,
            SkillAttachMode::Copy,
        )
        .unwrap_err();
        assert!(err.contains("invalid skill name"), "{bad}: {err}");
    }

    // 2. Secret in SKILL.md
    let secret_md = format!(
        "---\nname: leaky\ndescription: has key\n---\nUse key ghp_{} to auth.\n",
        "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8"
    );
    h.write_skill_dir(LocalSkillSource::Claude, "leaky", &secret_md);

    // 3. Oversized (> 32 KiB)
    let big_md = format!(
        "---\nname: huge\ndescription: big\n---\n{}\n",
        "x".repeat(MAX_SKILL_BYTES + 128)
    );
    h.write_skill_dir(LocalSkillSource::Claude, "huge", &big_md);

    // 4. Forbidden frontmatter key (allowed-tools)
    let bad_fm = "---\nname: unsafe-fm\ndescription: bad\nallowed-tools: Bash\n---\nHi\n";
    h.write_skill_dir(LocalSkillSource::Claude, "unsafe-fm", bad_fm);

    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert_eq!(scanned.len(), 3);
    let by_name = |n: &str| scanned.iter().find(|s| s.name == n).unwrap();

    let leaky = by_name("leaky");
    assert!(
        leaky
            .ineligible_reason
            .as_deref()
            .unwrap()
            .contains("secret")
    );
    assert!(leaky.description.is_empty(), "must not echo secret text");

    let huge = by_name("huge");
    assert!(
        huge.ineligible_reason
            .as_deref()
            .unwrap()
            .contains("too large")
    );

    let unsafe_fm = by_name("unsafe-fm");
    assert!(unsafe_fm.ineligible_reason.is_some());

    for bad in ["leaky", "huge", "unsafe-fm"] {
        assert!(
            attach_local_skill(
                &h.nunchiro_home,
                &h.user_home,
                &h.bot_id,
                LocalSkillSource::Claude,
                bad,
                SkillAttachMode::Copy,
            )
            .is_err(),
            "{bad} must be rejected on attach"
        );
    }
}

#[test]
fn bot_skill_enforces_max_limit_of_twelve() {
    let h = Harness::new("limit");
    for i in 0..=MAX_BOT_SKILLS {
        let name = format!("skill-{i:02}");
        h.write_skill_dir(
            LocalSkillSource::Nunchiro,
            &name,
            &valid_skill_md(&name, "Test skill"),
        );
    }
    for i in 0..MAX_BOT_SKILLS {
        let name = format!("skill-{i:02}");
        attach_local_skill(
            &h.nunchiro_home,
            &h.user_home,
            &h.bot_id,
            LocalSkillSource::Nunchiro,
            &name,
            SkillAttachMode::Copy,
        )
        .unwrap();
    }
    let err = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Nunchiro,
        &format!("skill-{MAX_BOT_SKILLS:02}"),
        SkillAttachMode::Copy,
    )
    .unwrap_err();
    assert!(err.contains("maximum"));
}

#[test]
fn bot_skill_remove_without_restore_exposes_backup_in_disabled_globals_and_restores() {
    let h = Harness::new("unstranded");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "move-then-drop",
        &valid_skill_md("move-then-drop", "Moved then removed without restore."),
    );
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "move-then-drop",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Remove with restore_global=false via handle_request; backup must remain listed in disabled_globals.
    let reply = handle_request(
        &h.nunchiro_home,
        &h.user_home,
        BotSkillReq::BotSkillRemove {
            bot_id: h.bot_id.clone(),
            name: "move-then-drop".into(),
            restore_global: false,
        },
    )
    .unwrap();
    match reply {
        BotSkillReply::BotSkills {
            skills,
            disabled_globals,
            ..
        } => {
            assert!(skills.is_empty());
            assert_eq!(disabled_globals.len(), 1);
            assert_eq!(disabled_globals[0].source_kind, LocalSkillSource::Claude);
            assert_eq!(disabled_globals[0].name, "move-then-drop");
            assert_eq!(
                disabled_globals[0].display_path,
                "~/.claude/skills/move-then-drop"
            );
            assert!(disabled_globals[0].attached_bots.is_empty());
            assert!(disabled_globals[0].moved_at_ms > 0);
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    // Restoring clears disabled_globals and restores the global skill directory.
    let restored = handle_request(
        &h.nunchiro_home,
        &h.user_home,
        BotSkillReq::BotSkillRestoreGlobal {
            source_kind: LocalSkillSource::Claude,
            name: "move-then-drop".into(),
            bot_id: Some(h.bot_id.clone()),
        },
    )
    .unwrap();
    match restored {
        BotSkillReply::BotSkillRestored {
            disabled_globals, ..
        } => assert!(disabled_globals.is_empty()),
        other => panic!("unexpected reply: {other:?}"),
    }
    assert!(src_dir.join("SKILL.md").is_file());
}

#[test]
fn bot_skill_remove_bot_deletion_scrubs_backup_attached_bots() {
    let h = Harness::new("botdel");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "orphan-backup",
        &valid_skill_md(
            "orphan-backup",
            "Single-file skill moved before bot deletion.",
        ),
    );
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "orphan-backup",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Delete the bot via Team::remove -> reach::remove_artifacts -> remove_in_team_dir.
    Team::open(&h.nunchiro_home).remove(&h.bot_id).unwrap();

    // Backup metadata must have bot_id scrubbed and appear in disabled_globals from any bot view.
    let backup = read_backup_at(&h.nunchiro_home, LocalSkillSource::Agents, "orphan-backup")
        .expect("backup must survive bot deletion");
    assert!(
        backup.attached_bots.is_empty(),
        "deleted bot id must be scrubbed from backup.attached_bots, got {:?}",
        backup.attached_bots
    );

    let list_reply = handle_request(
        &h.nunchiro_home,
        &h.user_home,
        BotSkillReq::BotSkillsList {
            bot_id: h.bot_b_id.clone(),
        },
    )
    .unwrap();
    match list_reply {
        BotSkillReply::BotSkills {
            disabled_globals, ..
        } => {
            assert_eq!(disabled_globals.len(), 1);
            assert_eq!(disabled_globals[0].name, "orphan-backup");
            assert!(disabled_globals[0].attached_bots.is_empty());
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    restore_global_skill(
        &h.nunchiro_home,
        &h.user_home,
        LocalSkillSource::Agents,
        "orphan-backup",
        Some(&h.bot_b_id),
    )
    .unwrap();
    assert!(src_dir.join("SKILL.md").is_file());
}

#[test]
fn bot_skill_multifile_refuses_move_global_but_allows_copy() {
    let h = Harness::new("multifile");
    // 1. Direct directory with references/api.md
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "api-guide",
        &valid_skill_md("api-guide", "Skill with supporting reference docs."),
    );
    fs::create_dir_all(src_dir.join("references")).unwrap();
    fs::write(src_dir.join("references").join("api.md"), "# API\n").unwrap();

    // 2. Symlinked directory with scripts/run.sh + inner symlink loop
    let real_target = h.root.join("synced-repo").join("scripted-skill");
    fs::create_dir_all(real_target.join("scripts")).unwrap();
    fs::write(
        real_target.join("SKILL.md"),
        valid_skill_md("scripted-skill", "Skill with helper script."),
    )
    .unwrap();
    fs::write(real_target.join("scripts").join("run.sh"), "#!/bin/sh\n").unwrap();
    std::os::unix::fs::symlink(&real_target, real_target.join("self-loop")).unwrap();
    let agents_root = h.user_home.join(".agents").join("skills");
    fs::create_dir_all(&agents_root).unwrap();
    let sym_path = agents_root.join("scripted-skill");
    std::os::unix::fs::symlink(&real_target, &sym_path).unwrap();

    // scan_local_skills must report extra_files_count > 0 for both and never loop.
    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    let api_cand = scanned.iter().find(|c| c.name == "api-guide").unwrap();
    assert_eq!(api_cand.extra_files_count, 1);
    assert!(api_cand.ineligible_reason.is_none());
    let sym_cand = scanned.iter().find(|c| c.name == "scripted-skill").unwrap();
    assert_eq!(sym_cand.extra_files_count, 2);
    assert!(sym_cand.is_symlink);
    assert!(sym_cand.ineligible_reason.is_none());

    // MoveGlobal must be refused for both direct and symlinked multi-file skills.
    let err_dir = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "api-guide",
        SkillAttachMode::MoveGlobal,
    )
    .expect_err("MoveGlobal must refuse direct multi-file skill");
    assert!(
        err_dir.contains("supporting") || err_dir.contains("multi-file"),
        "unexpected error: {err_dir}"
    );
    assert!(
        src_dir.join("SKILL.md").is_file() && src_dir.join("references").join("api.md").is_file(),
        "refused MoveGlobal must leave global multi-file directory untouched"
    );
    assert!(!has_bot_skill(
        &h.nunchiro_home.join("team"),
        &h.bot_id,
        "api-guide"
    ));

    let err_sym = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "scripted-skill",
        SkillAttachMode::MoveGlobal,
    )
    .expect_err("MoveGlobal must refuse symlinked multi-file skill");
    assert!(
        err_sym.contains("supporting") || err_sym.contains("multi-file"),
        "unexpected error: {err_sym}"
    );
    assert!(
        fs::symlink_metadata(&sym_path).is_ok(),
        "refused MoveGlobal must leave global symlink untouched"
    );

    // Copy must still succeed for multi-file skills, keeping globals intact.
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "api-guide",
        SkillAttachMode::Copy,
    )
    .unwrap();
    assert!(has_bot_skill(
        &h.nunchiro_home.join("team"),
        &h.bot_id,
        "api-guide"
    ));
    assert!(src_dir.join("references").join("api.md").is_file());
}

#[test]
fn bot_skill_remove_with_restore_conflict_preserves_bot_copy() {
    let h = Harness::new("conflict");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "foo",
        &valid_skill_md("foo", "Skill moved to bot A."),
    );
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "foo",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Recreate ~/.agents/skills/foo to create a restore destination conflict.
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(
        src_dir.join("SKILL.md"),
        valid_skill_md("foo", "Recreated global skill."),
    )
    .unwrap();

    let err = remove_bot_skill(&h.nunchiro_home, &h.user_home, &h.bot_id, "foo", true).expect_err(
        "remove_bot_skill(restore_global=true) must fail closed on destination conflict",
    );
    assert!(err.contains("already exists"), "unexpected error: {err}");
    assert!(
        has_bot_skill(&h.nunchiro_home.join("team"), &h.bot_id, "foo"),
        "bot A's skill copy must still exist after failed restore_global"
    );
}

#[test]
fn bot_skill_provenance_does_not_leak_across_bots_or_sources() {
    let h = Harness::new("prov");
    let agents_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "foo",
        &valid_skill_md("foo", "From agents."),
    );
    let claude_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "foo",
        &valid_skill_md("foo", "From claude."),
    );

    // Bot A moves agents/foo; Bot B copies claude/foo.
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "foo",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_b_id,
        LocalSkillSource::Claude,
        "foo",
        SkillAttachMode::Copy,
    )
    .unwrap();

    let bot_a_skills = list_attached_skills(&h.nunchiro_home, &h.bot_id).unwrap();
    assert_eq!(bot_a_skills[0].moved_from, Some(LocalSkillSource::Agents));
    assert!(bot_a_skills[0].can_restore_global);

    let bot_b_skills = list_attached_skills(&h.nunchiro_home, &h.bot_b_id).unwrap();
    assert_eq!(
        bot_b_skills[0].moved_from, None,
        "Bot B copied claude/foo and must not inherit Bot A's agents/foo backup badge"
    );
    assert!(!bot_b_skills[0].can_restore_global);

    // Removing Bot B's foo with restore_global=true must NOT restore Bot A's agents/foo.
    remove_bot_skill(&h.nunchiro_home, &h.user_home, &h.bot_b_id, "foo", true).unwrap();
    assert!(
        !agents_dir.exists(),
        "Bot B removal must not restore Bot A's agents/foo backup"
    );
    assert!(claude_dir.join("SKILL.md").is_file());
}

#[test]
fn bot_skill_stale_crash_window_backup_does_not_brick_move() {
    let h = Harness::new("stale");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "crash-recover",
        &valid_skill_md("crash-recover", "Survived crash before rename."),
    );

    // Simulate crash right after writing backup.json, before moving entry.
    let backup_dir = backup_dir_path(&h.nunchiro_home, LocalSkillSource::Agents, "crash-recover");
    fs::create_dir_all(&backup_dir).unwrap();
    let meta = DisabledGlobalBackup {
        version: 1,
        name: "crash-recover".into(),
        source_kind: LocalSkillSource::Agents,
        original_path: src_dir.clone(),
        display_path: "~/.agents/skills/crash-recover".into(),
        was_symlink: false,
        symlink_target: None,
        attached_bots: vec![h.bot_id.clone()],
        disabled_at_ms: 1,
    };
    fs::write(
        backup_dir.join(DISABLED_META_FILE),
        serde_json::to_vec_pretty(&meta).unwrap(),
    )
    .unwrap();

    // Stale backup without entry must not appear as an active disabled global backup.
    assert!(
        list_disabled_global_skills(&h.nunchiro_home, Some(&h.user_home))
            .unwrap()
            .is_empty(),
        "stale crash-window backup must not appear in disabled_globals"
    );

    // Moving the live skill now must clean up the stale crash-window backup and succeed.
    let attached = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "crash-recover",
        SkillAttachMode::MoveGlobal,
    )
    .expect("stale backup without entry must not brick future moves");
    assert_eq!(attached.len(), 1);
    assert!(!src_dir.exists());
    assert!(backup_dir.join(DISABLED_ENTRY_NAME).is_dir());

    // Simulate crash right after restore moved entry back, before backup.json was removed.
    fs::rename(backup_dir.join(DISABLED_ENTRY_NAME), &src_dir).unwrap();
    restore_global_skill(
        &h.nunchiro_home,
        &h.user_home,
        LocalSkillSource::Agents,
        "crash-recover",
        Some(&h.bot_id),
    )
    .expect("restore_global_skill must clean up stale post-restore backup.json");
    assert!(
        !backup_dir.exists(),
        "stale backup dir must be removed after recovery"
    );
}

#[test]
fn bot_skill_ds_store_ignored_as_extra_file() {
    let h = Harness::new("dsstore");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "finder-opened",
        &valid_skill_md("finder-opened", "Opened in Finder once."),
    );
    fs::write(src_dir.join(".DS_Store"), b"finder-meta").unwrap();

    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert_eq!(scanned.len(), 1);
    assert_eq!(
        scanned[0].extra_files_count, 0,
        ".DS_Store must not mark a single-file skill as multi-file"
    );

    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "finder-opened",
        SkillAttachMode::MoveGlobal,
    )
    .expect("MoveGlobal must allow a single-file skill that only has .DS_Store");
    assert!(!src_dir.exists());
}

#[test]
fn bot_skill_unreadable_backup_json_is_never_deleted_as_stale() {
    let h = Harness::new("symlink-meta-keep");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Agents,
        "sym-meta",
        &valid_skill_md("sym-meta", "Has existing backup metadata."),
    );
    let backup_dir = backup_dir_path(&h.nunchiro_home, LocalSkillSource::Agents, "sym-meta");
    fs::create_dir_all(&backup_dir).unwrap();
    let meta_path = backup_dir.join(DISABLED_META_FILE);
    // Simulate a backup.json present on disk (e.g. symlink backup) that fails to parse/read.
    fs::write(&meta_path, b"{corrupt-or-transient").unwrap();

    let err = attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Agents,
        "sym-meta",
        SkillAttachMode::MoveGlobal,
    )
    .expect_err("MoveGlobal must fail closed when backup.json exists but cannot be parsed");
    assert!(
        err.contains("global backup already exists"),
        "unexpected error: {err}"
    );
    assert!(
        meta_path.is_file(),
        "clear_stale_backup_slot_if_safe must never delete an existing backup.json on read/parse failure"
    );
    assert!(src_dir.join("SKILL.md").is_file());
}

#[test]
fn bot_skill_invalid_early_dirs_do_not_displace_valid_skill() {
    let h = Harness::new("invalid-early");
    let team_dir = h.nunchiro_home.join("team");
    let skills_root = team_dir.join(&h.bot_id).join(SKILLS_DIR);
    for i in 0..MAX_BOT_SKILLS {
        let bad_dir = skills_root.join(format!("aaa-invalid-{i:02}"));
        fs::create_dir_all(&bad_dir).unwrap();
        if i % 2 == 0 {
            // Unverified SKILL.md (missing required frontmatter).
            fs::write(bad_dir.join(SKILL_FILE), "not a valid skill\n").unwrap();
        }
    }
    write_skill(
        &h.nunchiro_home,
        &h.bot_id,
        "zzz-valid",
        &valid_skill_md(
            "zzz-valid",
            "Must not be displaced by earlier invalid dirs.",
        ),
    )
    .unwrap();

    let listed = list_bot_skill_names(&team_dir, &h.bot_id);
    assert_eq!(
        listed,
        vec!["zzz-valid".to_string()],
        "invalid/unverified earlier directories must not displace a valid bot skill"
    );
}
