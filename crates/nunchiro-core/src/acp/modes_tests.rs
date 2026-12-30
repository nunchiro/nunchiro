use super::*;
use serde_json::json;

// Inspect the reader's flag before another pump pass can repair it.
impl crate::acp::Acp {
    pub(crate) fn reader_blocked_for_test(&self) -> bool {
        self.client
            .gate
            .blocked
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn cut_update_for_test(&mut self, meta: &mut crate::api::Session, kind: &str) {
        let update = json!({"sessionUpdate":kind, "truncated":true});
        self.update(meta, &update, PermissionChoice::FullAccess, true);
    }

    pub(crate) fn check_core_auto_table_for_test(&mut self, meta: &crate::api::Session) {
        use CanonicalMode::{Auto, FullAccess, Manual};
        let in_auto = json!({
            "currentModeId": "auto",
            "availableModes": [{"id": "auto"}, {"id": "request-review"}, {"id": "turbo"}]
        });
        let in_turbo = json!({
            "currentModeId": "turbo",
            "availableModes": [{"id": "turbo"}, {"id": "auto"}, {"id": "request-review"}]
        });
        let no_ask = json!({
            "currentModeId": "turbo",
            "availableModes": [{"id": "turbo"}, {"id": "auto"}]
        });
        for agent in ["antigravity", "fake"] {
            for allowed in [None, Some(Manual), Some(Auto), Some(FullAccess)] {
                for strict in [None, Some(Manual), Some(Auto)] {
                    let eff = allowed
                        .into_iter()
                        .chain(strict)
                        .min_by_key(|m| mode_rank(*m));
                    let want = eff == Some(Auto);
                    let tag = format!("agent={agent} allowed={allowed:?} strict={strict:?}");

                    self.agent = agent.into();
                    self.allowed = allowed;
                    self.strict_mode_ceiling = strict;
                    self.handoffs.clear();
                    self.mode_blocked = None;
                    self.last_ceiling = (PermissionChoice::FullAccess, true);
                    self.client.clear_mode_setting();
                    self.modes = ModeTracker::new(false);
                    self.modes.apply_ready(
                        &in_auto,
                        &json!([]),
                        PermissionChoice::FullAccess,
                        true,
                    );
                    self.take_allowed_switch();
                    assert_eq!(self.in_auto(), want, "in_auto: {tag}");
                    self.check_three_auto_cards(want);
                    assert_eq!(
                        self.mode_unmet(),
                        eff == Some(Manual) || want,
                        "mode_unmet: {tag}"
                    );
                    assert_eq!(self.ask_again(), want, "ask_again: {tag}");
                    if want {
                        assert_eq!(
                            self.modes.in_flight.as_ref().map(|f| f.native_id.as_str()),
                            Some("request-review"),
                            "ask_again target: {tag}"
                        );
                    }

                    if eff == Some(Auto) {
                        self.client.clear_mode_setting();
                        self.modes = ModeTracker::new(false);
                        self.modes.apply_ready(
                            &no_ask,
                            &json!([]),
                            PermissionChoice::FullAccess,
                            true,
                        );
                        self.mode_blocked = None;
                        self.judge();
                        let why = self.mode_blocked.as_deref().unwrap_or("");
                        assert_eq!(
                            why.contains("asks for permission"),
                            want,
                            "block_mode: {tag} why={why}"
                        );
                    }

                    if strict == Some(Auto) {
                        self.client.clear_mode_setting();
                        self.modes = ModeTracker::new(false);
                        self.modes.apply_ready(
                            &in_turbo,
                            &json!([]),
                            PermissionChoice::FullAccess,
                            true,
                        );
                        self.require_startup_mode(meta, PermissionChoice::FullAccess, false);
                        assert_eq!(
                            self.modes.in_flight.as_ref().map(|f| f.native_id.as_str()),
                            Some("request-review"),
                            "require_startup_mode: {tag}"
                        );
                    }
                }
            }
        }
    }
}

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
    t.apply_ready(
        &extract_ready_modes(&ready),
        &ready["configOptions"],
        PermissionChoice::FullAccess,
        true,
    );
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

