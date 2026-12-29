use super::*;

#[test]
fn codex_0_178_clean_config_allows_hooks_while_custom_keys_withhold() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("codex-cfg-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("config.toml");
    let clean = "model = \"example-model\"\nmodel_reasoning_effort = \"high\"\nmodel_reasoning_summary = \"auto\"\nmodel_verbosity = \"medium\"\npersonality = \"pragmatic\"\nservice_tier = \"default\"\napprovals_reviewer = \"user\"\ncheck_for_update_on_startup = false\n[tui]\nstatus_line = [\"model\"]\nstatus_line_use_colors = true\nscreen_reader_detection_done = true\n[projects.\"/tmp/demo\"]\ntrust_level = \"trusted\"\n";
    fs::write(&cfg, clean).unwrap();
    assert!(
        codex_written_config(&cfg),
        "clean codex 0.178 config.toml should allow hooks"
    );
    for bad in [
        "hooks = {}\n",
        "profile = \"custom\"\n",
        "notify = [\"echo\"]\n",
        "unknown_future_key = \"x\"\n",
    ] {
        let text = format!("{bad}{clean}");
        let key = bad.split('=').next().unwrap().trim();
        assert!(text.parse::<toml::Table>().unwrap().contains_key(key));
        fs::write(&cfg, &text).unwrap();
        assert!(
            !codex_written_config(&cfg),
            "top-level {bad:?} must withhold"
        );
    }
    for bad in ["[plugins]\nfoo = true\n", "[features]\nhooks = true\n"] {
        let text = format!("{clean}\n{bad}");
        let key = bad.lines().next().unwrap().trim_matches(['[', ']']);
        assert!(text.parse::<toml::Table>().unwrap().contains_key(key));
        fs::write(&cfg, &text).unwrap();
        assert!(!codex_written_config(&cfg), "table {bad:?} must withhold");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn codex_skill_list_accepts_path_rules_and_only_the_known_legacy_field() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    let rule = "[[skills.config]]\npath = '/tmp/notes/SKILL.md'\nenabled = false\n";
    for (extra, accepted) in [
        ("", true),
        ("name = 'notes'", true),
        ("name = true", false),
        ("hook = 'bad'", false),
        ("name = 'notes'\nhook = 'bad'", false),
    ] {
        fs::write(&cfg, format!("{rule}{extra}")).unwrap();
        assert_eq!(codex_written_config(&cfg), accepted, "{extra:?}");
    }
}

#[test]
fn codex_skills_config_denylist_preserves_codex_hooks_exclusive() {
    // The hook check walks project ancestors. Keep the fixture outside a checkout
    // that may inherit the developer's own Codex plugins or configuration.
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let codex_home = root.join("codex-home");
    let seat_home = root.join("seat-home");
    let project = root.join("project");
    fs::create_dir_all(&codex_home).unwrap();
    fs::create_dir_all(&seat_home).unwrap();
    fs::create_dir_all(&project).unwrap();

    // Allowed skills.config denylist + safe shell_environment_policy + model_providers.openrouter
    let seat_cfg = r#"
model_provider = "openrouter"
sandbox_mode = "read-only"

[model_providers.openrouter]
name = "OpenRouter"
base_url = "https://openrouter.ai/api/v1"
env_key = "OPENROUTER_API_KEY"
wire_api = "responses"

[shell_environment_policy]
inherit = "core"
ignore_default_excludes = false
exclude = ["OPENROUTER_API_KEY", "OPENROUTER_*"]
include_only = ["PATH", "HOME"]

[[skills.config]]
path = "/tmp/example/SKILL.md"
name = "code-review"
enabled = false
"#;
    fs::write(seat_home.join("config.toml"), seat_cfg).unwrap();
    assert!(
        codex_hooks_exclusive(&project, &project, Some(&codex_home), Some(&seat_home)),
        "skills.config denylist and safe shell_environment_policy must preserve codex_hooks_exclusive"
    );

    // Unsafe shell_environment_policy fields (`set`, `experimental_use_profile`) and unknown skills fields must withhold.
    for unsafe_block in [
        "\n[shell_environment_policy.set]\nLD_PRELOAD = \"/tmp/bad.so\"\n",
        "\n[shell_environment_policy]\nexperimental_use_profile = true\n",
        "\n[[skills.config]]\npath = \"/tmp/a\"\nhook = \"bad\"\n",
        "\n[skills]\nunknown_future = true\n",
    ] {
        fs::write(
            seat_home.join("config.toml"),
            format!("sandbox_mode = \"read-only\"{unsafe_block}"),
        )
        .unwrap();
        assert!(
            !codex_hooks_exclusive(&project, &project, Some(&codex_home), Some(&seat_home)),
            "unsafe config must withhold hooks: {unsafe_block:?}"
        );
    }
}

#[test]
fn codex_config_rejects_scalar_or_non_table_skills_config_and_unknown_policy_keys() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("codex-skills-strict-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("config.toml");

    for bad in [
        "[skills]\nconfig = \"x\"\n",
        "[skills]\nconfig = [\"x\"]\n",
        "[[skills.config]]\npath = 123\n",
        "[[skills.config]]\nname = true\n",
        "[[skills.config]]\nenabled = \"false\"\n",
        "[shell_environment_policy]\nfilters = [\"FOO\"]\n",
    ] {
        fs::write(&cfg, bad).unwrap();
        assert!(
            !codex_written_config(&cfg),
            "must reject invalid skills.config or unknown shell_environment_policy key: {bad:?}"
        );
    }

    fs::remove_dir_all(&dir).unwrap();
}
