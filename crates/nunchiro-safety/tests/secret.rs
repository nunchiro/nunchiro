//! When a saved password or code may go into a field, and that nothing else lets it.
use nunchiro_safety::{Confirm, FieldFacts, FillFacts, FillRefusal, decide_fill};
use nunchiro_vocab::{FillKind, OriginState, VaultItem, VerifiedPlace, WebPlace};

const SECURE: FieldFacts<'static> = FieldFacts {
    secure: true,
    single_line: true,
    empty: true,
    names: "Password",
};
const PLAIN: FieldFacts<'static> = FieldFacts {
    secure: false,
    single_line: true,
    empty: true,
    names: "Verification code",
};

fn app(web: Option<WebPlace>) -> VerifiedPlace {
    VerifiedPlace {
        app_name: "Example".into(),
        bundle_id: "com.example.app".into(),
        team_id: "ABCDE12345".into(),
        signer: None,
        web,
    }
}

fn page(near: &str, out: &str) -> Option<WebPlace> {
    Some(WebPlace::read(Some(near), Some(out)))
}

fn item(origin: Option<&str>) -> VaultItem {
    VaultItem {
        id: "item-1".into(),
        label: "Work".into(),
        app_bundle_id: "com.example.app".into(),
        team_id: "ABCDE12345".into(),
        origin: origin.map(Into::into),
        has_password: true,
        has_totp: true,
        once: false,
        created_at_ms: 1,
        used_at_ms: None,
    }
}

fn facts<'a>(place: &'a VerifiedPlace, electron: bool, item: &'a VaultItem) -> FillFacts<'a> {
    FillFacts {
        place,
        electron,
        allow_browser: false,
        field: SECURE,
        kind: FillKind::Password,
        item: Some(item),
        confirm: Confirm::Click,
        fenced: true,
    }
}

#[test]
fn an_app_screen_and_an_electron_page_take_the_item_of_their_own_place() {
    let (screen, saved) = (app(None), item(None));
    let permit = decide_fill(&facts(&screen, false, &saved)).unwrap();
    assert_eq!((permit.item(), permit.origin()), ("item-1", None));

    let (login, saved) = (
        app(page("https://a.com/login", "https://a.com")),
        item(Some("https://a.com")),
    );
    let permit = decide_fill(&facts(&login, true, &saved)).unwrap();
    assert_eq!(permit.origin(), Some("https://a.com"));
    assert!(!permit.plain());
}

#[test]
fn a_browser_is_always_by_hand() {
    let saved = item(Some("https://a.com"));
    let mut chrome = app(page("https://a.com", "https://a.com"));
    chrome.bundle_id = "com.google.Chrome".into();
    assert_eq!(
        decide_fill(&facts(&chrome, true, &saved)),
        Err(FillRefusal::Browser)
    );
    let other = app(page("https://a.com", "https://a.com"));
    let opted_in = FillFacts {
        allow_browser: true,
        ..facts(&other, true, &saved)
    };
    assert_eq!(decide_fill(&opted_in), Err(FillRefusal::Browser));
}

#[test]
fn both_frames_must_be_the_same_https_address() {
    let saved = item(Some("https://a.com"));
    for (near, out, why) in [
        ("http://a.com", "http://a.com", OriginState::Http),
        ("https://a.com", "http://a.com", OriginState::Http),
        (
            "https://a.com",
            "https://evil.net",
            OriginState::FrameOriginMismatch,
        ),
        (
            "https://evil.net",
            "https://a.com",
            OriginState::FrameOriginMismatch,
        ),
        (
            "file:///app/index.html",
            "file:///app/index.html",
            OriginState::Unread,
        ),
    ] {
        let place = app(page(near, out));
        assert_eq!(
            decide_fill(&facts(&place, true, &saved)),
            Err(FillRefusal::Address(why)),
            "{near} in {out}"
        );
    }
    let unread = app(Some(WebPlace::read(None, None)));
    assert_eq!(
        decide_fill(&facts(&unread, true, &saved)),
        Err(FillRefusal::Address(OriginState::Unread))
    );
    // The state alone is not believed: the address itself has to say https.
    let mut forged = app(page("http://a.com", "http://a.com"));
    forged.web.as_mut().unwrap().state = OriginState::Ok;
    assert_eq!(
        decide_fill(&facts(&forged, true, &item(Some("http://a.com")))),
        Err(FillRefusal::Address(OriginState::Unread))
    );
    let mut framed = app(page("https://a.com", "https://evil.net"));
    framed.web.as_mut().unwrap().state = OriginState::Ok;
    assert_eq!(
        decide_fill(&facts(&framed, true, &saved)),
        Err(FillRefusal::Address(OriginState::Unread)),
        "a page around the form with another address is never right"
    );
    let blank = app(None);
    assert_eq!(
        decide_fill(&facts(&blank, true, &item(None))),
        Err(FillRefusal::Address(OriginState::Unread)),
        "an Electron window without a page was not read"
    );
}

