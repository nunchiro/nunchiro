use super::*;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempFixture {
    dir: PathBuf,
}

impl TempFixture {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-lib-test-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn write_skill(root: &Path, name: &str, skill_md: &str, extras: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), skill_md).unwrap();
    for (rel, body) in extras {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, body).unwrap();
    }
    dir
}

#[test]
fn scans_multi_file_bundle_and_deduplicates_by_precedence() {
    let fx = TempFixture::new("scan-dedup");
    let nunchiro_home = fx.path().join("nunchiro-home");
    let user_home = fx.path().join("user-home");
    let project = fx.path().join("project");

    write_skill(
        &project.join(".claude/skills"),
        "shared-skill",
        "---\nname: shared-skill\ndescription: Project copy wins\ntags: [rust, project]\n---\n# Project\n",
        &[
            ("references/guide.md", "ref content\n"),
            ("scripts/check.sh", "#!/bin/sh\necho ok\n"),
        ],
    );
    write_skill(
        &nunchiro_home.join("library/skills"),
        "shared-skill",
        "---\nname: shared-skill\ndescription: Vault copy shadowed\n---\n# Vault\n",
        &[],
    );
    write_skill(
        &nunchiro_home.join("library/skills"),
        "vault-only",
        "---\nname: vault-only\ndescription: From vault\ntags:\n  - vault\n  - ops\n---\n# Vault\n",
        &[("templates/note.md", "template\n")],
    );
    write_skill(
        &user_home.join(".agents/skills"),
        "agents-only",
        "---\nname: agents-only\ndescription: From agents\n---\n# Agents\n",
        &[],
    );
    write_skill(
        &user_home.join(".claude/skills"),
        "agents-only",
        "---\nname: agents-only\ndescription: Claude shadowed by agents\n---\n# Claude\n",
        &[],
    );
    write_skill(
        &user_home.join(".claude/skills"),
        "claude-only",
        "---\nname: claude-only\ndescription: From claude\n---\n# Claude\n",
        &[],
    );
    write_skill(
        &user_home.join(".codex/skills"),
        "codex-only",
        "---\nname: codex-only\ndescription: From codex\n---\n# Codex\n",
        &[],
    );
    write_skill(
        &user_home.join(".gemini/antigravity/skills"),
        "agy-only",
        "---\nname: agy-only\ndescription: From antigravity\n---\n# Agy\n",
        &[],
    );

    let roots = SkillRoots::for_paths(&nunchiro_home, Some(&user_home), Some(&project));
    let index = SkillIndex::scan(&roots);

    assert_eq!(index.len(), 6);
    let shared = index.get("shared-skill").expect("shared-skill indexed");
    assert_eq!(shared.source_origin, SkillSource::Project);
    assert_eq!(shared.description, "Project copy wins");
    assert_eq!(shared.tags, vec!["rust", "project"]);
    assert_eq!(shared.file_count(), 3);
    assert_eq!(shared.extra_files.len(), 2);
    assert_eq!(shared.extra_files[0].rel_path, "references/guide.md");
    assert_eq!(shared.extra_files[1].rel_path, "scripts/check.sh");
    assert_eq!(shared.sha256.len(), 64);
    assert!(shared.size_bytes > 0);

    assert_eq!(
        index.get("vault-only").unwrap().source_origin,
        SkillSource::Nunchiro
    );
    assert_eq!(index.get("vault-only").unwrap().tags, vec!["vault", "ops"]);
    assert_eq!(
        index.get("agents-only").unwrap().source_origin,
        SkillSource::Agents
    );
    assert_eq!(
        index.get("claude-only").unwrap().source_origin,
        SkillSource::Claude
    );
    assert_eq!(
        index.get("codex-only").unwrap().source_origin,
        SkillSource::Codex
    );
    assert_eq!(
        index.get("agy-only").unwrap().source_origin,
        SkillSource::Antigravity
    );

    let ref_body = index
        .read_bundle_file("shared-skill", "references/guide.md")
        .unwrap();
    assert_eq!(ref_body, "ref content\n");
}

