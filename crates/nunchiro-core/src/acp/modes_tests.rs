use super::*;
use serde_json::json;

#[test]
fn parses_session_modes_and_updates_and_config_fallback() {
    let mut t = ModeTracker::new(true);
    let ready = json!({
        "sessionId": "s1",
        "modes": {
            "currentModeId": "request-review",
            "availableModes": [
                {"id": "request-review", "name": "Request Review"},
                {"id": "accept-edits", "name": "Accept Edits"},
                {"id": "plan", "name": "Plan"}
            ]
        },
        "configOptions": []
    });
    t.apply_ready(&extract_ready_modes(&ready), &ready["configOptions"]);
    assert_eq!(t.current(), Some("request-review"));
    assert_eq!(
        t.live_target(CanonicalMode::Manual),
        Some(("request-review", &ModeSource::SessionMode))
    );
    assert_eq!(
        t.live_target(CanonicalMode::AcceptEdits),
        Some(("accept-edits", &ModeSource::SessionMode))
    );
    assert_eq!(
        t.live_target(CanonicalMode::Plan),
        Some(("plan", &ModeSource::SessionMode))
    );
    assert_eq!(t.live_target(CanonicalMode::Auto), None);
    assert_eq!(t.live_target(CanonicalMode::FullAccess), None);

    // `session/update` current_mode_update updates current mode; truncated update is ignored.
    assert!(
        t.apply_update(&json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"}))
    );
    assert_eq!(t.current(), Some("plan"));
    assert!(!t.apply_update(
        &json!({"sessionUpdate": "current_mode_update", "currentModeId": "turbo", "truncated": true})
    ));
    assert_eq!(t.current(), Some("plan"));

    // Fallback: agent advertising modes only via `configOptions` (`category: "mode"`).
    let mut cfg_only = ModeTracker::new(false);
    let cfg = json!([
        {
            "id": "mode",
            "category": "mode",
            "type": "select",
            "currentValue": "default",
            "options": [
                {"value": "default", "name": "Default"},
                {"group": "g", "options": [{"value": "plan", "name": "Plan"}]}
            ]
        }
    ]);
    cfg_only.apply_ready(&Value::Null, &cfg);
    assert_eq!(cfg_only.current(), Some("default"));
    assert_eq!(
        cfg_only.live_target(CanonicalMode::Manual),
        Some(("default", &ModeSource::ConfigOption("mode".into())))
    );
    assert_eq!(
        cfg_only.live_target(CanonicalMode::Plan),
        Some(("plan", &ModeSource::ConfigOption("mode".into())))
    );
}

#[test]
fn mode_state_distinguishes_live_launch_only_legacy_and_ceilings() {
    // Antigravity 1.5+ (`agy acp` / managed 1.5.28): supports_skip = true.
    let mut current = ModeTracker::new(true);
    let modes = json!({
        "currentModeId": "request-review",
        "availableModes": [{"id": "request-review"}, {"id": "plan"}]
    });
    current.apply_ready(&modes, &json!([]));
    let state = current.mode_state(PermissionChoice::FullAccess, true);
    assert_eq!(state.skip, SkipPermissions::Available);
    let by = |c| state.available.iter().find(|o| o.canonical == c).cloned();
    assert!(by(CanonicalMode::Manual).unwrap().live);
    assert!(by(CanonicalMode::Plan).unwrap().live);
    assert!(!by(CanonicalMode::AcceptEdits).unwrap().live);
    assert!(
        by(CanonicalMode::AcceptEdits)
            .unwrap()
            .applies_after_restart
    );
    assert!(!by(CanonicalMode::Auto).unwrap().live);
    assert!(by(CanonicalMode::Auto).unwrap().applies_after_restart);
    assert!(!by(CanonicalMode::FullAccess).unwrap().live);
    assert!(by(CanonicalMode::FullAccess).unwrap().applies_after_restart);

    // Allow Full access OFF -> Locked and pending FullAccess restart cleared from view.
    current.mark_pending_restart(CanonicalMode::FullAccess);
    let locked = current.mode_state(PermissionChoice::FullAccess, false);
    assert_eq!(locked.skip, SkipPermissions::Locked);
    assert_eq!(locked.pending_restart_mode, None);

    // Home seat ceiling (`AcceptEdits`) hides Auto and marks FullAccess Unavailable.
    let home = current.mode_state(PermissionChoice::AcceptEdits, true);
    assert_eq!(home.skip, SkipPermissions::Unavailable);
    assert!(
        home.available
            .iter()
            .all(|o| o.canonical != CanonicalMode::Auto)
    );
    assert_eq!(home.pending_restart_mode, None);

    // Legacy 1.4.1 (`supports_skip = false`) without `turbo` in availableModes: FullAccess unavailable.
    let mut legacy = ModeTracker::new(false);
    legacy.apply_ready(&modes, &json!([]));
    let legacy_state = legacy.mode_state(PermissionChoice::FullAccess, true);
    assert_eq!(legacy_state.skip, SkipPermissions::Unavailable);
    assert!(
        legacy_state
            .available
            .iter()
            .all(|o| o.canonical != CanonicalMode::FullAccess)
    );
}
