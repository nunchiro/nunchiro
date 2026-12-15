use super::*;
use crate::api::{EffectiveGrants, NativeMcp};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

fn scratch(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("nunchiro-acp-mcp-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn stdio_config_validates_and_encodes_per_acp_spec() {
    let servers = vec![AcpMcpServer {
        name: "docs-mcp".into(),
        command: "/usr/local/bin/docs-mcp".into(),
        args: vec!["--stdio".into(), "--readonly".into()],
    }];
    let resolved = encode_bounded(&servers);
    assert!(resolved.dropped.is_empty());
    assert_eq!(resolved.sent_names, vec!["docs-mcp".to_string()]);
    assert_eq!(
        resolved.wire,
        vec![json!({
            "name": "docs-mcp",
            "command": "/usr/local/bin/docs-mcp",
            "args": ["--stdio", "--readonly"],
            "env": [],
        })]
    );
}

#[test]
fn validation_rejects_bad_names_relative_commands_and_control_chars() {
    assert!(
        AcpMcpServer {
            name: "bad name".into(),
            command: "/bin/echo".into(),
            args: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer {
            name: "bare".into(),
            command: "npx".into(),
            args: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer {
            name: "rel".into(),
            command: "./bin/mcp".into(),
            args: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer {
            name: "dotdot".into(),
            command: "/usr/local/../bin/mcp".into(),
            args: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer {
            name: "ctrl".into(),
            command: "/bin/echo\n--evil".into(),
            args: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer {
            name: "argctrl".into(),
            command: "/bin/echo".into(),
            args: vec!["ok".into(), "bad\0arg".into()],
        }
        .validate()
        .is_err()
    );
}

#[test]
fn resolve_executable_in_resolves_bare_names_on_path_and_refuses_missing_or_relative() {
    let dir = scratch("resolve-exec");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let fake_npx = bin_dir.join("npx");
    fs::write(&fake_npx, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&fake_npx, fs::Permissions::from_mode(0o755)).unwrap();

    let non_exec = bin_dir.join("not-exec");
    fs::write(&non_exec, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&non_exec, fs::Permissions::from_mode(0o644)).unwrap();

    let path_env = OsString::from(format!("relative/bin:{}", bin_dir.display()));

    // Bare command on PATH resolves to its absolute path.
    assert_eq!(
        resolve_executable_in("npx", Some(&path_env)),
        Some(fake_npx.to_str().unwrap().to_string())
    );
    // Existing absolute executable passes as-is.
    assert_eq!(
        resolve_executable_in(fake_npx.to_str().unwrap(), Some(&path_env)),
        Some(fake_npx.to_str().unwrap().to_string())
    );
    // Non-executable file, missing binary, relative path, and `..` are refused.
    assert_eq!(resolve_executable_in("not-exec", Some(&path_env)), None);
    assert_eq!(
        resolve_executable_in(non_exec.to_str().unwrap(), Some(&path_env)),
        None
    );
    assert_eq!(
        resolve_executable_in("no-such-mcp-bin", Some(&path_env)),
        None
    );
    assert_eq!(resolve_executable_in("./npx", Some(&path_env)), None);
    assert_eq!(resolve_executable_in("../npx", Some(&path_env)), None);
    assert_eq!(resolve_executable_in("..", Some(&path_env)), None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn encode_bounded_keeps_largest_valid_prefix_for_count_and_payload_limits_and_reports_drops() {
    // Duplicate drops only the duplicate while keeping the first entry.
    let dup = vec![
        AcpMcpServer {
            name: "same".into(),
            command: "/bin/echo".into(),
            args: vec!["a".into()],
        },
        AcpMcpServer {
            name: "same".into(),
            command: "/bin/echo".into(),
            args: vec!["b".into()],
        },
        AcpMcpServer {
            name: "other".into(),
            command: "/bin/echo".into(),
            args: vec![],
        },
    ];
    let res_dup = encode_bounded(&dup);
    assert_eq!(res_dup.sent_names, vec!["same", "other"]);
    assert_eq!(res_dup.dropped.len(), 1);
    assert_eq!(res_dup.dropped[0].0, "same");

    // Over MAX_ACP_MCP_SERVERS keeps the first 32 and records overflow drops.
    let too_many: Vec<AcpMcpServer> = (0..=MAX_ACP_MCP_SERVERS + 1)
        .map(|i| AcpMcpServer {
            name: format!("srv-{i:02}"),
            command: "/bin/echo".into(),
            args: vec![],
        })
        .collect();
    let res_many = encode_bounded(&too_many);
    assert_eq!(res_many.wire.len(), MAX_ACP_MCP_SERVERS);
    assert_eq!(res_many.sent_names.len(), MAX_ACP_MCP_SERVERS);
    assert_eq!(res_many.dropped.len(), 2);
    assert_eq!(
        res_many.dropped[0].0,
        format!("srv-{:02}", MAX_ACP_MCP_SERVERS)
    );

    // Over 64 KiB retains the largest valid prefix that fits (never drops earlier valid servers).
    let big_arg = "x".repeat(MAX_ACP_MCP_ARG_BYTES);
    let mut over_budget = Vec::new();
    for i in 0..5 {
        over_budget.push(AcpMcpServer {
            name: format!("chunk-{i}"),
            command: "/bin/echo".into(),
            args: vec![
                big_arg.clone(),
                big_arg.clone(),
                big_arg.clone(),
                big_arg.clone(),
            ],
        });
    }
    let res_budget = encode_bounded(&over_budget);
    assert!(
        !res_budget.wire.is_empty(),
        "must retain valid prefix that fits within 64 KiB"
    );
    assert!(
        res_budget.wire.len() < over_budget.len(),
        "later entries pushing past 64 KiB must be dropped"
    );
    assert_eq!(res_budget.sent_names.len(), res_budget.wire.len());
    assert_eq!(
        res_budget.sent_names.len() + res_budget.dropped.len(),
        over_budget.len()
    );
    let serialized = serde_json::Value::Array(res_budget.wire.clone()).to_string();
    assert!(
        serialized.len() <= MAX_ACP_MCP_PAYLOAD_BYTES,
        "encoded wire array must stay within 64 KiB ({})",
        serialized.len()
    );
}

#[test]
fn resolve_for_launch_enforces_default_deny_absolute_resolution_and_sealed_intersection() {
    let home = scratch("resolve");
    crate::extensions::mcp_add_scoped(
        &home,
        "granted-srv",
        &["/bin/echo".into(), "ok".into()],
        None,
        false,
    )
    .unwrap();
    // Bare command name on PATH (`sh`) resolves to an absolute path.
    crate::extensions::mcp_add_scoped(
        &home,
        "bare-cmd-srv",
        &["sh".into(), "-c".into(), "true".into()],
        None,
        false,
    )
    .unwrap();
    // Non-existent command must be dropped and reported, not sent raw.
    crate::extensions::mcp_add_scoped(
        &home,
        "missing-bin-srv",
        &["nunchiro-nonexistent-mcp-bin-xyz".into()],
        None,
        false,
    )
    .unwrap();
    crate::extensions::mcp_add_scoped(
        &home,
        "ungranted-srv",
        &["/bin/echo".into(), "secret".into()],
        None,
        false,
    )
    .unwrap();

    // Default-deny when effective_grants is absent or empty.
    assert!(resolve_for_launch(&home, None).wire.is_empty());
    let empty = EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    };
    assert!(resolve_for_launch(&home, Some(&empty)).wire.is_empty());

    // Only explicitly granted, sealed, and resolvable servers pass through; bare command becomes absolute.
    let grants = EffectiveGrants {
        mcp_servers: vec![
            "granted-srv".into(),
            "bare-cmd-srv".into(),
            "missing-bin-srv".into(),
            "unknown-srv".into(),
        ],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    };
    let resolved = resolve_for_launch(&home, Some(&grants));
    assert_eq!(resolved.sent_names, vec!["bare-cmd-srv", "granted-srv"]);
    assert_eq!(resolved.wire.len(), 2);
    let bare_cmd = resolved.wire[0]["command"].as_str().unwrap();
    assert!(
        Path::new(bare_cmd).is_absolute(),
        "bare command must be resolved to absolute path: {bare_cmd}"
    );
    assert_eq!(
        resolved.wire[1],
        json!({
            "name": "granted-srv",
            "command": "/bin/echo",
            "args": ["ok"],
            "env": [],
        })
    );
    // Both missing-bin-srv and unknown-srv were explicitly logged & recorded as dropped.
    let dropped_names: BTreeSet<&str> = resolved.dropped.iter().map(|(n, _)| n.as_str()).collect();
    assert!(dropped_names.contains("missing-bin-srv"));
    assert!(dropped_names.contains("unknown-srv"));

    // Tampering with granted-srv in mcp.json breaks its HMAC seal and drops it fail-closed
    // while leaving untampered sealed servers intact.
    let mcp_path = home.join("extensions/mcp.json");
    let mut doc: Value = serde_json::from_slice(&fs::read(&mcp_path).unwrap()).unwrap();
    doc["mcpServers"]["granted-srv"]["args"] = json!(["tampered"]);
    fs::write(&mcp_path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    let tampered = resolve_for_launch(&home, Some(&grants));
    assert_eq!(tampered.sent_names, vec!["bare-cmd-srv"]);
    assert_eq!(tampered.wire.len(), 1);
    let tampered_drops: BTreeSet<&str> = tampered.dropped.iter().map(|(n, _)| n.as_str()).collect();
    assert!(tampered_drops.contains("granted-srv"));

    let _ = fs::remove_dir_all(&home);
}
