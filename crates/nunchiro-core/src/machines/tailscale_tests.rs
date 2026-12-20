use super::*;
use crate::machines::aliases::{Alias, merge_tailscale};
use std::{fs, os::unix::fs::PermissionsExt};

#[test]
fn tailscale_ip_and_host_classification_covers_cgnat_ula_magicdns_and_non_tailscale() {
    for ts in [
        "100.64.0.1",
        "100.88.12.34",
        "100.127.255.254",
        "fd7a:115c:a1e0::1",
        "[fd7a:115c:a1e0::42]",
        "macbook.tail1234.ts.net",
        "MacBook.Tail1234.TS.NET.",
    ] {
        assert!(is_tailscale_host(ts), "expected tailscale host for {ts}");
        assert_eq!(classify_host(Some(ts), "alias"), "tailscale");
    }
    for non_ts in [
        "",
        ".ts.net",
        "ts.net",
        "100.63.255.255",
        "100.128.0.1",
        "192.168.1.42",
        "10.0.0.5",
        "127.0.0.1",
        "fd7a:115c:a1e1::1",
        "macbook.local",
        "example.com",
    ] {
        assert!(
            !is_tailscale_host(non_ts),
            "expected non-tailscale host for {non_ts}"
        );
        assert_eq!(classify_host(Some(non_ts), "alias"), "ssh");
    }
    assert!(is_tailscale_transport("tailscale"));
    assert!(is_tailscale_transport("ssh+tailscale"));
    assert!(is_tailscale_transport("Tailscale"));
    assert!(!is_tailscale_transport("ssh"));
}

#[test]
fn parse_peers_skips_self_rejects_injection_and_orders_online_first() {
    let fixture = r#"{
        "Self": {
            "ID": "self-1",
            "HostName": "my-mini",
            "DNSName": "my-mini.tail1234.ts.net.",
            "TailscaleIPs": ["100.64.0.10", "fd7a:115c:a1e0::10"],
            "PublicKey": "nodekey:secret-self-key"
        },
        "Peer": {
            "nodekey:selfdup": {
                "ID": "self-1",
                "HostName": "my-mini",
                "DNSName": "my-mini.tail1234.ts.net.",
                "TailscaleIPs": ["100.64.0.10"],
                "Online": true,
                "OS": "macOS"
            },
            "nodekey:offline-box": {
                "ID": "p-off",
                "HostName": "alpha-box",
                "DNSName": "alpha-box.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.0.2"],
                "Online": false,
                "OS": "linux"
            },
            "nodekey:online-book": {
                "ID": "p-on",
                "HostName": "macbook",
                "DNSName": "macbook.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.0.5", "fd7a:115c:a1e0::5"],
                "Online": true,
                "OS": "macOS",
                "PublicKey": "nodekey:never-leak"
            },
            "nodekey:ip-only": {
                "ID": "p-ip",
                "HostName": "lab-gpu",
                "DNSName": "",
                "TailscaleIPs": ["100.100.1.9"],
                "Online": true,
                "OS": "linux"
            },
            "nodekey:empty": {
                "ID": "p-empty",
                "HostName": "no-addr",
                "DNSName": "",
                "TailscaleIPs": [],
                "Online": true
            },
            "nodekey:evil-host": {
                "ID": "p-evil",
                "HostName": "-oProxyCommand=sh",
                "DNSName": "-oProxyCommand=evil.ts.net.",
                "TailscaleIPs": ["not-an-ip"],
                "Online": true
            },
            "nodekey:evil-chars": {
                "ID": "p-evil2",
                "HostName": "box;rm -rf /",
                "DNSName": "good.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.0.99"],
                "Online": true
            }
        }
    }"#;

    let peers = parse_peers(fixture);
    let names: Vec<&str> = peers.iter().map(|p| p.name.as_str()).collect();
    // Online peers first (sorted alphabetically), then offline.
    // evil-host is rejected completely; evil-chars falls back to valid DNS label "good" without any shell metachars.
    assert_eq!(names, vec!["good", "lab-gpu", "macbook", "alpha-box"]);
    assert_eq!(peers[0].host, "good.tail1234.ts.net");
    assert_eq!(peers[1].host, "100.100.1.9");
    assert_eq!(peers[2].host, "macbook.tail1234.ts.net");
    assert_eq!(peers[2].ipv4.as_deref(), Some("100.88.0.5"));
    assert!(peers[2].online);
    assert!(!peers[3].online);
    assert_eq!(
        classify_transport(Some("macbook"), "alias", &peers),
        "tailscale"
    );
    assert_eq!(classify_transport(Some("10.0.0.5"), "lan", &peers), "ssh");
}

