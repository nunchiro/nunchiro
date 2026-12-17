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

/// Every spelling a reader takes for an address goes, and ordinary words stay.
#[test]
fn no_spelling_of_an_address_gets_into_the_agents_line() {
    for spoof in [
        "accounts.google.com/signin",
        "appleid.apple.com",
        "192.168.1.1:8443/auth",
        "user@login.example.com",
        "https:/accounts.google.com",
        "https\u{ff1a}//accounts\u{ff0e}google\u{ff0e}com",
        "accounts\u{3002}google\u{ff61}com",
        "accounts.google.com\u{ff0f}signin",
        "ａｃｃｏｕｎｔｓ．ｇｏｏｇｌｅ．ｃｏｍ",
        "accounts\u{200b}.google.com",
        "accounts\u{2024}google\u{2024}com",
        "g\u{43e}\u{43e}gle.com",
        "google.\u{441}\u{43e}\u{43c}",
        "(accounts.google.com),",
        "\u{201c}accounts.google.com\u{201d}",
        "site:accounts.google.com",
        "bank.xn--p1ai",
        "ACCOUNTS.GOOGLE.COM.",
        "10.0.0.1",
        "[2001:db8::1]",
        "2001:db8::1",
        "localhost:3000",
        "https:\\\\accounts.google.com",
    ] {
        let said = note_line(Some(&format!("Sign in at {spoof} now")));
        assert_eq!(said.as_deref(), Some("Sign in at now"), "{spoof}");
    }
    for prose in [
        "Please sign in to save your draft.",
        "It is 10:30, and/or 24/7. Use v2.0, e.g. 3.5 of it... OK?",
        "Wait for the code: it has 6 digits (not 4).",
        "저장하려면 로그인하세요. 감사합니다.",
        "続けるにはサインインしてください。下書きを保存します。",
    ] {
        assert_eq!(note_line(Some(prose)).as_deref(), Some(prose));
    }
    let long = format!("{}accounts.google.com", "a ".repeat(50_000));
    assert!(note_line(Some(&long)).unwrap().chars().count() <= NOTE_MAX);
}

/// A title is what a guess could be checked against, and a row's name is often the message or the person itself.
#[test]
fn hide_takes_window_titles_row_names_and_the_hashes_of_them() {
    let row = |role: &str| {
        json!({
            "role": role, "title": "CANARY", "label": "CANARY", "description": "CANARY", "witness_hash": "CANARY",
        })
    };
    let mut data = json!({
        "witness_hash": "CANARY",
        "expected_witness_hash": "CANARY",
        "window_state_hash": "CANARY",
        "windows": [
            { "index": 0, "title": "CANARY" },
            { "index": 1, "title": "Window 1" },
        ],
        "elements": [row("AXRow"), row("AXCell"), row("AXOutlineRow"), row("AXTab")],
        "tree": { "role": "AXWindow", "children": [row("AXRow")] },
    });
    hide(&mut data);
    assert!(!data.to_string().contains("CANARY"), "{data}");
    assert!(!data.to_string().contains("_hash"), "{data}");
    assert_eq!(data["windows"][0]["title"], taint::HIDDEN);
    assert_eq!(data["windows"][1]["title"], "Window 1");
    for i in 0..4 {
        for key in ["title", "label", "description"] {
            assert_eq!(data["elements"][i][key], taint::HIDDEN, "{i} {key}");
        }
    }
}

/// macOS calls the tab of a window or a page a radio button, and only its subrole tells them apart. The tree of an older
/// helper names no subrole, so there every radio button can be a tab.
#[test]
fn hide_takes_the_names_of_tabs_that_look_like_radio_buttons() {
    let named = |role: &str, subrole: Option<&str>, name: &str| {
        let mut node = json!({ "role": role, "title": name, "label": name, "description": name });
        if let Some(subrole) = subrole {
            node["subrole"] = json!(subrole);
        }
        node
    };
    let tab = || named("AXRadioButton", Some("AXTabButton"), "CANARY");
    let mut data = json!({
        "elements": [tab(), named("AXRadioButton", Some(""), "Remember me")],
        "tree": { "role": "AXWindow", "children": [
            { "role": "AXTabGroup", "children": [tab(), named("AXRadioButton", None, "CANARY")] },
        ] },
    });
    hide(&mut data);
    assert!(!data.to_string().contains("CANARY"), "{data}");
    let tabs = &data["tree"]["children"][0]["children"];
    for node in [&data["elements"][0], &tabs[0], &tabs[1]] {
        for key in ["title", "label", "description"] {
            assert_eq!(node[key], taint::HIDDEN, "{key}");
        }
    }
    assert_eq!(
        data["elements"][1]["label"], "Remember me",
        "a real radio button keeps its name"
    );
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
