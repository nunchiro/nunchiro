use super::*;

/// These wait for a helper that can take 25 seconds, and the loop has to take the owner's stop meanwhile.
#[test]
fn a_hands_request_that_can_wait_for_the_helper_never_runs_on_the_serve_loop() {
    let home = std::env::temp_dir().join(format!("wd-{}", crate::store::new_id().unwrap()));
    std::fs::create_dir_all(&home).unwrap();
    let registry: Registry = Arc::new(std::sync::Mutex::new(
        crate::sessions::Sessions::open(&home).unwrap(),
    ));
    let off_loop = |request: Value| {
        let frame = serde_json::json!({ "id": 1, "request": request }).to_string();
        let route = try_route_window_frame(&frame, &registry, &AtomicBool::new(false), &home);
        matches!(route.unwrap(), WindowFrame::AsyncHands { .. })
    };
    let app = "com.apple.TextEdit";
    for request in [
        serde_json::json!({ "op": "hands_takeover", "session_id": "s", "bundle_id": app }),
        serde_json::json!({ "op": "hands_sign_in_place", "session_id": "s", "bundle_id": app }),
        serde_json::json!({ "op": "hands_hand_back", "session_id": "s", "bundle_id": app }),
        serde_json::json!({ "op": "hands_clear_sign_in_lock", "bundle_id": app }),
        serde_json::json!({ "op": "hands_witness_pick", "bundle_id": app }),
        serde_json::json!({ "op": "hands_live_stream_start", "bundle_id": app }),
        serde_json::json!({ "op": "hands_fill_allow", "card_id": "c", "item": "i" }),
        serde_json::json!({ "op": "hands_secret_sheet", "session_id": "s", "bundle_id": app }),
        serde_json::json!({ "op": "hands_secret_sheet_state", "sheet": "s" }),
        serde_json::json!({ "op": "hands_code_panel", "session_id": "s", "bundle_id": app, "item": "i" }),
        serde_json::json!({ "op": "hands_vault_list" }),
        serde_json::json!({ "op": "hands_vault_remove", "id": "i" }),
        serde_json::json!({ "op": "hands_vault_wipe" }),
    ] {
        assert!(off_loop(request.clone()), "{request}");
    }
    assert!(
        !off_loop(serde_json::json!({ "op": "hands_kill_switch" })),
        "the stop waits for nobody"
    );
    let _ = std::fs::remove_dir_all(&home);
}
