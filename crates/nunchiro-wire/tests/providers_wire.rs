use nunchiro_vocab::{
    AgentAccess, BrowserAccess, HandsAccess, HomeLockedAccess, OwnerAccess, PeerAccess, TokenAccess,
};
use nunchiro_wire::{
    OpenrouterAuthPhase, OpenrouterHarness, OpenrouterOverflowCap, OpenrouterStatus,
    PROVIDER_ALL_OPS, ProviderReply, ProviderReq,
};

#[test]
fn provider_req_roundtrips_and_rejects_unknown_or_extra_fields() {
    let cases = [
        ProviderReq::ProviderOpenrouterStatus { refresh: false },
        ProviderReq::ProviderOpenrouterStatus { refresh: true },
        ProviderReq::ProviderOpenrouterConnect {
            limit_micro_usd: None,
        },
        ProviderReq::ProviderOpenrouterConnect {
            limit_micro_usd: Some(5_000_000),
        },
        ProviderReq::ProviderOpenrouterConnectState {
            attempt_id: "att-1".into(),
        },
        ProviderReq::ProviderOpenrouterConnectCancel {
            attempt_id: "att-1".into(),
        },
        ProviderReq::ProviderOpenrouterDisconnect,
        ProviderReq::ProviderOpenrouterConfigure {
            harness: Some(OpenrouterHarness::Codex),
            overflow_cap: Some(OpenrouterOverflowCap::PerDay {
                micro_usd: 10_000_000,
            }),
        },
        ProviderReq::ProviderOpenrouterKey,
    ];
    for req in cases {
        let json = serde_json::to_string(&req).unwrap();
        let back: ProviderReq = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);
        assert!(PROVIDER_ALL_OPS.contains(&req.op_name()));
    }
    assert!(serde_json::from_str::<ProviderReq>(r#"{"op":"provider_unknown"}"#).is_err());
    assert!(
        serde_json::from_str::<ProviderReq>(r#"{"op":"provider_openrouter_disconnect","extra":1}"#)
            .is_err()
    );
}

#[test]
fn provider_key_is_socket_only_and_denies_window_browser_token_and_remote() {
    let key_row = ProviderReq::ProviderOpenrouterKey.access();
    assert_eq!(key_row.owner, OwnerAccess::SocketOnly);
    assert_eq!(key_row.agent_session, AgentAccess::AllowWithCheck);
    assert_eq!(key_row.token_session, TokenAccess::Never);
    assert_eq!(key_row.home_locked, HomeLockedAccess::Deny);
    assert_eq!(key_row.paired_browser, BrowserAccess::Deny);
    assert_eq!(key_row.peer_machine, PeerAccess::LocalOnly);
    assert_eq!(key_row.hands, HandsAccess::Deny);

    let mgmt_row = ProviderReq::ProviderOpenrouterDisconnect.access();
    assert_eq!(mgmt_row.owner, OwnerAccess::Any);
    assert_eq!(mgmt_row.agent_session, AgentAccess::Deny);
    assert_eq!(mgmt_row.paired_browser, BrowserAccess::Deny);
}

#[test]
fn provider_reply_roundtrips() {
    let replies = [
        ProviderReply::OpenrouterStatus {
            status: OpenrouterStatus {
                connected: true,
                key_label: Some("Nunchiro".into()),
                key_limit_micro_usd: Some(5_000_000),
                key_limit_remaining_micro_usd: Some(4_500_000),
                key_usage_micro_usd: Some(500_000),
                key_usage_daily_micro_usd: Some(100_000),
                credits_total_micro_usd: Some(20_000_000),
                credits_usage_micro_usd: Some(500_000),
                credits_remaining_micro_usd: Some(19_500_000),
                fresh: true,
                checked_at_ms: Some(1_700_000_000_000),
                credits_error: None,
                overflow_left_micro_usd: Some(14_000_000),
                harness: OpenrouterHarness::Claude,
                overflow_cap: OpenrouterOverflowCap::PerRun {
                    micro_usd: 2_000_000,
                },
                hermes_installed: false,
            },
        },
        ProviderReply::OpenrouterConnect {
            attempt_id: "att-1".into(),
            auth_url: "https://openrouter.ai/auth?code_challenge=abc".into(),
        },
        ProviderReply::OpenrouterConnectState {
            attempt_id: "att-1".into(),
            phase: OpenrouterAuthPhase::Waiting,
            error: None,
        },
        ProviderReply::OpenrouterKey {
            key: "sk-or-test".into(),
        },
    ];
    for reply in replies {
        let json = serde_json::to_string(&reply).unwrap();
        let back: ProviderReply = serde_json::from_str(&json).unwrap();
        assert_eq!(back, reply);
    }
}
