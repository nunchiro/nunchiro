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
    let plan = ProjectionPlan {
        codex_paths: project::codex_skills(&tricky_agents_root).unwrap(),
        ..Default::default()
    };
    project::codex(&nunchiro_home, &plan).unwrap();
    let cfg_text = fs::read_to_string(nunchiro_home.join("config.toml")).unwrap();
    let cfg_toml: toml::Value = toml::from_str(&cfg_text).expect("valid escaped TOML");
    let rules = cfg_toml["skills"]["config"].as_array().unwrap();
    let expected_path = tricky_skill_dir.join("SKILL.md").canonicalize().unwrap();
    assert!(rules.iter().any(|r| {
        r["path"].as_str() == Some(expected_path.to_string_lossy().as_ref())
            && r["enabled"].as_bool() == Some(false)
    }));
}

#[test]
fn claude_projection_hides_global_skills_via_skill_overrides_without_dropping_user_source() {
    let mut settings = serde_json::Map::new();
    settings.insert(
        "permissions".into(),
        serde_json::json!({"deny":["WebFetch"]}),
    );
    let plan = ProjectionPlan::new(
        vec![],
        [("global".into(), "global".into())].into(),
        vec!["example@market".into()],
    )
    .unwrap();
    project::overlay(&plan, &mut settings);
    assert_eq!(settings["permissions"]["deny"][0], "WebFetch");
    assert_eq!(settings["skillOverrides"]["global"], "off");
    assert_eq!(settings["enabledPlugins"]["example@market"], false);
    crate::sessions::launch_plan::tests::check_plugins();
}

#[test]
fn claude_projection_mounts_builtin_and_seat_plugin_dirs_on_both_spawn_sites() {
    crate::sessions::launch_plan::tests::check_plugins();
}

#[test]
fn codex_skill_list_selects_the_mounted_copy_by_path() {
    let fx = TempFixture::new("codex-skill-list");
    let global = fx.path().join("global");
    let source = fx.path().join("source");
    let seat = fx.path().join("seat");
    write_skill(&global, "notes", "# Global notes", &[]);
    write_skill(&global, "other", "# Other", &[]);
    write_skill(&source, "notes", "# Chosen notes", &[]);
    let chosen = project::index(&source).get("notes").unwrap().clone();
    let mut plan = ProjectionPlan::new(vec![chosen], Default::default(), vec![]).unwrap();
    plan.codex_paths = project::codex_skills(&global).unwrap();
    project::codex(&seat, &plan).unwrap();

    let file = fs::read_to_string(seat.join("config.toml")).unwrap();
    let config: toml::Value = toml::from_str(&file).unwrap();
    let rules = config["skills"]["config"].as_array().unwrap();
    assert_eq!(rules.len(), 3);
    assert!(rules.iter().all(|r| r.get("name").is_none()));
    for (path, enabled) in [
        (global.join("notes/SKILL.md"), false),
        (global.join("other/SKILL.md"), false),
        (seat.join("skills/notes/SKILL.md"), true),
    ] {
        assert!(rules.iter().any(
            |r| r["path"].as_str() == path.to_str() && r["enabled"].as_bool() == Some(enabled)
        ));
    }
}

#[test]
fn codex_skill_list_hides_nested_and_linked_paths_with_duplicate_names() {
    let fx = TempFixture::new("codex-nested");
    let global = fx.path().join(".agents/skills");
    let seat = fx.path().join("seat");
    let linked = fx.path().join("linked");
    let names = [
        "group/notes",
        "a/notes",
        "b/notes",
        "one/two/three/four/five/six",
    ];
    for name in names {
        write_skill(&global, name, "# Shared", &[]);
    }
    write_skill(
        &global,
        "one/two/three/four/five/six/seven",
        "# Too deep",
        &[],
    );
    write_skill(&linked, "secret", "# Linked", &[]);
    symlink(&linked, global.join("pack")).unwrap();
    symlink(&global, linked.join("cycle")).unwrap();
    let plan = ProjectionPlan {
        codex_paths: project::codex_skills(&global).unwrap(),
        ..Default::default()
    };
    project::codex(&seat, &plan).unwrap();

    let file = fs::read_to_string(seat.join("config.toml")).unwrap();
    let config: toml::Value = toml::from_str(&file).unwrap();
    let rules = config["skills"]["config"].as_array().unwrap();
    let mut expected = names.map(|n| global.join(n).join("SKILL.md")).to_vec();
    expected.push(global.join("pack/secret/SKILL.md"));
    for path in &expected {
        assert!(
            rules.iter().any(|r| {
                r["path"].as_str() == path.to_str() && r["enabled"].as_bool() == Some(false)
            }),
            "missing suppression for {path:?}"
        );
    }
    assert_eq!(rules.len(), expected.len());
}

