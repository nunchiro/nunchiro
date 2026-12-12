//! Unit tests for `caps::canonical()` — single authoritative Canonical 5 mapping for Claude, Codex, and ACP,
//! plus `Allow Full access` feature-flag reading and validation.
use super::canonical::*;
use crate::api::{AgentKind, CanonicalMode, PermissionChoice};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
fn canonical_table_lists_five_modes_with_exact_runtime_mappings() {
    let table = canonical();
    let ids: Vec<CanonicalMode> = table.iter().map(|m| m.id).collect();
    assert_eq!(
        ids,
        vec![
            CanonicalMode::Manual,
            CanonicalMode::AcceptEdits,
            CanonicalMode::Plan,
            CanonicalMode::Auto,
            CanonicalMode::FullAccess,
        ]
    );
    let labels: Vec<&str> = table.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(
        labels,
        vec!["Manual", "Accept edits", "Plan", "Auto", "Full access"]
    );

    // Codex does not support Accept edits; Claude and ACP do.
    let accept = table
        .iter()
        .find(|m| m.id == CanonicalMode::AcceptEdits)
        .unwrap();
    assert!(accept.claude.supported);
    assert_eq!(accept.claude.native.as_deref(), Some("acceptEdits"));
    assert!(!accept.codex.supported);
    assert_eq!(accept.codex.native, None);
    assert!(accept.acp.supported);
    assert_eq!(accept.acp.native.as_deref(), Some("accept-edits"));

    // Full access carries locked subtitle and explicit Home exception text.
    let full = table
        .iter()
        .find(|m| m.id == CanonicalMode::FullAccess)
        .unwrap();
    assert_eq!(
        full.subtitle.as_deref(),
        Some("No session prompts when unlocked · Pay & Mac grants stay gated")
    );
    assert_eq!(
        full.home_note.as_deref(),
        Some(
            "On a Home seat, Full access still asks before shell commands unless the chief mode is full-access-shell."
        )
    );
    assert_eq!(full.claude.native.as_deref(), Some("bypassPermissions"));
    assert_eq!(full.codex.native.as_deref(), Some("full-access"));
    assert_eq!(full.acp.native.as_deref(), Some("turbo"));
}

#[test]
fn from_native_and_to_native_cover_all_three_runtimes_and_aliases() {
    use AgentKind::*;
    use CanonicalMode::*;

    // Claude
    assert_eq!(from_native(Claude, "Normal"), Some(Manual));
    assert_eq!(from_native(Claude, "manual"), Some(Manual));
    assert_eq!(from_native(Claude, "acceptEdits"), Some(AcceptEdits));
    assert_eq!(from_native(Claude, "accept edits"), Some(AcceptEdits));
    assert_eq!(from_native(Claude, "plan"), Some(Plan));
    assert_eq!(from_native(Claude, "auto"), Some(Auto));
    assert_eq!(from_native(Claude, "bypassPermissions"), Some(FullAccess));
    assert_eq!(from_native(Claude, "bypass permissions"), Some(FullAccess));
    assert_eq!(from_native(Claude, "yolo"), None);

    // Codex
    assert_eq!(from_native(Codex, "ask"), Some(Manual));
    assert_eq!(from_native(Codex, "accept-edits"), None);
    assert!(!supports(Codex, AcceptEdits));
    assert_eq!(to_native(Codex, AcceptEdits), None);
    assert_eq!(from_native(Codex, "plan"), Some(Plan));
    assert_eq!(from_native(Codex, "auto"), Some(Auto));
    assert_eq!(from_native(Codex, "full-access"), Some(FullAccess));
    assert_eq!(from_native(Codex, "yolo"), Some(FullAccess));

    // ACP (including `request-review` and `turbo` aliases)
    assert_eq!(from_native(Acp, "request-review"), Some(Manual));
    assert_eq!(from_native(Acp, "Request Review"), Some(Manual));
    assert_eq!(from_native(Acp, "default"), Some(Manual));
    assert_eq!(from_native(Acp, "accept-edits"), Some(AcceptEdits));
    assert_eq!(from_native(Acp, "accept_edits"), Some(AcceptEdits));
    assert_eq!(from_native(Acp, "plan"), Some(Plan));
    assert_eq!(from_native(Acp, "auto"), Some(Auto));
    assert_eq!(from_native(Acp, "turbo"), Some(FullAccess));
    assert_eq!(from_native(Acp, "Turbo"), Some(FullAccess));
    assert_eq!(from_native(Acp, "full-access"), Some(FullAccess));
    assert_eq!(from_native(Acp, "unknown-mode"), None);

    // Round-trip every supported canonical mode through to_native -> from_native
    for kind in [Claude, Codex, Acp] {
        for mode in [Manual, AcceptEdits, Plan, Auto, FullAccess] {
            if let Some(native) = to_native(kind, mode) {
                assert_eq!(
                    from_native(kind, native),
                    Some(mode),
                    "round-trip failed for {kind:?} {mode:?} ({native})"
                );
            }
        }
    }

    // Choice conversion
    assert_eq!(from_choice(PermissionChoice::Own), None);
    assert_eq!(from_choice(PermissionChoice::Ask), Some(Manual));
    assert_eq!(
        from_choice(PermissionChoice::AcceptEdits),
        Some(AcceptEdits)
    );
    assert_eq!(from_choice(PermissionChoice::Auto), Some(Auto));
    assert_eq!(from_choice(PermissionChoice::FullAccess), Some(FullAccess));
    assert_eq!(to_choice(Plan), PermissionChoice::Ask);
}

#[test]
fn allow_full_access_flag_defaults_on_and_fails_closed_on_malformed() {
    let mut map = BTreeMap::<String, Value>::new();
    assert!(allow_full_access_from_features(&map));
    map.insert(ALLOW_FULL_ACCESS_KEY.into(), Value::Null);
    assert!(allow_full_access_from_features(&map));
    map.insert(ALLOW_FULL_ACCESS_KEY.into(), json!(false));
    assert!(!allow_full_access_from_features(&map));
    map.insert(ALLOW_FULL_ACCESS_KEY.into(), json!(true));
    assert!(allow_full_access_from_features(&map));
    // Malformed non-boolean value fails closed (false).
    map.insert(ALLOW_FULL_ACCESS_KEY.into(), json!("yes"));
    assert!(!allow_full_access_from_features(&map));
    assert!(check_allow_full_access_flag(&Value::Null).is_ok());
    assert!(check_allow_full_access_flag(&json!(false)).is_ok());
    assert!(check_allow_full_access_flag(&json!(true)).is_ok());
    assert!(check_allow_full_access_flag(&json!("true")).is_err());
}