    // `session/update` current_mode_update updates current mode; truncated update invalidates it.
    assert!(t.apply_update(
        &json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"}),
        PermissionChoice::FullAccess,
        true,
    ));
    assert_eq!(t.current(), Some("plan"));
    assert!(!t.apply_update(
        &json!({"sessionUpdate": "current_mode_update", "currentModeId": "turbo", "truncated": true}),
        PermissionChoice::FullAccess,
        true,
    ));
    assert_eq!(t.current(), None);

    // Re-report a valid mode, then check `apply_config` does NOT overwrite `current` or advertised list when `from_session_modes` is true.
    assert!(t.apply_update(
        &json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"}),
        PermissionChoice::FullAccess,
        true,
    ));
    assert_eq!(t.current(), Some("plan"));
    let cfg_override = json!([{
        "id": "mode", "category": "mode", "type": "select", "currentValue": "auto",
        "options": [{"value": "auto"}]
    }]);
    t.apply_config(&cfg_override, PermissionChoice::FullAccess, true);
    assert_eq!(t.current(), Some("plan"));
    assert_eq!(t.live_target(CanonicalMode::Auto), None);

    // Fable N2: explicit empty `availableModes: []` clears previously advertised session modes.
    assert!(t.apply_update(
        &json!({"sessionUpdate": "available_modes_update", "availableModes": []}),
        PermissionChoice::FullAccess,
        true,
    ));
    assert_eq!(t.live_target(CanonicalMode::Manual), None);
    assert_eq!(t.live_target(CanonicalMode::Plan), None);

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
    cfg_only.apply_ready(&Value::Null, &cfg, PermissionChoice::FullAccess, true);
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
    current.apply_ready(&modes, &json!([]), PermissionChoice::FullAccess, true);
    let state = current.mode_state(PermissionChoice::FullAccess, true, true, false);
    assert_eq!(state.skip, SkipPermissions::Available);
    let by = |c| state.available.iter().find(|o| o.canonical == c).cloned();
    assert!(by(CanonicalMode::Manual).unwrap().live);
    assert!(by(CanonicalMode::Plan).unwrap().live);
    // Carbon MUST-FIX-3: unadvertised AcceptEdits is NEVER offered as launch-only.
    assert!(by(CanonicalMode::AcceptEdits).is_none());
    assert!(!by(CanonicalMode::Auto).unwrap().live);
    assert!(by(CanonicalMode::Auto).unwrap().applies_after_restart);
    assert!(!by(CanonicalMode::FullAccess).unwrap().live);
    assert!(by(CanonicalMode::FullAccess).unwrap().applies_after_restart);

    // Non-owner / capped / remote seat (`launch_only_allowed = false`): zero launch-only rows.
    let no_launch = current.mode_state(PermissionChoice::FullAccess, true, false, false);
    assert!(
        no_launch
            .available
            .iter()
            .all(|o| o.live && !o.applies_after_restart)
    );
    assert_eq!(no_launch.pending_restart_mode, None);

    // Allow Full access OFF -> Locked and pending FullAccess restart cleared from view.
    current.mark_pending_restart(CanonicalMode::FullAccess);
    let locked = current.mode_state(PermissionChoice::FullAccess, false, true, false);
    assert_eq!(locked.skip, SkipPermissions::Locked);
    assert_eq!(locked.pending_restart_mode, None);

    // Home seat ceiling (`AcceptEdits`) hides Auto and marks FullAccess Unavailable.
    let home = current.mode_state(PermissionChoice::AcceptEdits, true, false, false);
    assert_eq!(home.skip, SkipPermissions::Unavailable);
    assert!(
        home.available
            .iter()
            .all(|o| o.canonical != CanonicalMode::Auto)
    );
    assert_eq!(home.pending_restart_mode, None);