#[test]
fn codex_skill_list_skips_unreadable_nested_folder_but_not_root() {
    use std::os::unix::fs::PermissionsExt;
    let fx = TempFixture::new("codex-unreadable");
    let root = fx.path();
    let notes = write_skill(root, "notes", "# Notes", &[]);
    let denied = write_skill(root, "denied", "# Hidden", &[]);
    symlink(root.join("gone"), root.join("dangling")).unwrap();
    let original = denied.metadata().unwrap().permissions();
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    let nested = project::codex_skills(root);
    let direct = project::codex_skills(&denied);
    fs::set_permissions(&denied, original).unwrap();
    assert_eq!(nested.unwrap(), [notes.join("SKILL.md")].into());
    assert_eq!(
        direct.unwrap_err(),
        "skill_scope_invalid: the personal skills folder cannot be read"
    );
}

#[test]
fn codex_skill_list_searches_a_folder_named_skill_md() {
    let fx = TempFixture::new("codex-skill-folder");
    let nested = write_skill(fx.path(), "SKILL.md/inside", "# Inside", &[]);
    let normal = write_skill(fx.path(), "normal", "# Normal", &[]);
    let expected = [nested.join("SKILL.md"), normal.join("SKILL.md")];
    assert_eq!(project::codex_skills(fx.path()).unwrap(), expected.into());
}

#[test]
fn codex_skill_list_uses_first_equal_depth_alias_once() {
    let fx = TempFixture::new("codex-alias");
    let root = fx.path().join("shared");
    let real = write_skill(&root, "B_real", "# Real", &[]);
    let outside = write_skill(fx.path(), "outside", "# Linked", &[]);
    symlink(&real, root.join("a_link")).unwrap();
    symlink(&outside, root.join("b")).unwrap();
    symlink(&outside, root.join("a")).unwrap();
    let expected = [real.join("SKILL.md"), root.join("a/SKILL.md")];
    assert_eq!(project::codex_skills(&root).unwrap(), expected.into());
}

#[test]
fn codex_skill_list_counts_root_and_refuses_folder_2001() {
    let fx = TempFixture::new("codex-limit");
    for i in 1..2000 {
        fs::create_dir(fx.path().join(i.to_string())).unwrap();
    }
    assert!(project::codex_skills(fx.path()).unwrap().is_empty());
    fs::create_dir(fx.path().join("last")).unwrap();
    assert_eq!(
        project::codex_skills(fx.path()).unwrap_err(),
        "skill_scope_invalid: too many shared skill folders"
    );
}

#[test]
fn codex_skill_list_replaces_old_named_rules() {
    let fx = TempFixture::new("codex-old-home");
    let file = fx.path().join("config.toml");
    let old = "[[skills.config]]\nname='old'\npath='/tmp/old/SKILL.md'\nenabled=false\n";
    fs::write(&file, old).unwrap();
    let path = fx.path().join("shared/notes/SKILL.md");
    let plan = ProjectionPlan {
        codex_paths: [path.clone()].into(),
        ..Default::default()
    };
    project::codex(fx.path(), &plan).unwrap();
    let config: toml::Value = toml::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let rules = config["skills"]["config"].as_array().unwrap();
    assert_eq!(rules.len(), 1);
    assert!(rules[0].get("name").is_none());
    assert_eq!(rules[0]["path"].as_str(), path.to_str());
    assert_eq!(rules[0]["enabled"].as_bool(), Some(false));
}

#[test]
fn codex_projection_keeps_hooks_exclusive_and_persists_skills_seat_home_across_reload() {
    crate::sessions::launch_plan::tests::check_codex(TempFixture::new("clean-project").path());
}

