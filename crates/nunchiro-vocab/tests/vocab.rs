use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, BlockedReason, BrowserAccess, HUMAN_ONLY, HandsAccess,
    HolderStatus, HomeLockedAccess, Lifetime, LockKind, NestedCheck, OwnerAccess, PeerAccess,
    PermissionChoice, Refusal, RemoveStep, ResponseFilter, RouteKind, SessionState,
    SkipPermissions, TokenAccess, normalize_host,
};
use serde::de::value::{Error as DeError, StrDeserializer};

#[test]
fn human_only_scaffold_is_default_deny() {
    let row: AccessRow = HUMAN_ONLY;
    assert_eq!(row.owner, OwnerAccess::Any);
    assert_eq!(row.agent_session, AgentAccess::Deny);
    assert_eq!(row.token_session, TokenAccess::Never);
    assert_eq!(row.home_locked, HomeLockedAccess::Deny);
    assert_eq!(row.paired_browser, BrowserAccess::Deny);
    assert_eq!(row.peer_machine, PeerAccess::LocalOnly);
    assert_eq!(row.hands, HandsAccess::Deny);
    assert_eq!(row.route, RouteKind::LocalOnly);
    assert_eq!(row.lock_kind, LockKind::Locked);
    assert_eq!(row.nested_check, NestedCheck::None);
    assert_eq!(row.response_filter, ResponseFilter::None);
    assert!(!row.idle_read);
    assert!(row.holds_active);
    assert_eq!(
        row.format_snapshot("SampleOp"),
        "SampleOp | owner=any agent=deny token=never home_lock=deny browser=deny peer=local_only hands=deny route=local_only lock=locked nested=none filter=none idle_read=false holds_active=true"
    );
}

#[test]
fn permission_choice_deserialize_or_own_falls_back_on_unknown() {
    let ok = PermissionChoice::deserialize_or_own(StrDeserializer::<DeError>::new("full-access"));
    assert_eq!(ok, PermissionChoice::FullAccess);
    let unknown =
        PermissionChoice::deserialize_or_own(StrDeserializer::<DeError>::new("future-mode"));
    assert_eq!(unknown, PermissionChoice::Own);
}

#[test]
fn vocabulary_enums_are_copy_and_distinct() {
    assert_ne!(AgentKind::Claude, AgentKind::Codex);
    assert_ne!(AgentKind::Shell, AgentKind::Acp);
    assert_eq!(Lifetime::default(), Lifetime::KeepRunning);
    assert_ne!(SessionState::Running, SessionState::Closed);
    assert_ne!(SkipPermissions::Available, SkipPermissions::Disabled);
    assert_ne!(HolderStatus::NeedsRestart, HolderStatus::UpdateNunchiro);
    assert_eq!(BlockedReason::FileAccess, BlockedReason::FileAccess);
    assert_ne!(RemoveStep::Check, RemoveStep::Login);
}

#[test]
fn normalize_host_handles_dns_ip_and_rejections() {
    assert_eq!(normalize_host("Example.COM.").unwrap(), "example.com");
    assert_eq!(normalize_host("localhost").unwrap(), "localhost");
    assert_eq!(normalize_host("127.0.0.1").unwrap(), "127.0.0.1");
    assert_eq!(normalize_host("::1").unwrap(), "[::1]");
    assert_eq!(
        normalize_host("::ffff:127.0.0.1").unwrap(),
        "[::ffff:7f00:1]"
    );
    assert!(normalize_host("co.uk").is_err());
    assert!(normalize_host("*.example.com").is_err());
    assert!(normalize_host("https://example.com").is_err());
    assert!(normalize_host("").is_err());
}

#[test]
fn refusal_value_formats_idempotently_and_accepts_string_conversions() {
    let coded = Refusal::coded("offline", "host unreachable").with_param("machine", "studio");
    assert_eq!(coded.code(), Some("offline"));
    assert_eq!(
        coded.params.get("machine").map(String::as_str),
        Some("studio")
    );
    assert_eq!(coded.to_wire_string(), "offline: host unreachable");
    assert_eq!(coded.to_string(), "offline: host unreachable");

    let already = Refusal::coded("offline", "offline: host unreachable");
    assert_eq!(already.to_wire_string(), "offline: host unreachable");

    let from_str: Refusal = "plain prose error".into();
    assert_eq!(from_str.code(), None);
    assert_eq!(from_str.to_wire_string(), "plain prose error");

    let from_string: Refusal = String::from("owned error").into();
    let wire: String = from_string.into();
    assert_eq!(wire, "owned error");
}