#[test]
fn merge_tailscale_dedups_ssh_aliases_and_preserves_distinct_peers() {
    let ssh_aliases = vec![
        Alias {
            name: "mbp".into(),
            host: Some("100.88.0.5".into()),
            user: Some("alice".into()),
            ..Default::default()
        },
        Alias {
            name: "lan-server".into(),
            host: Some("192.168.1.9".into()),
            user: None,
            ..Default::default()
        },
    ];
    let peers = vec![
        TailscalePeer {
            name: "macbook".into(),
            host: "macbook.tail1234.ts.net".into(),
            dns_name: Some("macbook.tail1234.ts.net".into()),
            ipv4: Some("100.88.0.5".into()),
            all_ips: vec!["100.88.0.5".into()],
            online: true,
            os: Some("macOS".into()),
        },
        TailscalePeer {
            name: "studio".into(),
            host: "studio.tail1234.ts.net".into(),
            dns_name: Some("studio.tail1234.ts.net".into()),
            ipv4: Some("100.88.0.9".into()),
            all_ips: vec!["100.88.0.9".into()],
            online: true,
            os: Some("macOS".into()),
        },
        TailscalePeer {
            name: "already-linked".into(),
            host: "already.tail1234.ts.net".into(),
            dns_name: Some("already.tail1234.ts.net".into()),
            ipv4: Some("100.88.0.11".into()),
            all_ips: vec!["100.88.0.11".into()],
            online: true,
            os: Some("linux".into()),
        },
    ];

    let merged = merge_tailscale(
        ssh_aliases,
        peers,
        &["linked-box".into()],
        &["100.88.0.11".into()],
        &[],
    );
    assert_eq!(merged.len(), 3);

    // SSH alias pointing at 100.88.0.5 is annotated as tailscale rather than duplicated.
    let mbp = merged.iter().find(|a| a.name == "mbp").unwrap();
    assert_eq!(mbp.source.as_deref(), Some("ssh"));
    assert_eq!(mbp.transport.as_deref(), Some("tailscale"));
    assert_eq!(mbp.online, Some(true));
    assert_eq!(mbp.tailscale_ip.as_deref(), Some("100.88.0.5"));

    // Plain LAN SSH alias stays ssh.
    let lan = merged.iter().find(|a| a.name == "lan-server").unwrap();
    assert_eq!(lan.source.as_deref(), Some("ssh"));
    assert_eq!(lan.transport, None);

    // Unlinked Tailscale peer appears with source=tailscale and MagicDNS host.
    let studio = merged.iter().find(|a| a.name == "studio").unwrap();
    assert_eq!(studio.source.as_deref(), Some("tailscale"));
    assert_eq!(studio.transport.as_deref(), Some("tailscale"));
    assert_eq!(studio.host.as_deref(), Some("studio.tail1234.ts.net"));
    assert_eq!(studio.tailscale_ip.as_deref(), Some("100.88.0.9"));

    // Peer whose IP is already linked is omitted.
    assert!(merged.iter().all(|a| a.name != "already-linked"));
}