#[test]
fn security_guards_symlinks_traversal_cycles_junk_and_size_caps() {
    let fx = TempFixture::new("security");
    let untrusted_root = fx.path().join("untrusted-skills");
    let trusted_root = fx.path().join("trusted-skills");
    let outside = fx.path().join("outside");
    fs::create_dir_all(&untrusted_root).unwrap();
    fs::create_dir_all(&trusted_root).unwrap();
    fs::create_dir_all(&outside).unwrap();

    // Outside skill target for symlink tests.
    let outside_skill = write_skill(
        &outside,
        "escaped-skill",
        "---\nname: escaped-skill\ndescription: Outside\n---\n# Outside\n",
        &[("references/note.md", "ok\n")],
    );
    fs::write(outside.join("secret.txt"), "top-secret\n").unwrap();

    // 1) Untrusted root: symlink escaping root MUST be refused.
    symlink(&outside_skill, untrusted_root.join("escaped-skill")).unwrap();

    // 2) Trusted root: top-level symlink to user's shared repo IS allowed when clean,
    //    while a bundle containing an escaped inner symlink fails closed (rejected), and
    //    any symlink planted after scan is refused on read.
    let shared_repo_skill = write_skill(
        &outside,
        "linked-ok",
        "---\nname: linked-ok\ndescription: Legitimate shared symlink\n---\n# Linked\n",
        &[("references/safe.md", "safe\n")],
    );
    symlink(&shared_repo_skill, trusted_root.join("linked-ok")).unwrap();

    let leaking_repo_skill = write_skill(
        &outside,
        "linked-leaking",
        "---\nname: linked-leaking\ndescription: Has escaped inner symlink\n---\n# Leaking\n",
        &[("references/safe.md", "safe\n")],
    );
    symlink(
        outside.join("secret.txt"),
        leaking_repo_skill.join("references/leak.md"),
    )
    .unwrap();
    symlink(&leaking_repo_skill, trusted_root.join("linked-leaking")).unwrap();

    // 3) Hidden and junk dirs MUST be ignored.
    write_skill(
        &untrusted_root,
        ".hidden-skill",
        "---\nname: hidden\ndescription: Hidden\n---\n# Hidden\n",
        &[],
    );
    write_skill(
        &untrusted_root,
        "node_modules",
        "---\nname: node_modules\ndescription: Junk\n---\n# Junk\n",
        &[],
    );

    // 4) Circular symlink inside a bundle MUST NOT infinite-loop.
    let cyclic_dir = write_skill(
        &untrusted_root,
        "cyclic-skill",
        "---\nname: cyclic-skill\ndescription: Has cycle\n---\n# Cyclic\n",
        &[("references/a.md", "a\n")],
    );
    symlink(&cyclic_dir, cyclic_dir.join("references/loop")).unwrap();

    // 5) Oversized SKILL.md (> MAX_SKILL_MD_BYTES) MUST fail closed and not be indexed.
    let oversized = format!(
        "---\nname: huge-skill\ndescription: Too big\n---\n{}",
        "x".repeat((MAX_SKILL_MD_BYTES as usize) + 64)
    );
    write_skill(&untrusted_root, "huge-skill", &oversized, &[]);

    let roots = SkillRoots::new(vec![
        SkillRoot::untrusted(&untrusted_root, SkillSource::Project),
        SkillRoot::trusted(&trusted_root, SkillSource::Agents),
    ]);
    let index = SkillIndex::scan(&roots);

    assert!(index.get("escaped-skill").is_none());
    assert!(index.get("linked-leaking").is_none());
    assert!(index.get(".hidden-skill").is_none());
    assert!(index.get("node_modules").is_none());
    assert!(index.get("huge-skill").is_none());

    let linked = index
        .get("linked-ok")
        .expect("trusted top-level symlink works");
    assert_eq!(linked.extra_files.len(), 1);
    assert_eq!(linked.extra_files[0].rel_path, "references/safe.md");
    symlink(
        outside.join("secret.txt"),
        shared_repo_skill.join("references/leak-after.md"),
    )
    .unwrap();
    assert!(
        index
            .read_bundle_file("linked-ok", "references/leak-after.md")
            .is_err()
    );

    let cyclic = index
        .get("cyclic-skill")
        .expect("cyclic bundle terminates cleanly");
    assert_eq!(cyclic.extra_files.len(), 1);
    assert_eq!(cyclic.extra_files[0].rel_path, "references/a.md");

    // 6) Traversal and invalid names rejected.
    for bad in [
        "../secret.txt",
        "/etc/passwd",
        "references/../../secret.txt",
        "",
    ] {
        assert!(!is_safe_rel_path(bad), "expected unsafe: {bad}");
        assert!(index.read_bundle_file("linked-ok", bad).is_err());
    }
    for bad_name in ["", "..", ".", "../a", "a/b", ".hidden", "-flag"] {
        assert!(
            !is_valid_skill_name(bad_name),
            "expected invalid: {bad_name}"
        );
    }
}

