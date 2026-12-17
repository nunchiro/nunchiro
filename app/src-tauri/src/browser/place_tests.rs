use super::*;

fn go(space: &str, url: &str) {
    let url = tauri::Url::parse(url).unwrap();
    let label = agent::current_label(space);
    note(space, &label, url.origin().ascii_serialization());
}

fn shown(space: &str) -> Value {
    let mut state = json!({});
    add_to(&mut state, space);
    state
}

#[test]
fn the_chip_shows_the_committed_origin_and_says_when_it_changed() {
    let space = "t-place";
    assert_eq!(shown(space), json!({}), "no page yet");
    go(space, "https://login.example.co.uk/a?token=1");
    control::held_by_owner(space);
    begin(space);
    let at = shown(space);
    assert_eq!(at["place"]["state"], "ok");
    assert_eq!(at["place"]["site"]["domain"], "example.co.uk");
    assert_eq!(at["moved"], false);
    assert!(!at.to_string().contains("token"), "{at}");

    go(space, "https://login.example.co.uk/next");
    assert_eq!(shown(space)["moved"], false, "the same site");
    go(space, "https://xn--pple-43d.com/");
    let at = shown(space);
    assert_eq!(
        (&at["moved"], &at["place"]["site"]["idn"]),
        (&json!(true), &json!(true))
    );
    go(space, "http://login.example.co.uk/");
    assert_eq!(shown(space)["place"]["state"], "http");
    go(space, "about:blank");
    assert_eq!(shown(space)["place"]["state"], "unread");
    begin(space);
    assert_eq!(shown(space)["moved"], false, "a new takeover starts there");
    forget(space);
    assert_eq!(shown(space), json!({}));
}

#[test]
fn a_frame_of_another_address_shows_until_the_page_goes() {
    let space = "t-place-frame";
    let label = agent::current_label(space);
    framed(&label, "https://early.example/"); // no page yet: nothing to note it on
    go(space, "https://shop.example/cart");
    control::held_by_owner(space);
    begin(space);
    framed(&label, "about:blank");
    framed(&label, "https://shop.example/help");
    assert_eq!(
        shown(space)["place"]["state"],
        "ok",
        "frames of the page itself"
    );

    framed(&label, "https://evil.example/form?token=1");
    let at = shown(space);
    assert_eq!(at["place"]["state"], "frame_origin_mismatch");
    assert_eq!(at["place"]["site"]["domain"], "evil.example");
    assert_eq!(at["place"]["outer"]["domain"], "shop.example");
    assert_eq!(at["moved"], true);
    assert!(!at.to_string().contains("token"), "{at}");
    framed(&label, "https://shop.example/help");
    assert_eq!(
        shown(space)["place"]["state"],
        "frame_origin_mismatch",
        "one frame of the page does not take the other away"
    );
    begin(space);
    assert_eq!(shown(space)["moved"], false, "a new takeover starts there");

    asked(&label, false);
    go(space, "https://other.example/");
    assert_eq!(shown(space)["place"]["state"], "ok", "the next page");
    framed(&label, "data:text/html,hi");
    assert_eq!(shown(space)["place"]["state"], "unread");
    asked(&label, true);
    go(space, "https://shop.example/cart");
    assert_eq!(
        shown(space)["place"]["state"],
        "frame_origin_mismatch",
        "Back shows the kept page with its frame, and WebKit reports only the page"
    );
    asked(&label, false);
    go(space, "https://shop.example/cart");
    assert_eq!(shown(space)["place"]["state"], "ok", "a fresh load");
    forget(space);
}