    // Legacy 1.4.1 (`supports_skip = false`) without `turbo` in availableModes: FullAccess unavailable.
    let mut legacy = ModeTracker::new(false);
    legacy.apply_ready(&modes, &json!([]), PermissionChoice::FullAccess, true);
    let legacy_state = legacy.mode_state(PermissionChoice::FullAccess, true, true, false);
    assert_eq!(legacy_state.skip, SkipPermissions::Unavailable);
    assert!(
        legacy_state
            .available
            .iter()
            .all(|o| o.canonical != CanonicalMode::FullAccess)
    );
}

#[test]
fn spoofed_updates_reply_ceiling_recheck_error_sanitization_and_timeout() {
    let mut t = ModeTracker::new(true);
    let modes = json!({
        "currentModeId": "request-review",
        "availableModes": [{"id": "request-review"}, {"id": "auto"}, {"id": "turbo"}]
    });
    t.apply_ready(&modes, &json!([]), PermissionChoice::Auto, false);
    assert_eq!(t.current(), Some("request-review"));

    // Spoofed `current_mode_update: "turbo"` when Allow Full access == false is ignored.
    t.apply_update(
        &json!({"sessionUpdate": "current_mode_update", "currentModeId": "turbo"}),
        PermissionChoice::Auto,
        false,
    );
    assert_eq!(t.current(), Some("request-review"));

    // Fable S5: Allow Full access turned off while FullAccess switch was in flight -> refused on reply with revert.
    t.begin_switch(CanonicalMode::FullAccess, "turbo".into());
    let (_, outcome, revert) = t
        .finish_switch(Ok(None), PermissionChoice::Auto, false)
        .unwrap();
    assert_eq!(outcome.unwrap_err(), crate::caps::ALLOW_FULL_ACCESS_REFUSAL);
    assert_eq!(revert, Some(CanonicalMode::Manual));
    assert_eq!(t.current(), Some("request-review"));
    assert!(t.dropped_over_ceiling());

    // Fable B1: Peer replying wider mode (`auto`) than requested (`request-review`) is refused with revert.
    t.begin_switch(CanonicalMode::Manual, "request-review".into());
    let (_, b1_out, b1_revert) = t
        .finish_switch(Ok(Some("auto".into())), PermissionChoice::FullAccess, true)
        .unwrap();
    assert!(
        b1_out.unwrap_err().contains("caps_escalation_denied"),
        "B1 widening reply must be refused"
    );
    assert_eq!(b1_revert, Some(CanonicalMode::Manual));
    assert_eq!(t.current(), Some("request-review"));

    // Fable N3: Huge multi-line control-char peer error is sanitized and bounded.
    t.begin_switch(CanonicalMode::Auto, "auto".into());
    let huge = format!("\x1b[31m{}\nsecond-line\x07", "X".repeat(100_000));
    let (_, err_out, err_revert) = t
        .finish_switch(Err(huge), PermissionChoice::FullAccess, true)
        .unwrap();
    assert_eq!(err_revert, None);
    let msg = err_out.unwrap_err();
    assert!(msg.chars().count() <= MODE_ERROR_MAX);
    assert!(!msg.chars().any(char::is_control));

    // Fable S3 + S-d: Silent peer widening timeout clears in_flight, surfaces timeout error, and requests revert.
    t.begin_switch(CanonicalMode::Auto, "auto".into());
    assert!(t.in_flight());
    t.backdate_in_flight(MODE_SWITCH_TIMEOUT + Duration::from_secs(1));
    assert!(!t.in_flight());
    assert_eq!(
        t.expire_in_flight(PermissionChoice::FullAccess, true),
        Some((CanonicalMode::Auto, Some(CanonicalMode::Manual)))
    );
    let state = t.mode_state(PermissionChoice::FullAccess, true, true, false);
    assert_eq!(
        state.walk.unwrap().error.as_deref(),
        Some("mode switch timed out")
    );
}