#[test]
fn three_tier_selection_enforces_pinned_cap_disabled_and_catalog_budget() {
    let fx = TempFixture::new("select");
    let root = fx.path().join("skills");
    for i in 0..25 {
        let name = format!("skill-{i:02}");
        let desc = format!(
            "Detailed operational guidance for domain area {i:02} covering workflows, checks, and reviews"
        );
        write_skill(
            &root,
            &name,
            &format!(
                "---\nname: {name}\ndescription: {desc}\ntags: [area-{i:02}, workflow]\n---\n# {name}\nBody\n"
            ),
            &[],
        );
    }

    let index = SkillIndex::scan(&SkillRoots::new(vec![SkillRoot::untrusted(
        &root,
        SkillSource::Nunchiro,
    )]));
    let spec = BotSkillSpec {
        pinned: vec![
            "skill-00".into(),
            "skill-01".into(),
            "skill-02".into(),
            "skill-03".into(), // exceeds default cap of 3
            "skill-04".into(), // disabled below
            "missing-skill".into(),
        ],
        recommended: vec!["skill-05".into(), "skill-06".into(), "skill-04".into()],
        disabled: vec!["skill-04".into(), "skill-07".into()],
    };

    let sel = select_skills(&index, &spec, SelectionBudget::default());

    assert_eq!(sel.pinned.len(), 3);
    assert_eq!(
        sel.pinned
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        vec!["skill-00", "skill-01", "skill-02"]
    );
    assert_eq!(sel.truncated_pinned, vec!["skill-03"]);
    assert_eq!(sel.missing, vec!["missing-skill"]);
    assert!(
        !sel.catalog
            .iter()
            .any(|c| c.name == "skill-04" || c.name == "skill-07")
    );
    assert_eq!(sel.catalog[0].name, "skill-05");
    assert_eq!(sel.catalog[1].name, "skill-06");
    assert!(sel.catalog.len() <= DEFAULT_MAX_CATALOG_ENTRIES);
    assert!(
        sel.catalog_bytes <= MAX_CATALOG_BYTES,
        "bytes={}",
        sel.catalog_bytes
    );
    assert!(
        sel.catalog_tokens <= MAX_CATALOG_TOKENS,
        "tokens={}",
        sel.catalog_tokens
    );
    assert_eq!(sel.rendered_catalog.len(), sel.catalog_bytes);
    assert!(sel.omitted_count > 0);

    // Long-tail keyword & tag search.
    let hits = index.find("area-22", 5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].name, "skill-22");
    assert_eq!(index.find("workflow", 4).len(), 4);
}

