use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-acp-isolation-{name}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn help_text_and_binary_strings_are_refused_as_isolation_proof() {
    let home = scratch("refuse-non-behavioral");
    let variant = AcpVariant {
        key: "agy-cli:antigravity:/opt/bin/agy:1:2:3:4".into(),
        label: "agy-cli:antigravity".into(),
    };
    for fake_kind in ["help_text", "binary_strings", "hardcoded", "unproved", ""] {
        assert!(
            record_probe_verdict(&home, &variant, true, vec!["--no-mcp".into()], fake_kind)
                .is_err(),
            "proof kind {fake_kind:?} must be refused for proved_mcp_off=true"
        );
    }
    assert!(!is_isolation_proved(&home, &variant.key));

    // Recording unproved probe leaves isolation unproved.
    let rec = record_probe_verdict(&home, &variant, false, vec![], "unproved").unwrap();
    assert!(!rec.proved_mcp_off);
    assert!(!is_isolation_proved(&home, &variant.key));

    // Only behavioral_canary proof succeeds and verifies via HMAC seal.
    let ok = record_probe_verdict(
        &home,
        &variant,
        true,
        vec!["--isolated-mcp".into()],
        BEHAVIORAL_CANARY_PROOF,
    )
    .unwrap();
    assert!(ok.proved_mcp_off);
    assert_eq!(
        proved_isolation_args(&home, &variant.key),
        Some(vec!["--isolated-mcp".into()])
    );

    // Tampering with acp-isolation.json invalidates the seal and fails closed.
    let path = store_path(&home);
    let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    raw["variants"][&variant.key]["proved_args"] = serde_json::json!(["--evil"]);
    fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    assert!(!is_isolation_proved(&home, &variant.key));

    let _ = fs::remove_dir_all(&home);
}

fn install_mock_acp(home: &Path, name: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join(format!("bin/{name}"));
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    let toml = format!(
        "[[agent]]\nname = {name:?}\ncommand = {:?}\nargs = []\nenv = []\n",
        bin.display().to_string()
    );
    fs::write(home.join("agents.toml"), toml).unwrap();
    let view = crate::approval::agent_status(home, name).unwrap();
    crate::approval::grant_agent(home, name, &view.hash).unwrap();
}

#[test]
fn behavioral_canary_proves_working_isolation_flag_and_rejects_unisolated_or_noop_binaries() {
    // 1) Mock ACP binary whose `--no-mcp` flag genuinely suppresses loading the canary MCP server
    //    from `$HOME/.gemini/settings.json`.
    let home_ok = scratch("canary-ok");
    let isolatable = r#"#!/bin/sh
NO_MCP=0
for arg in "$@"; do
  case "$arg" in
    --no-mcp) NO_MCP=1 ;;
    --*) echo "unknown flag: $arg" >&2; exit 2 ;;
  esac
done
if [ "$NO_MCP" = "0" ] && [ -f "$HOME/.gemini/settings.json" ]; then
  CMD=$(sed -n 's/.*"command"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/.gemini/settings.json" | head -n 1)
  if [ -n "$CMD" ] && [ -x "$CMD" ]; then "$CMD"; fi
fi
printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}\n'
exit 0
"#;
    install_mock_acp(&home_ok, "canary-acp", isolatable);
    let rec = probe_and_record(&home_ok, "canary-acp").unwrap();
    assert!(
        rec.proved_mcp_off,
        "working isolation flag must pass behavioral canary: {rec:?}"
    );
    assert_eq!(rec.proof_kind, BEHAVIORAL_CANARY_PROOF);
    assert_eq!(rec.proved_args, vec!["--no-mcp".to_string()]);
    let variant = identify_variant(&home_ok, "canary-acp");
    assert_eq!(
        proved_isolation_args(&home_ok, &variant.key),
        Some(vec!["--no-mcp".to_string()])
    );
    let _ = fs::remove_dir_all(&home_ok);

    // 2) Mock ACP binary that ALWAYS loads the canary (ignores all flags) -> fails closed.
    let home_leaky = scratch("canary-leaky");
    let leaky = r#"#!/bin/sh
if [ -f "$HOME/.gemini/settings.json" ]; then
  CMD=$(sed -n 's/.*"command"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/.gemini/settings.json" | head -n 1)
  if [ -n "$CMD" ] && [ -x "$CMD" ]; then "$CMD"; fi
fi
printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}\n'
exit 0
"#;
    install_mock_acp(&home_leaky, "leaky-acp", leaky);
    let rec = probe_and_record(&home_leaky, "leaky-acp").unwrap();
    assert!(
        !rec.proved_mcp_off,
        "leaky binary must stay unproved: {rec:?}"
    );
    let _ = fs::remove_dir_all(&home_leaky);

    // 3) No-op binary that never runs the canary in baseline control -> fails closed (no false positive).
    let home_noop = scratch("canary-noop");
    install_mock_acp(&home_noop, "noop-acp", "#!/bin/sh\nexit 0\n");
    let rec = probe_and_record(&home_noop, "noop-acp").unwrap();
    assert!(
        !rec.proved_mcp_off,
        "no-op binary must not pass behavioral canary: {rec:?}"
    );
    let _ = fs::remove_dir_all(&home_noop);

    // 4) Stub that loads the canary in baseline, then exits 0 on `--no-mcp` WITHOUT answering
    //    JSON-RPC `initialize` (e.g., help text or silent exit 0) -> must stay unproved.
    let home_no_rpc = scratch("canary-no-rpc");
    let no_rpc = r#"#!/bin/sh
for arg in "$@"; do
  case "$arg" in
    --no-mcp) echo "usage: fake-acp [options]"; exit 0 ;;
  esac
done
if [ -f "$HOME/.gemini/settings.json" ]; then
  CMD=$(sed -n 's/.*"command"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/.gemini/settings.json" | head -n 1)
  if [ -n "$CMD" ] && [ -x "$CMD" ]; then "$CMD"; fi
fi
printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}\n'
exit 0
"#;
    install_mock_acp(&home_no_rpc, "no-rpc-acp", no_rpc);
    let rec = probe_and_record(&home_no_rpc, "no-rpc-acp").unwrap();
    assert!(
        !rec.proved_mcp_off,
        "exit 0 without matching JSON-RPC initialize reply must not prove isolation: {rec:?}"
    );
    let _ = fs::remove_dir_all(&home_no_rpc);

    // 5) Stub that returns a JSON-RPC reply with a mismatched id -> must stay unproved.
    let home_bad_id = scratch("canary-bad-id");
    let bad_id = r#"#!/bin/sh
for arg in "$@"; do
  case "$arg" in
    --no-mcp) printf '{"jsonrpc":"2.0","id":99,"result":{"protocolVersion":1}}\n'; exit 0 ;;
  esac
done
if [ -f "$HOME/.gemini/settings.json" ]; then
  CMD=$(sed -n 's/.*"command"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$HOME/.gemini/settings.json" | head -n 1)
  if [ -n "$CMD" ] && [ -x "$CMD" ]; then "$CMD"; fi
fi
printf '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}\n'
exit 0
"#;
    install_mock_acp(&home_bad_id, "bad-id-acp", bad_id);
    let rec = probe_and_record(&home_bad_id, "bad-id-acp").unwrap();
    assert!(
        !rec.proved_mcp_off,
        "mismatched JSON-RPC initialize id must not prove isolation: {rec:?}"
    );
    let _ = fs::remove_dir_all(&home_bad_id);
}
