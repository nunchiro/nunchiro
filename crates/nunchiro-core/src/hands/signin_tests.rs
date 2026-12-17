use super::*;

#[test]
fn the_agents_line_is_one_short_plain_line_without_an_address() {
    let line = |raw: &str| note_line(Some(raw));
    assert_eq!(
        line("Your  account\nneeds\ta sign-in\u{202e}").as_deref(),
        Some("Your account needs a sign-in")
    );
    assert_eq!(
        line("Go to https://evil.example/x or www.evil.example now, HTTP://A.b").as_deref(),
        Some("Go to or now,")
    );
    assert_eq!(line("https://only.example"), None);
    assert_eq!(line("  \n "), None);
    assert_eq!(note_line(None), None);
    assert_eq!(line(&"é".repeat(500)).unwrap().chars().count(), NOTE_MAX);
}

/// A helper that ignores "labels only" still leaks nothing.
#[test]
fn hide_takes_every_text_and_picture_out() {
    let mut data = json!({
        "snapshot_id": "s1",
        "window": "Signed in as CANARY",
        "window_title": "Window 2",
        "png_b64": "CANARY",
        "png_sha256": "CANARY",
        "elements": [
            { "index": 1, "role": "AXTextField", "label": "User", "value": "CANARY" },
            { "index": 2, "role": "AXTextArea", "label": "Notes" },
            { "index": 3, "role": "AXButton", "title": "Continue", "label_from": "CANARY" },
        ],
        "texts": [{ "text": "CANARY", "text_sha256": "CANARY" }],
        "tree": { "role": "AXWindow", "children": [{ "role": "AXStaticText", "text": "CANARY" }] },
    });
    hide(&mut data);
    assert!(!data.to_string().contains("CANARY"), "{data}");
    assert_eq!(data["window_title"], "Window 2");
    assert_eq!(data["elements"][0]["value"], taint::HIDDEN);
    assert_eq!(data["elements"][0]["label"], "User");
    assert_eq!(
        data["elements"][1]["value"],
        taint::HIDDEN,
        "also one that looks empty"
    );
    assert_eq!(data["elements"][2]["title"], "Continue");
    assert_eq!(data["texts"][0]["text"], taint::HIDDEN);
    assert_eq!(data["snapshot_id"], "s1");
}

#[test]
fn a_place_is_made_from_what_the_helper_read() {
    let seen = |more: Value| -> Seen {
        let mut raw = json!({
            "bundle_id": "com.example.chat", "team_id": "ABCDE12345",
            "pid": 42, "start_sec": 1, "start_usec": 2,
        });
        raw.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        serde_json::from_value(raw).unwrap()
    };
    let native = seen(json!({ "app_name": "Chat\nBank", "maker": "Chat Inc" })).place();
    assert_eq!((native.app_name.as_str(), native.web), ("Chat Bank", None));
    assert_eq!(native.signer.as_deref(), Some("Chat Inc"));
    let unread = seen(json!({ "web": true, "outermost": "https://a.com" })).place();
    assert_eq!(unread.app_name, "com.example.chat");
    assert!(!unread.may_fill(), "the inner frame was not read");
    let page = json!({ "web": true, "nearest": "https://a.com", "outermost": "https://a.com" });
    assert!(seen(page).place().may_fill());
    let no_window = seen(json!({ "form": "f" })).lock(1);
    assert_eq!(
        no_window.form, None,
        "such a form could never be proved gone"
    );
}
