use super::*;

#[test]
fn openrouter_known_entry_parses_as_service_without_opencode_command() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("acp-service-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let list = rows(&dir).unwrap();
    let or = list
        .iter()
        .find(|r| r.name == "openrouter")
        .expect("openrouter in curated 5");
    assert_eq!(or.source, "service");
    assert!(
        or.command.is_empty(),
        "openrouter service entry must not carry a fake opencode command, got {:?}",
        or.command
    );
    assert!(
        or.args.is_empty(),
        "openrouter service entry must have no args"
    );
    assert!(
        !or.acp,
        "openrouter service entry must not be marked acp=true"
    );
    assert_eq!(
        config::known_command("openrouter"),
        None,
        "known_command must return None for service entries"
    );
    assert!(
        !include_str!("known.toml").contains("opencode"),
        "known.toml must not reference opencode"
    );
    // Validated parser rejects a service entry that tries to declare a command or acp = true.
    let bad_service = r#"
[[known]]
name = "badsvc"
label = "Bad"
command = "opencode"
install_url = "https://example.com"
service = true
"#;
    assert!(parse_known_toml(bad_service).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
