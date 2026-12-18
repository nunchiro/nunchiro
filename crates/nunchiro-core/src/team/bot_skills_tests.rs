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
    fs::write(real_target.join("notes.txt"), "keep-me").unwrap();

    let claude_skills = h.user_home.join(".claude").join("skills");
    fs::create_dir_all(&claude_skills).unwrap();
    let link_path = claude_skills.join("code-audit");
    std::os::unix::fs::symlink(&real_target, &link_path).unwrap();

    let scanned = scan_local_skills(&h.nunchiro_home, &h.user_home, Some(&h.bot_id)).unwrap();
    assert_eq!(scanned.len(), 1);
    assert!(scanned[0].is_symlink);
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
    assert_eq!(
        fs::read_to_string(real_target.join("notes.txt")).unwrap(),
        "keep-me"
    );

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
    fs::write(src_dir.join("extra.txt"), "preserved").unwrap();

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

    // Remove with restore_global=true removes bot skill and restores original dir + extra files.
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
    assert_eq!(
        fs::read_to_string(src_dir.join("extra.txt")).unwrap(),
        "preserved"
    );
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
fn bot_skill_remove_restore_respects_other_bot_usage() {
    let h = Harness::new("shared");
    let src_dir = h.write_skill_dir(
        LocalSkillSource::Claude,
        "shared-skill",
        &valid_skill_md("shared-skill", "Shared across bots."),
    );
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_b_id,
        LocalSkillSource::Claude,
        "shared-skill",
        SkillAttachMode::Copy,
    )
    .unwrap();
    attach_local_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        LocalSkillSource::Claude,
        "shared-skill",
        SkillAttachMode::MoveGlobal,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Bot B still uses shared-skill, so removing from Bot A with restore_global=true keeps backup.
    remove_bot_skill(
        &h.nunchiro_home,
        &h.user_home,
        &h.bot_id,
        "shared-skill",
        true,
    )
    .unwrap();
    assert!(!src_dir.exists());

    // Explicit restore_global_skill restores it immediately.
    restore_global_skill(
        &h.nunchiro_home,
        &h.user_home,
        LocalSkillSource::Claude,
        "shared-skill",
        Some(&h.bot_b_id),
    )
    .unwrap();
    assert!(src_dir.join("SKILL.md").is_file());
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