#[test]
fn malformed_or_truncated_current_mode_update_invalidates_reported_mode() {
    for (label, bad_update) in [
        (
            "truncated",
            json!({"sessionUpdate": "current_mode_update", "currentModeId": "auto", "truncated": true}),
        ),
        (
            "missing_mode",
            json!({"sessionUpdate": "current_mode_update"}),
        ),
        (
            "empty_mode",
            json!({"sessionUpdate": "current_mode_update", "currentModeId": ""}),
        ),
        (
            "non_string_mode",
            json!({"sessionUpdate": "current_mode_update", "currentModeId": 42}),
        ),
        (
            "available_modes_without_current",
            json!({"sessionUpdate": "current_mode_update", "availableModes": [{"id": "request-review"}]}),
        ),
    ] {
        let mut t = ModeTracker::new(true);
        let ready = json!({
            "currentModeId": "request-review",
            "availableModes": [{"id": "request-review"}, {"id": "auto"}]
        });
        t.apply_ready(&ready, &json!([]), PermissionChoice::Ask, false);
        assert_eq!(
            t.now(),
            Some(CanonicalMode::Manual),
            "{label}: initial mode"
        );

        let _ = t.apply_update(&bad_update, PermissionChoice::Ask, false);
        assert_eq!(
            t.now(),
            None,
            "{label}: malformed/truncated current_mode_update must invalidate reported mode"
        );
        assert_eq!(
            t.current(),
            None,
            "{label}: malformed/truncated current_mode_update must clear current mode"
        );
        assert_eq!(
            t.now_within(PermissionChoice::Ask, false),
            None,
            "{label}: now_within must be None until a valid mode is reported again"
        );

        // Recovery once a valid mode within ceiling is reported again.
        assert!(t.apply_update(
            &json!({"sessionUpdate": "current_mode_update", "currentModeId": "request-review"}),
            PermissionChoice::Ask,
            false,
        ));
        assert_eq!(
            t.now(),
            Some(CanonicalMode::Manual),
            "{label}: valid mode report must restore verified mode"
        );
        assert_eq!(
            t.current(),
            Some("request-review"),
            "{label}: valid mode report must restore current mode"
        );
    }
}

#[test]
fn missing_or_null_config_mode_current_value_invalidates_reported_mode() {
    for (label, bad_config) in [
        (
            "category_mode_absent_current_value",
            json!([{
                "id": "mode",
                "category": "mode",
                "type": "select",
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
        ),
        (
            "category_mode_null_current_value",
            json!([{
                "id": "mode",
                "category": "mode",
                "type": "select",
                "currentValue": null,
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
        ),
        (
            "id_mode_absent_current_value",
            json!([{
                "id": "mode",
                "type": "select",
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
        ),
        (
            "id_mode_null_current_value",
            json!([{
                "id": "mode",
                "type": "select",
                "currentValue": null,
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
        ),
        (
            "category_mode_non_string_current_value",
            json!([{
                "id": "mode",
                "category": "mode",
                "type": "select",
                "currentValue": 42,
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
        ),
    ] {
        let mut t = ModeTracker::new(true);
        let ready = json!({
            "currentModeId": "request-review",
            "availableModes": [{"id": "request-review"}, {"id": "auto"}]
        });
        t.apply_ready(&ready, &json!([]), PermissionChoice::Ask, false);
        assert_eq!(
            t.now(),
            Some(CanonicalMode::Manual),
            "{label}: initial mode"
        );

        assert!(!t.apply_config(&bad_config, PermissionChoice::Ask, false));
        assert_eq!(
            t.now(),
            None,
            "{label}: missing/null/non-string config currentValue must invalidate reported mode"
        );
        assert_eq!(
            t.current(),
            None,
            "{label}: missing/null/non-string config currentValue must clear current mode"
        );
        assert_eq!(
            t.now_within(PermissionChoice::Ask, false),
            None,
            "{label}: now_within must be None until a valid mode is reported again"
        );

        assert!(t.apply_config(
            &json!([{
                "id": "mode",
                "category": "mode",
                "type": "select",
                "currentValue": "request-review",
                "options": [{"value": "request-review"}, {"value": "auto"}]
            }]),
            PermissionChoice::Ask,
            false,
        ));
        assert_eq!(
            t.now(),
            Some(CanonicalMode::Manual),
            "{label}: valid mode report must restore verified mode"
        );
    }
}