#[test]
fn discover_peers_with_missing_or_failing_cli_gracefully_returns_empty() {
    assert!(discover_peers_with_bin(None).is_empty());
    assert!(discover_peers_with_bin(Some(Path::new("/nonexistent/tailscale-bin"))).is_empty());

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("ts-cli-test-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&dir).unwrap();

    let failing = dir.join("fail-ts");
    fs::write(&failing, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&failing, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(discover_peers_with_bin(Some(&failing)).is_empty());

    let ok_bin = dir.join("ok-ts");
    fs::write(
        &ok_bin,
        "#!/bin/sh\ncat <<'EOF'\n{\"Peer\":{\"k\":{\"ID\":\"1\",\"HostName\":\"mini-peer\",\"DNSName\":\"mini-peer.tail9.ts.net.\",\"TailscaleIPs\":[\"100.77.1.2\"],\"Online\":true}}}\nEOF\n",
    )
    .unwrap();
    fs::set_permissions(&ok_bin, fs::Permissions::from_mode(0o755)).unwrap();
    let peers = discover_peers_with_bin(Some(&ok_bin));
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].name, "mini-peer");
    assert_eq!(peers[0].host, "mini-peer.tail9.ts.net");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lan_ssh_alias_with_explicit_hostname_keeps_ssh_and_does_not_hide_tailscale_peer() {
    let ssh_aliases = vec![Alias {
        name: "macbook".into(),
        host: Some("192.168.1.5".into()),
        user: Some("alice".into()),
        ..Default::default()
    }];
    let peers = vec![TailscalePeer {
        name: "macbook".into(),
        host: "macbook.tail1234.ts.net".into(),
        dns_name: Some("macbook.tail1234.ts.net".into()),
        ipv4: Some("100.88.0.5".into()),
        all_ips: vec!["100.88.0.5".into()],
        online: true,
        os: Some("macOS".into()),
    }];

    let merged = merge_tailscale(ssh_aliases, peers, &[], &[], &[]);
    let ssh_entry = merged
        .iter()
        .find(|a| a.name == "macbook" && a.source.as_deref() == Some("ssh"))
        .expect("LAN SSH alias macbook must stay in list");
    assert_eq!(
        ssh_entry.transport, None,
        "LAN SSH alias with explicit HostName 192.168.1.5 must not get Tailscale label"
    );
    let ts_entry = merged
        .iter()
        .find(|a| a.source.as_deref() == Some("tailscale"))
        .expect("Tailscale peer macbook.tail1234.ts.net must remain visible in Tailscale group");
    assert_eq!(ts_entry.host.as_deref(), Some("macbook.tail1234.ts.net"));
}

#[test]
fn linked_ssh_alias_resolving_to_tailscale_ip_suppresses_duplicate_tailscale_peer() {
    use crate::api::{MachineReq, Reply, Request};
    use crate::sessions::Sessions;
    use std::sync::Mutex;

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("mf4-linked-{}", crate::store::new_id().unwrap()));
    let nunchiro_home = root.join("nunchiro");
    fs::create_dir_all(root.join(".ssh")).unwrap();
    fs::create_dir_all(&nunchiro_home).unwrap();
    fs::write(
        root.join(".ssh/config"),
        "Host mbp\n  HostName 100.88.0.5\n  User alice\n",
    )
    .unwrap();

    let fake_ts = root.join("tailscale");
    fs::write(
        &fake_ts,
        "#!/bin/sh\ncat <<'EOF'\n{\"Peer\":{\"k\":{\"ID\":\"1\",\"HostName\":\"macbook\",\"DNSName\":\"macbook.tail1234.ts.net.\",\"TailscaleIPs\":[\"100.88.0.5\"],\"Online\":true}}}\nEOF\n",
    )
    .unwrap();
    fs::set_permissions(&fake_ts, fs::Permissions::from_mode(0o755)).unwrap();

    unsafe {
        std::env::set_var("HOME", &root);
        std::env::set_var("NUNCHIRO_TAILSCALE", &fake_ts);
    }

    let mut core = Sessions::open(&nunchiro_home).unwrap();
    core.handle_heard(Request::Machine(MachineReq::AddMachine {
        alias: "mbp".into(),
        host: "mbp".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    let registry = Mutex::new(core);

    let Reply::MachineAliases { aliases } =
        crate::machines::aliases::reply(&registry, &nunchiro_home).unwrap()
    else {
        panic!("expected MachineAliases");
    };
    assert!(
        aliases
            .iter()
            .all(|a| a.tailscale_ip.as_deref() != Some("100.88.0.5")),
        "already-linked SSH alias mbp -> 100.88.0.5 must suppress duplicate Tailscale peer: {aliases:?}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_tailscale_bin_finds_binary_on_custom_path() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("s1-path-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("tailscale");
    fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();

    // Keep the temporary search path local to this lookup. Other tests spawn Git and agents.
    assert_eq!(
        find_tailscale_bin_in(None, Some(dir.as_os_str()), &[]),
        Some(bin)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn classify_host_uses_explicit_host_even_when_alias_looks_like_tailscale() {
    assert_eq!(
        classify_host(Some("192.168.1.5"), "macbook.tail1234.ts.net"),
        "ssh"
    );
    assert_eq!(classify_host(Some("192.168.1.5"), "100.88.0.5"), "ssh");
    assert_eq!(classify_host(None, "macbook.tail1234.ts.net"), "tailscale");
    assert_eq!(
        classify_host(Some("  "), "macbook.tail1234.ts.net"),
        "tailscale"
    );
}

#[test]
fn parse_peers_prefers_unique_dns_label_over_non_unique_hostname() {
    let fixture = r#"{
        "Peer": {
            "nodekey:a": {
                "ID": "p-1",
                "HostName": "MacBook-Pro",
                "DNSName": "macbook-pro-1.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.0.10"],
                "Online": true
            },
            "nodekey:b": {
                "ID": "p-2",
                "HostName": "MacBook-Pro",
                "DNSName": "macbook-pro-2.tail1234.ts.net.",
                "TailscaleIPs": ["100.88.0.11"],
                "Online": true
            },
            "nodekey:c": {
                "ID": "p-3",
                "HostName": "fallback-box",
                "DNSName": "",
                "TailscaleIPs": ["100.88.0.12"],
                "Online": true
            }
        }
    }"#;
    let peers = parse_peers(fixture);
    let names: Vec<&str> = peers.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["fallback-box", "macbook-pro-1", "macbook-pro-2"]
    );
}

#[test]
fn validate_transport_normalizes_tailscale_to_ssh_plus_tailscale_for_compat() {
    use crate::machines::policy::validate_transport;
    assert_eq!(validate_transport(None).unwrap(), "ssh");
    assert_eq!(validate_transport(Some("ssh".into())).unwrap(), "ssh");
    assert_eq!(
        validate_transport(Some("tailscale".into())).unwrap(),
        "ssh+tailscale"
    );
    assert_eq!(
        validate_transport(Some("ssh+tailscale".into())).unwrap(),
        "ssh+tailscale"
    );
    assert!(validate_transport(Some("wireguard".into())).is_err());
}

#[test]
fn parse_ssh_g_hostname_extracts_resolved_match_host() {
    let sample = "user alice\nhostname 100.88.0.5\nport 22\n";
    assert_eq!(
        crate::machines::discovery::parse_ssh_g_hostname(sample).as_deref(),
        Some("100.88.0.5")
    );
    assert_eq!(
        crate::machines::discovery::parse_ssh_g_hostname("hostname none\n"),
        None
    );
}

#[test]
fn forget_and_host_change_clear_cached_transports() {
    use crate::api::{MachineReq, Request};
    use crate::machines::policy::{Action, LinkAccess};
    use crate::sessions::{Sessions, machine_links};
    use std::sync::Mutex;

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.scratch")
        .join(format!("nit-tr-{}", crate::store::new_id().unwrap()));
    fs::create_dir_all(&root).unwrap();

    let mut core = Sessions::open(&root).unwrap();
    core.handle_heard(Request::Machine(MachineReq::AddMachine {
        alias: "box-a".into(),
        host: "100.88.0.5".into(),
        user: None,
        port: None,
        replace: false,
    }))
    .unwrap();
    core.remote
        .transports
        .insert("box-a".into(), "tailscale".into());

    // Changing host clears stale cached transport.
    core.handle_heard(Request::Machine(MachineReq::AddMachine {
        alias: "box-a".into(),
        host: "192.168.1.5".into(),
        user: None,
        port: None,
        replace: true,
    }))
    .unwrap();
    assert!(!core.remote.transports.contains_key("box-a"));

    // Forgetting writable machine clears cached transport.
    core.remote.transports.insert("box-a".into(), "ssh".into());
    let registry = Mutex::new(core);
    crate::sessions::forget_machine(&registry, "box-a").unwrap();
    assert!(
        !registry
            .lock()
            .unwrap()
            .remote
            .transports
            .contains_key("box-a")
    );

    // Forgetting read-only machine clears cached transport.
    machine_links::dispatch_policy(
        &root,
        true,
        "",
        Action::Link {
            from: None,
            to: "ro-box".into(),
            access: LinkAccess::ReadOnly,
            host: Some("100.88.0.9".into()),
            user: None,
            port: None,
            transport: Some("tailscale".into()),
            preview_folders: BTreeMap::new(),
        },
        || registry.lock().map_err(|_| "lock".into()),
    )
    .unwrap();
    // Verify S7 on disk: stored transport in machine-meta.v2.json is "ssh+tailscale", never bare "tailscale".
    let v2 = crate::machines::policy::load_v2(&root).unwrap();
    assert_eq!(
        v2.machines["ro-box"].read_only.as_ref().unwrap().transport,
        "ssh+tailscale"
    );
    registry
        .lock()
        .unwrap()
        .remote
        .transports
        .insert("ro-box".into(), "tailscale".into());
    crate::sessions::forget_machine(&registry, "ro-box").unwrap();
    assert!(
        !registry
            .lock()
            .unwrap()
            .remote
            .transports
            .contains_key("ro-box")
    );

    let _ = fs::remove_dir_all(&root);
}
