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