#[test]
fn library_plan_refuses_reserved_skill_names_and_hash_mismatch() {
    let fx = TempFixture::new("reserved");
    for name in ["artifacts", "nunchiro", "orchestration"] {
        write_skill(fx.path(), name, "# fake", &[]);
    }
    let roots = SkillRoots::new(vec![SkillRoot::trusted(fx.path(), SkillSource::Agents)]);
    assert!(SkillIndex::scan(&roots).is_empty());
    let src = write_skill(fx.path(), "notes", "# notes", &[("references/file", "ok")]);
    let mut entry = SkillIndex::scan(&roots).get("notes").unwrap().clone();
    let plan = ProjectionPlan::new(
        vec![entry.clone()],
        [("notes".into(), "global".into())].into(),
        vec![],
    )
    .unwrap();
    assert!(plan.suppressed.contains_key("notes"));
    let other = fx.path().join("linked");
    fs::create_dir(&other).unwrap();
    symlink(&src, other.join("notes")).unwrap();
    let linked = SkillIndex::scan(&SkillRoots::new(vec![SkillRoot::trusted(
        other,
        SkillSource::Agents,
    )]));
    assert!(
        ProjectionPlan::new(
            vec![linked.get("notes").unwrap().clone()],
            Default::default(),
            vec![]
        )
        .is_err()
    );
    entry.name = "artifacts".into();
    assert!(ProjectionPlan::new(vec![entry], Default::default(), vec![]).is_err());
    let p = src.join("references/file");
    fs::write(&p, "changed").unwrap();
    assert!(project::mount(&fx.path().join("out"), &plan).is_err());
    fs::remove_file(&p).unwrap();
    fs::write(src.join(".other"), "ok").unwrap();
    symlink(src.join(".other"), p).unwrap();
    assert!(project::mount(&fx.path().join("out"), &plan).is_err());
}

