use super::*;
use crate::api::{EffectiveGrants, NativeMcp};
use std::fs;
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
fn stdio_and_http_configs_validate_and_encode_per_acp_spec() {
    let servers = vec![
        AcpMcpServer::Stdio {
            name: "docs-mcp".into(),
            command: "/usr/local/bin/docs-mcp".into(),
            args: vec!["--stdio".into(), "--readonly".into()],
            env: vec![],
        },
        AcpMcpServer::Http {
            name: "local_api".into(),
            url: "http://127.0.0.1:8765/mcp".into(),
            headers: vec![AcpMcpHeader {
                name: "X-Client".into(),
                value: "nunchiro".into(),
            }],
        },
        AcpMcpServer::Http {
            name: "remote-tls".into(),
            url: "https://mcp.example.test/v1".into(),
            headers: vec![],
        },
    ];
    let wire = encode_servers(&servers).unwrap();
    assert_eq!(wire.len(), 3);
    assert_eq!(
        wire[0],
        json!({
            "name": "docs-mcp",
            "command": "/usr/local/bin/docs-mcp",
            "args": ["--stdio", "--readonly"],
            "env": [],
        })
    );
    assert_eq!(
        wire[1],
        json!({
            "type": "http",
            "name": "local_api",
            "url": "http://127.0.0.1:8765/mcp",
            "headers": [{"name": "X-Client", "value": "nunchiro"}],
        })
    );
    assert_eq!(
        wire[2],
        json!({
            "type": "http",
            "name": "remote-tls",
            "url": "https://mcp.example.test/v1",
            "headers": [],
        })
    );
}

#[test]
fn validation_rejects_control_chars_bad_urls_duplicates_and_oversized_shapes() {
    assert!(
        AcpMcpServer::Stdio {
            name: "bad name".into(),
            command: "mcp".into(),
            args: vec![],
            env: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer::Stdio {
            name: "ctrl".into(),
            command: "mcp\n--evil".into(),
            args: vec![],
            env: vec![],
        }
        .validate()
        .is_err()
    );
    assert!(
        AcpMcpServer::Stdio {
            name: "argctrl".into(),
            command: "mcp".into(),
            args: vec!["ok".into(), "bad\0arg".into()],
            env: vec![],
        }
        .validate()
        .is_err()
    );
    for bad_url in [
        "http://example.com/mcp",
        "https://user:pass@example.com/mcp",
        "file:///etc/passwd",
        "https://example.com/mcp\r\nX-Injected: 1",
        "https://example.com/with space",
    ] {
        assert!(
            AcpMcpServer::Http {
                name: "net".into(),
                url: bad_url.into(),
                headers: vec![],
            }
            .validate()
            .is_err(),
            "url must be rejected: {bad_url}"
        );
    }
    let dup = vec![
        AcpMcpServer::Stdio {
            name: "same".into(),
            command: "a".into(),
            args: vec![],
            env: vec![],
        },
        AcpMcpServer::Stdio {
            name: "same".into(),
            command: "b".into(),
            args: vec![],
            env: vec![],
        },
    ];
    assert!(encode_servers(&dup).is_err());

    let too_many: Vec<AcpMcpServer> = (0..=MAX_ACP_MCP_SERVERS)
        .map(|i| AcpMcpServer::Stdio {
            name: format!("srv-{i}"),
            command: "mcp".into(),
            args: vec![],
            env: vec![],
        })
        .collect();
    assert!(encode_servers(&too_many).is_err());
}

#[test]
fn resolve_for_launch_enforces_default_deny_and_sealed_intersection() {
    let home = scratch("resolve");
    crate::extensions::mcp_add_scoped(
        &home,
        "granted-srv",
        &["/bin/echo".into(), "ok".into()],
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
    assert!(resolve_for_launch(&home, None).is_empty());
    let empty = EffectiveGrants {
        mcp_servers: vec![],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    };
    assert!(resolve_for_launch(&home, Some(&empty)).is_empty());

    // Only explicitly granted & sealed servers pass through; ungranted and unknown names are excluded.
    let grants = EffectiveGrants {
        mcp_servers: vec!["granted-srv".into(), "unknown-srv".into()],
        skills: vec![],
        native_mcp: NativeMcp::Off,
        home_connectors: false,
    };
    let wire = resolve_for_launch(&home, Some(&grants));
    assert_eq!(
        wire,
        vec![json!({
            "name": "granted-srv",
            "command": "/bin/echo",
            "args": ["ok"],
            "env": [],
        })]
    );

    // Tampering with mcp.json breaks the HMAC seal and excludes the server fail-closed.
    let mcp_path = home.join("extensions/mcp.json");
    let mut doc: Value = serde_json::from_slice(&fs::read(&mcp_path).unwrap()).unwrap();
    doc["mcpServers"]["granted-srv"]["args"] = json!(["tampered"]);
    fs::write(&mcp_path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    assert!(resolve_for_launch(&home, Some(&grants)).is_empty());

    let _ = fs::remove_dir_all(&home);
}