#[test]
fn a_page_inside_another_kind_of_app_is_by_hand() {
    let place = app(page("https://a.com", "https://a.com"));
    let saved = item(Some("https://a.com"));
    assert_eq!(
        decide_fill(&facts(&place, false, &saved)),
        Err(FillRefusal::EmbeddedPage)
    );
}

#[test]
fn a_password_goes_into_a_secure_field_only() {
    let (place, saved) = (app(None), item(None));
    for confirm in [Confirm::No, Confirm::Click, Confirm::Attempt] {
        let shown = FillFacts {
            field: PLAIN,
            confirm,
            ..facts(&place, false, &saved)
        };
        assert_eq!(decide_fill(&shown), Err(FillRefusal::NotSecure));
    }
}

#[test]
fn a_field_that_shows_its_text_gets_a_code_only_by_a_click_of_its_own() {
    let (place, saved) = (app(None), item(None));
    let code = |field, confirm| FillFacts {
        field,
        confirm,
        kind: FillKind::Code,
        ..facts(&place, false, &saved)
    };
    assert_eq!(
        decide_fill(&code(PLAIN, Confirm::Attempt)),
        Err(FillRefusal::NotConfirmed),
        "never by itself, also in the middle of a sign-in"
    );
    assert!(decide_fill(&code(PLAIN, Confirm::Click)).unwrap().plain());
    assert!(decide_fill(&code(SECURE, Confirm::Attempt)).is_ok());

    let of = |names| FieldFacts { names, ..PLAIN };
    for field in [
        FieldFacts {
            empty: false,
            ..PLAIN
        },
        FieldFacts {
            single_line: false,
            ..PLAIN
        },
        of("Search"),
        of("Write a comment"),
        of("Chat"),
        of("Message Alex"),
        of("메시지 입력"),
        of("検索"),
        of("CVC"),
        of("Card number"),
    ] {
        assert_eq!(
            decide_fill(&code(field, Confirm::Click)),
            Err(FillRefusal::NotACodeField),
            "{field:?}"
        );
    }
}

#[test]
fn an_item_is_good_for_its_own_app_and_address_only() {
    let place = app(page("https://a.com", "https://a.com"));
    let right = item(Some("https://a.com"));
    let wrong = [
        item(None),
        item(Some("https://b.com")),
        item(Some("https://a.com:8443")),
        item(Some("https://login.a.com")),
        VaultItem {
            app_bundle_id: "com.example.other".into(),
            ..right.clone()
        },
        VaultItem {
            team_id: "ZZZZZ99999".into(),
            ..right.clone()
        },
        VaultItem {
            has_password: false,
            ..right.clone()
        },
    ];
    for saved in &wrong {
        assert_eq!(
            decide_fill(&facts(&place, true, saved)),
            Err(FillRefusal::OtherItem),
            "{saved:?}"
        );
    }
    assert!(decide_fill(&facts(&place, true, &right)).is_ok());
}

#[test]
fn the_owner_and_then_the_lock_come_first() {
    let (place, saved) = (app(None), item(None));
    let all = facts(&place, false, &saved);
    for missing in [
        FillFacts {
            confirm: Confirm::No,
            ..all
        },
        FillFacts { item: None, ..all },
        FillFacts {
            confirm: Confirm::No,
            fenced: false,
            ..all
        },
    ] {
        assert_eq!(decide_fill(&missing), Err(FillRefusal::NotConfirmed));
    }
    assert_eq!(
        decide_fill(&FillFacts {
            fenced: false,
            ..all
        }),
        Err(FillRefusal::NotFenced)
    );
}

/// The helper looks at the field once more right before it writes, with the same words.
#[test]
#[allow(clippy::disallowed_macros)]
fn the_helper_and_the_rule_refuse_the_same_names() {
    let (place, saved) = (app(None), item(None));
    let rows = include_str!("../../../helper/Fixtures/code-fields.tsv");
    let rows: Vec<_> = rows.lines().filter(|l| !l.starts_with('#')).collect();
    assert!(rows.len() > 60);
    for row in rows {
        let (kind, names) = row.split_once('\t').expect("a kind and a name");
        let asked = FillFacts {
            field: FieldFacts { names, ..PLAIN },
            kind: FillKind::Code,
            ..facts(&place, false, &saved)
        };
        assert_eq!(decide_fill(&asked).is_ok(), kind == "fine", "{names}");
    }
}