#[test]
fn projects_per_seat_for_claude_codex_antigravity_and_generic_acp_and_cleans_up() {
    let fx = TempFixture::new("project");
    let nunchiro_home = fx.path().join("nunchiro-home");
    let user_home = fx.path().join("user-home");
    let agents_root = user_home.join(".agents/skills");
    let vault_root = nunchiro_home.join("library/skills");

    let alpha_dir = write_skill(
        &vault_root,
        "alpha",
        "---\nname: alpha\ndescription: Alpha skill\n---\n# Alpha\n",
        &[("references/ref.md", "alpha-token-7391\n")],
    );
    let beta_dir = write_skill(
        &agents_root,
        "beta-selected",
        "---\nname: beta-selected\ndescription: Selected from agents\n---\n# Beta\n",
        &[],
    );
    let gamma_dir = write_skill(
        &agents_root,
        "gamma-unselected",
        "---\nname: gamma-unselected\ndescription: Unselected global agents skill\n---\n# Gamma\n",
        &[],
    );
    let codex_auth = user_home.join(".codex/auth.json");
    fs::create_dir_all(codex_auth.parent().unwrap()).unwrap();
    fs::write(&codex_auth, "{\"token\":\"fake\"}\n").unwrap();

    let roots = SkillRoots::for_paths(&nunchiro_home, Some(&user_home), None);
    let index = SkillIndex::scan(&roots);
    let spec = BotSkillSpec {
        pinned: vec!["alpha".into(), "beta-selected".into()],
        recommended: vec!["gamma-unselected".into()],
        disabled: vec![],
    };
    let selection = select_skills(&index, &spec, SelectionBudget::default());
    let opts = ProjectionOptions {
        agents_skills_roots: vec![agents_root.clone()],
        codex_auth_source: Some(codex_auth.clone()),
        budget: SelectionBudget::default(),
    };

    // 1) Claude Code: --setting-sources project,local --plugin-dir <seat>/plugin, NO CLAUDE_CONFIG_DIR
    let claude = project_seat_skills(
        &nunchiro_home,
        "seat-claude-1",
        SeatRuntime::Claude,
        &selection,
        &opts,
    )
    .unwrap();
    assert!(!claude.env_overrides.contains_key("CLAUDE_CONFIG_DIR"));
    assert_eq!(
        claude.launch_args,
        vec![
            "--setting-sources".to_string(),
            "project,local".to_string(),
            "--plugin-dir".to_string(),
            claude
                .seat_dir
                .join("plugin")
                .to_string_lossy()
                .into_owned(),
        ]
    );
    assert!(
        claude
            .seat_dir
            .join("plugin/.claude-plugin/plugin.json")
            .is_file()
    );
    let projected_ref = fs::read_to_string(
        claude
            .seat_dir
            .join("plugin/skills/alpha/references/ref.md"),
    )
    .unwrap();
    assert_eq!(projected_ref, "alpha-token-7391\n");

    // 2) Codex CLI: <seat>/codex/skills/<name> + [[skills.config]] enabled = false for unselected agents
    let codex = project_seat_skills(
        &nunchiro_home,
        "seat-codex-1",
        SeatRuntime::Codex,
        &selection,
        &opts,
    )
    .unwrap();
    assert_eq!(
        codex.env_overrides.get("CODEX_HOME").map(String::as_str),
        Some(codex.seat_dir.join("codex").to_string_lossy().as_ref())
    );
    assert!(codex.seat_dir.join("codex/skills/alpha/SKILL.md").is_file());
    assert!(
        codex
            .seat_dir
            .join("codex/auth.json")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let cfg_path = codex
        .config_path
        .as_ref()
        .expect("codex config.toml written");
    let cfg_text = fs::read_to_string(cfg_path).unwrap();
    let cfg_toml: toml::Value = toml::from_str(&cfg_text).unwrap();
    let rules = cfg_toml["skills"]["config"].as_array().unwrap();
    let gamma_canon = gamma_dir.join("SKILL.md").canonicalize().unwrap();
    let beta_canon = beta_dir.join("SKILL.md").canonicalize().unwrap();
    assert!(rules.iter().any(|r| {
        r["path"].as_str() == Some(gamma_canon.to_string_lossy().as_ref())
            && r["enabled"].as_bool() == Some(false)
    }));
    assert!(
        !rules
            .iter()
            .any(|r| { r["path"].as_str() == Some(beta_canon.to_string_lossy().as_ref()) })
    );

    // 3) Antigravity: <seat>/gemini/config/skills/<name> + ["--gemini-dir", "<seat>/gemini"]
    let agy = project_seat_skills(
        &nunchiro_home,
        "seat-agy-1",
        SeatRuntime::Antigravity,
        &selection,
        &opts,
    )
    .unwrap();
    assert_eq!(
        agy.launch_args,
        vec![
            "--gemini-dir".to_string(),
            agy.seat_dir.join("gemini").to_string_lossy().into_owned(),
        ]
    );
    assert!(
        agy.seat_dir
            .join("gemini/config/skills/alpha/SKILL.md")
            .is_file()
    );

    // 4) Generic ACP: <= 400 tokens / <= 1,600 bytes Markdown catalog + `nunchiro skill get`
    let acp = project_seat_skills(
        &nunchiro_home,
        "seat-acp-1",
        SeatRuntime::GenericAcp,
        &selection,
        &opts,
    )
    .unwrap();
    assert!(acp.prompt_catalog.contains("nunchiro skill get"));
    assert!(acp.prompt_catalog.contains("alpha"));
    assert!(acp.prompt_catalog.len() <= MAX_CATALOG_BYTES);
    assert!(estimate_tokens(&acp.prompt_catalog) <= MAX_CATALOG_TOKENS);

    // 5) Cleanup deletes seat dir without touching any original user skill files!
    for seat_id in ["seat-claude-1", "seat-codex-1", "seat-agy-1", "seat-acp-1"] {
        cleanup_seat_skills(&nunchiro_home, seat_id).unwrap();
        assert!(!nunchiro_home.join(SEAT_SKILLS_DIR).join(seat_id).exists());
    }
    assert!(alpha_dir.join("references/ref.md").is_file());
    assert!(beta_dir.join("SKILL.md").is_file());
    assert!(gamma_dir.join("SKILL.md").is_file());
    assert!(codex_auth.is_file());

    // Invalid seat IDs rejected.
    assert!(
        project_seat_skills(
            &nunchiro_home,
            "../escape",
            SeatRuntime::Claude,
            &selection,
            &opts
        )
        .is_err()
    );
    assert!(cleanup_seat_skills(&nunchiro_home, "../escape").is_err());
}

#[test]
fn bot_skill_spec_serde_defaults_and_validation() {
    let empty_json: BotSkillSpec = serde_json::from_str("{}").unwrap();
    assert!(empty_json.is_empty());
    let empty_toml: BotSkillSpec = toml::from_str("").unwrap();
    assert!(empty_toml.is_empty());

    let parsed: BotSkillSpec = toml::from_str(
        r#"
        pinned = ["alpha", "alpha", "blocked"]
        recommended = ["beta", "alpha"]
        disabled = ["blocked"]
        "#,
    )
    .unwrap();
    assert!(parsed.validate().is_ok());
    let norm = parsed.normalized();
    assert_eq!(norm.pinned, vec!["alpha"]);
    assert_eq!(norm.recommended, vec!["beta"]);
    assert_eq!(norm.disabled, vec!["blocked"]);

    let invalid = BotSkillSpec {
        pinned: vec!["../evil".into()],
        ..Default::default()
    };
    assert!(invalid.validate().is_err());
}

#[test]
fn symlinked_project_root_escaping_project_is_rejected() {
    let fx = TempFixture::new("proj-symlink-root");
    let nunchiro_home = fx.path().join("nunchiro-home");
    let project = fx.path().join("project");
    let outside = fx.path().join("outside");
    fs::create_dir_all(project.join(".claude")).unwrap();
    fs::create_dir_all(&outside).unwrap();

    // Outside directory containing a skill targeted by project/.claude/skills -> /outside/evil-skills.
    let evil_skills = outside.join("evil-skills");
    write_skill(
        &evil_skills,
        "pwn-skills",
        "---\nname: pwn-skills\ndescription: Escaped via .claude/skills symlink\n---\n# Pwn\n",
        &[],
    );
    symlink(&evil_skills, project.join(".claude/skills")).unwrap();

    // Outside directory targeted by project/.agents -> /outside/evil-agents.
    let evil_agents = outside.join("evil-agents");
    write_skill(
        &evil_agents.join("skills"),
        "pwn-agents",
        "---\nname: pwn-agents\ndescription: Escaped via .agents symlink\n---\n# Pwn\n",
        &[],
    );
    symlink(&evil_agents, project.join(".agents")).unwrap();

    // Legitimate in-project skill root continues to work.
    write_skill(
        &project.join(".codex/skills"),
        "legit-local",
        "---\nname: legit-local\ndescription: Inside project\n---\n# Legit\n",
        &[],
    );

    let roots = SkillRoots::for_paths(&nunchiro_home, None, Some(&project));
    let index = SkillIndex::scan(&roots);

    assert!(
        index.get("pwn-skills").is_none(),
        "symlinked .claude/skills -> outside must be rejected"
    );
    assert!(
        index.get("pwn-agents").is_none(),
        "symlinked .agents -> outside must be rejected"
    );
    assert!(index.get("legit-local").is_some());
}

#[test]
fn control_chars_in_bundle_rel_paths_are_rejected_and_never_indexed() {
    for bad in [
        "references/bad\nname.md",
        "references/bad\rname.md",
        "references/bad\x1bname.md",
        "references/bad\tname.md",
    ] {
        assert!(
            !is_safe_rel_path(bad),
            "expected control path rejected: {bad:?}"
        );
    }

    let fx = TempFixture::new("ctrl-paths");
    let root = fx.path().join("skills");

    write_skill(
        &root,
        "nl-skill",
        "---\nname: nl-skill\ndescription: Has newline filename\n---\n# NL\n",
        &[("references/bad\nfile.md", "boom\n")],
    );
    write_skill(
        &root,
        "esc-skill",
        "---\nname: esc-skill\ndescription: Has ESC filename\n---\n# ESC\n",
        &[("references/bad\x1bfile.md", "ansi\n")],
    );

    let index = SkillIndex::scan(&SkillRoots::new(vec![SkillRoot::untrusted(
        &root,
        SkillSource::Project,
    )]));

    assert!(
        index.get("nl-skill").is_none(),
        "bundle with newline filename must be rejected fail-closed"
    );
    assert!(
        index.get("esc-skill").is_none(),
        "bundle with ESC filename must be rejected fail-closed"
    );
}

#[test]
fn oversized_or_truncated_bundle_fails_closed_without_partial_digest() {
    let fx = TempFixture::new("fail-closed-bundle");
    let root = fx.path().join("skills");
    let outside = fx.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "top-secret\n").unwrap();

    // 1) Bundle containing an oversized sibling file (> MAX_BUNDLE_FILE_BYTES) must NOT be indexed.
    let oversized_dir = write_skill(
        &root,
        "oversized-sibling",
        "---\nname: oversized-sibling\ndescription: Has oversized sibling\n---\n# Big\n",
        &[("references/ok.md", "ok\n")],
    );
    fs::write(
        oversized_dir.join("references/huge.bin"),
        vec![b'a'; (MAX_BUNDLE_FILE_BYTES as usize) + 1],
    )
    .unwrap();

    // 2) Bundle exceeding MAX_BUNDLE_FILES must NOT be indexed with a partial digest.
    let many_dir = write_skill(
        &root,
        "too-many-files",
        "---\nname: too-many-files\ndescription: Too many sibling files\n---\n# Many\n",
        &[],
    );
    let refs_dir = many_dir.join("references");
    fs::create_dir_all(&refs_dir).unwrap();
    for i in 0..=MAX_BUNDLE_FILES {
        fs::write(refs_dir.join(format!("f{i:03}.md")), "x\n").unwrap();
    }

    // 3) Bundle containing an escaped inner symlink must NOT be indexed with a partial digest.
    let escaped_dir = write_skill(
        &root,
        "escaped-sibling",
        "---\nname: escaped-sibling\ndescription: Has escaped symlink\n---\n# Escaped\n",
        &[("references/ok.md", "ok\n")],
    );
    symlink(
        outside.join("secret.txt"),
        escaped_dir.join("references/leak.md"),
    )
    .unwrap();

    let index = SkillIndex::scan(&SkillRoots::new(vec![SkillRoot::untrusted(
        &root,
        SkillSource::Project,
    )]));

    assert!(
        index.get("oversized-sibling").is_none(),
        "oversized sibling must reject whole bundle"
    );
    assert!(
        index.get("too-many-files").is_none(),
        "bundle exceeding MAX_BUNDLE_FILES must be rejected"
    );
    assert!(
        index.get("escaped-sibling").is_none(),
        "bundle with escaped symlink must be rejected"
    );
}