#[test]
fn mcp_catalog_rejects_plaintext_secrets_and_defaults_read_only_false() {
    use std::os::unix::fs::PermissionsExt;
    let fx = TempFixture::new("catalog");
    let home = fx.path();
    for server in [
        r#"{"command":"/bin/a","env":{"TOKEN":"literal"}}"#,
        r#"{"command":"/bin/a","args":["--token","literal"]}"#,
        r#"{"command":"/bin/a","token":"literal"}"#,
    ] {
        assert!(mcp::Catalog::save(home, format!(r#"{{"docs":{server}}}"#).as_bytes()).is_err());
    }
    assert!(!home.join("library/mcp.json").exists());
    mcp::Catalog::save(home,br#"{"docs":{"command":"/bin/a","env":{"LANG":{"env":"PATH"}}},"other":{"command":"/bin/b","env":{"TOKEN":{"env":"MISSING_CREDENTIAL"}}}}"#).unwrap();
    let catalog = mcp::Catalog::load(home).unwrap();
    assert_eq!(catalog.read_only("docs"), Some(false));
    let path = catalog.materialize(home, "seat", &["docs".into()]).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("other"));
    mcp::cleanup(home, "seat");
    assert!(!path.exists());
}

#[test]
fn readonly_reviewer_seat_refuses_non_readonly_mcp_server_via_meet() {
    use nunchiro_safety::{authority::Authority, grants::meet_servers};
    let mut reviewer = Authority::top();
    reviewer.write = false;
    assert!(meet_servers(&reviewer, None, &["write".into()], ["read".into()]).is_err());
    let allowed = meet_servers(&reviewer, None, &["read".into()], ["read".into()]).unwrap();
    assert!(!allowed.mcp.allows(&"write".into()));
}

#[test]
fn bot_hat_refuses_home_or_private_bot_and_soul_sha256_mismatch() {
    let path = Path::new("/project");
    let mut ack = crate::team::delegation::Delegation {
        install: path.into(),
        project: path.into(),
        soul_ack: scan::sha256_hex(b"seen"),
        ..Default::default()
    };
    assert_eq!(
        ack.check(path, path, Some(path), false, b"seen")
            .unwrap_err(),
        "delegation_disabled"
    );
    ack.enabled = true;
    assert_eq!(
        ack.check(path, path, None, false, b"seen").unwrap_err(),
        "home_bot"
    );
    assert_eq!(
        ack.check(path, path, Some(path), true, b"seen")
            .unwrap_err(),
        "private_bot"
    );
    assert_eq!(
        ack.check(path, path, Some(path), false, b"changed")
            .unwrap_err(),
        "soul_changed"
    );
    assert!(ack.check(path, path, Some(path), false, b"seen").is_ok());
}

#[test]
fn bot_hat_creates_immutable_snapshot_and_sets_launch_hat_not_teammate() {
    crate::sessions::launch_plan::tests::check_hat();
}

use crate::{
    api::{Reply, Request},
    sessions::Sessions,
};
use serde_json::{Value, json};

fn library_call(s: &mut Sessions, action: Value) -> Result<String, String> {
    let req = serde_json::from_value(json!({"op":"library","action":action})).unwrap();
    match s.handle(req)? {
        Reply::Text { text } => Ok(text),
        _ => panic!("expected receipt"),
    }
}
fn pending(s: &Sessions, id: &str) -> Value {
    json!(s.queue.owner_decision(id).unwrap().owner.unwrap())
}
fn approve(s: &mut Sessions, id: &str) -> Result<String, String> {
    let card = pending(s, id);
    library_call(
        s,
        json!({"do":"apply","item":id,"expected":card["expected"]}),
    )
}
#[test]
fn library_quarantine_pin_blocks_changed_payload() {
    let fx = TempFixture::new("pin");
    let h = fx.path();
    let dir = write_skill(
        h,
        "inspect",
        "---\nname: inspect\n---\nReview",
        &[("extra", "a")],
    );
    let mut s = Sessions::open(h).unwrap();
    let id = library_call(&mut s, json!({"do":"stage","path":dir})).unwrap();
    let scan = || SkillIndex::scan(&SkillRoots::for_paths(h, None, None));
    assert!(scan().get("inspect").is_none());
    let card = pending(&s, &id);
    assert_eq!(card["expected"].as_str().unwrap().len(), 64);
    let file = h
        .join("library/quarantine")
        .join(card["bundle"].as_str().unwrap())
        .join("extra");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        file.parent()
            .unwrap()
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    fs::write(file, "b").unwrap();
    assert_eq!(approve(&mut s, &id).unwrap_err(), "skill_changed");
    assert!(scan().get("inspect").is_none());
}
#[test]
fn library_static_audit_refuses_escape_without_running_scripts() {
    let fx = TempFixture::new("audit");
    let h = fx.path();
    let dir = write_skill(
        h,
        "inspect",
        "---\nname: inspect\n---\nReview",
        &[(
            "hooks/run.sh",
            &format!("#!/bin/sh\ntouch {}/ran", h.display()),
        )],
    );
    let mut s = Sessions::open(h).unwrap();
    symlink(h, dir.join("escape")).unwrap();
    let stage = |s: &mut Sessions, path: &Path| library_call(s, json!({"do":"stage","path":path}));
    assert!(stage(&mut s, &dir).is_err());
    fs::remove_file(dir.join("escape")).unwrap();
    fs::write(dir.join("hooks/artifacts"), "reserved").unwrap();
    assert!(stage(&mut s, &dir).is_err());
    fs::remove_file(dir.join("hooks/artifacts")).unwrap();
    fs::write(
        dir.join("large"),
        vec![0; super::MAX_BUNDLE_FILE_BYTES as usize + 1],
    )
    .unwrap();
    assert!(stage(&mut s, &dir).is_err());
    fs::remove_file(dir.join("large")).unwrap();
    assert!(stage(&mut s, &dir.join("../inspect")).is_err());
    assert!(stage(&mut s, &write_skill(h, "nunchiro", "bad", &[])).is_err());
    let id = stage(&mut s, &dir).unwrap();
    assert!(!pending(&s, &id)["findings"].as_array().unwrap().is_empty());
    assert!(!h.join("ran").exists());
}
#[test]
fn library_vault_restricts_authority_and_rechecks_pin() {
    let fx = TempFixture::new("reach");
    let h = fx.path();
    let dir = write_skill(h, "inspect", "---\nname: inspect\n---\nReview", &[]);
    let mut s = Sessions::open(h).unwrap();
    let id = library_call(&mut s, json!({"do":"stage","path":dir})).unwrap();
    let card = pending(&s, &id);
    approve(&mut s, &id).unwrap();
    assert!(s.queue.owner_decision(&id).is_none());
    let scan = || SkillIndex::scan(&SkillRoots::for_paths(h, None, None));
    let index = scan();
    let entry = index.get("inspect").unwrap();
    assert_eq!(card["expected"], entry.sha256);
    assert_eq!(card["ceiling"], "read_only_no_outbound");
    fs::write(entry.skill_md_path.clone(), "changed").unwrap();
    assert!(scan().get("inspect").is_none());
}
#[test]
fn library_config_rejects_escalation_and_stale_apply() {
    let fx = TempFixture::new("config");
    let h = fx.path();
    let mut s = Sessions::open(h).unwrap();
    let req = |key: &str, why: &str| {
        serde_json::from_value::<Request>(
            json!({"op":"config_propose","proposal":{"key":key,"value":"one-plan","why":why}}),
        )
    };
    for key in [
        "team.overflow",
        "accounts.auto",
        "BotDelegate",
        "reach",
        "hands",
        "reviewer_family",
        "close_guard",
        "way",
    ] {
        assert!(req(key, "why").is_err());
    }
    assert!(
        s.handle(req("team.style", &"a".repeat(161)).unwrap())
            .is_err()
    );
    let Reply::Text { text: id } = s
        .handle(req("team.style", "Use this plan").unwrap())
        .unwrap()
    else {
        panic!()
    };
    let card = pending(&s, &id);
    assert_eq!(card["before"], "balanced");
    assert_eq!(card["after"], "one-plan");
    fs::write(
        h.join("settings.json"),
        r#"{"features":{"team.style":"all-plans"}}"#,
    )
    .unwrap();
    assert_eq!(approve(&mut s, &id).unwrap_err(), "config_changed");
}

#[test]
fn library_config_confirmation_bound_to_exact_card() {
    let fx = TempFixture::new("apply");
    let h = fx.path();
    let mut s = Sessions::open(h).unwrap();
    let req:Request=serde_json::from_value(json!({"op":"config_propose","proposal":{"key":"team.style","value":"all-plans","why":"a".repeat(160)}})).unwrap();
    let Reply::Text { text: id } = s.handle(req).unwrap() else {
        panic!()
    };
    let answer = serde_json::from_value(
        json!({"op":"answer","item":id,"confirmed":true,"answer":{"type":"allow_once"}}),
    )
    .unwrap();
    assert!(s.handle(answer).is_err());
    assert!(library_call(&mut s, json!({"do":"apply","item":id,"expected":"wrong"})).is_err());
    approve(&mut s, &id).unwrap();
    let file: Value = serde_json::from_slice(&fs::read(h.join("settings.json")).unwrap()).unwrap();
    assert_eq!(file["features"]["team.style"], "all-plans");
    assert!(s.queue.owner_decision(&id).is_none());
}

#[test]
fn library_delegation_requires_current_soul_and_only_reviews() {
    let fx = TempFixture::new("delegate");
    let h = fx.path();
    let place = h.join("project");
    fs::create_dir(&place).unwrap();
    let team = crate::team::Team::open(h);
    let bot = serde_json::from_value(
        json!({"id":"","name":"Editor","kind":"claude","job":"Inspect","project":place}),
    )
    .unwrap();
    let id = team.save(None, bot).unwrap()[0].id.clone();
    let mut s = Sessions::open(h).unwrap();
    let read = |s: &mut Sessions| -> Value {
        serde_json::from_str(&library_call(s, json!({"do":"bot","id":id})).unwrap()).unwrap()
    };
    let status = read(&mut s);
    assert_eq!(status["enabled"], false);
    let enable = json!({"do":"delegate","id":id,"project":place,"expected":status["expected"],"enabled":true});
    library_call(&mut s, enable.clone()).unwrap();
    assert!(crate::team::hat::candidates(h, &place, "Builder", false).is_empty());
    assert_eq!(
        crate::team::hat::candidates(h, &place, "Reviewer", true).len(),
        1
    );
    fs::write(team.soul(&id), "Updated").unwrap();
    assert_eq!(read(&mut s)["changed"], true);
    assert_eq!(library_call(&mut s, enable).unwrap_err(), "soul_changed");
}

#[test]
fn library_vault_regression_reserved() {
    let fx = TempFixture::new("bom");
    write_skill(
        fx.path(),
        "notes",
        "\u{feff}---\r\nname: nunchiro\r\n---",
        &[],
    );
    let roots = SkillRoots::new(vec![SkillRoot::trusted(fx.path(), SkillSource::Agents)]);
    assert!(SkillIndex::scan(&roots).is_empty());
}

#[test]
fn library_vault_regression_queue_and_revocation() {
    let fx = TempFixture::new("revoke");
    let h = fx.path();
    let mut s = Sessions::open(h).unwrap();
    let mut propose = || {
        let req=serde_json::from_value(json!({"op":"config_propose","proposal":{"key":"team.style","value":"one-plan","why":"test"}})).unwrap();
        let Reply::Text { text } = s.handle(req).unwrap() else {
            panic!()
        };
        text
    };
    let same = propose() == propose();
    let place = h.join("project");
    fs::create_dir(&place).unwrap();
    let team = crate::team::Team::open(h);
    let bot = serde_json::from_value(
        json!({"id":"","name":"Editor","kind":"claude","job":"Inspect","project":place}),
    )
    .unwrap();
    let id = team.save(None, bot).unwrap()[0].id.clone();
    let status = crate::team::delegation::status(h, &id).unwrap();
    let set = |enabled| {
        crate::team::delegation::set(
            h,
            &id,
            &place,
            status["expected"].as_str().unwrap(),
            enabled,
        )
    };
    set(true).unwrap();
    fs::remove_file(team.soul(&id)).unwrap();
    let off = set(false);
    assert!(same && off.is_ok(), "deduplicated={same}, disabled={off:?}");
    assert!(!h.join("team").join(id).join("delegation.json").exists());
}

#[test]
fn a_refused_mount_names_its_skill_and_the_reason() {
    let fx = TempFixture::new("named-refusal");
    write_skill(fx.path(), "notes", "# notes", &[]);
    let roots = SkillRoots::new(vec![SkillRoot::trusted(fx.path(), SkillSource::Agents)]);
    let good = SkillIndex::scan(&roots).get("notes").unwrap().clone();
    let named = |name: &str| SkillEntry {
        name: name.into(),
        ..good.clone()
    };
    let linked = SkillEntry {
        linked: true,
        ..good.clone()
    };
    let unsummed = SkillEntry {
        sha256: String::new(),
        ..good.clone()
    };
    for (mounts, name, why) in [
        (vec![linked], "notes", "link"),
        (vec![good.clone(), named("Notes")], "Notes", "same name"),
        (vec![named("Artifacts")], "Artifacts", "reserved"),
        (vec![named("a b")], "a b", "not a valid skill name"),
        (vec![unsummed], "notes", "checksum"),
    ] {
        let said = ProjectionPlan::new(mounts, Default::default(), vec![]).unwrap_err();
        assert!(
            said.starts_with("skill_scope_invalid: ") && said.contains(&format!("{name:?}")),
            "{said}"
        );
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn skill_scope_reason_distinguishes_staging_and_codex_settings() {
    let fx = TempFixture::new("private-copy");
    let home = fx.path();
    let plan = ProjectionPlan::default();
    project::stage(home, "worker", &plan).unwrap();
    assert_eq!(
        project::stage(home, "worker", &plan).unwrap_err(),
        "skill_scope_invalid: cannot stage private skills"
    );
    let config = home.join("config.toml");
    fs::write(&config, "[private-content").unwrap();
    assert_eq!(
        project::codex(home, &plan).unwrap_err(),
        "skill_scope_invalid: invalid Codex settings"
    );
    assert_eq!(fs::read_to_string(&config).unwrap(), "[private-content");
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    assert_eq!(
        project::codex(home, &plan).unwrap_err(),
        "skill_scope_invalid: cannot read Codex settings"
    );
}

#[test]
fn an_unreadable_account_folder_is_named_when_a_start_is_refused() {
    let fx = TempFixture::new("named-config");
    fs::write(fx.path().join("skills"), "a file").unwrap();
    fs::write(fx.path().join("settings.json"), "{").unwrap();
    let skills = project::global_skills(&fx.path().join("skills")).unwrap_err();
    let plugins = project::plugins(fx.path(), true).unwrap_err();
    for (said, what) in [
        (skills, "the personal skills folder"),
        (plugins, "the plugin list settings.json"),
    ] {
        assert_eq!(said, format!("skill_scope_invalid: {what} cannot be read"));
    }
}