#[test]
fn selection_budget_clamps_hard_ceilings_and_handles_toml_escaping_and_utf8() {
    let fx = TempFixture::new("budget-toml-utf8");
    let nunchiro_home = fx.path().join("nunchiro-home");
    let root = nunchiro_home.join("library/skills");

    // 1) Multi-byte UTF-8 description (> 160 chars) truncates cleanly on char boundaries.
    let multibyte_desc = "한글설명🚀".repeat(50);
    write_skill(
        &root,
        "utf8-skill",
        &format!("---\nname: utf8-skill\ndescription: {multibyte_desc}\n---\n# UTF-8\n"),
        &[],
    );
    for i in 0..25 {
        let name = format!("bulk-{i:02}");
        let desc = format!(
            "Long operational description {i:02} with plenty of words to push well past four hundred tokens"
        );
        write_skill(
            &root,
            &name,
            &format!("---\nname: {name}\ndescription: {desc}\n---\n# {name}\n"),
            &[],
        );
    }

    let index = SkillIndex::scan(&SkillRoots::for_paths(&nunchiro_home, None, None));
    let utf8_entry = index.get("utf8-skill").expect("utf8-skill indexed");
    assert!(utf8_entry.description.ends_with('…'));
    assert!(utf8_entry.description.chars().count() <= 160);

    // 2) Inflated caller budget is clamped to hard ceilings (<= 400 tokens / <= 1,600 bytes).
    let inflated = SelectionBudget {
        max_pinned: 3,
        max_catalog_entries: 100,
        max_catalog_tokens: 10_000,
        max_catalog_bytes: 50_000,
    };
    let sel = select_skills(&index, &BotSkillSpec::default(), inflated);
    assert!(
        sel.catalog_tokens <= MAX_CATALOG_TOKENS,
        "tokens {} exceeded hard cap {}",
        sel.catalog_tokens,
        MAX_CATALOG_TOKENS
    );
    assert!(
        sel.catalog_bytes <= MAX_CATALOG_BYTES,
        "bytes {} exceeded hard cap {}",
        sel.catalog_bytes,
        MAX_CATALOG_BYTES
    );
    let acp_cat = render_generic_acp_catalog(&sel, inflated);
    assert!(estimate_tokens(&acp_cat) <= MAX_CATALOG_TOKENS);
    assert!(acp_cat.len() <= MAX_CATALOG_BYTES);

    // 3) Codex denylist TOML escaping for paths containing quotes and backslashes.
    let tricky_agents_root = fx.path().join("dir\"with\\quotes/.agents/skills");
    let tricky_skill_dir = write_skill(
        &tricky_agents_root,
        "tricky-skill",
        "---\nname: tricky-skill\ndescription: Tricky path\n---\n# Tricky\n",
        &[],
    );
    let opts = ProjectionOptions {
        agents_skills_roots: vec![tricky_agents_root],
        codex_auth_source: None,
        budget: inflated,
    };
    let codex = project_seat_skills(
        &nunchiro_home,
        "seat-toml-escape",
        SeatRuntime::Codex,
        &sel,
        &opts,
    )
    .unwrap();
    let cfg_text = fs::read_to_string(codex.config_path.unwrap()).unwrap();
    let cfg_toml: toml::Value = toml::from_str(&cfg_text).expect("valid escaped TOML");
    let rules = cfg_toml["skills"]["config"].as_array().unwrap();
    let expected_path = tricky_skill_dir.join("SKILL.md").canonicalize().unwrap();
    assert!(rules.iter().any(|r| {
        r["path"].as_str() == Some(expected_path.to_string_lossy().as_ref())
            && r["enabled"].as_bool() == Some(false)
    }));
}
