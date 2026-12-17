//! The address a sign-in card shows: who owns it, and when it must not be trusted.
use nunchiro_vocab::{OriginState, Site, VerifiedPlace, WebPlace};

fn page(url: &str) -> WebPlace {
    WebPlace::read(Some(url), Some(url))
}

fn site(url: &str) -> Site {
    page(url)
        .site
        .unwrap_or_else(|| panic!("{url} was not read"))
}

#[test]
fn the_registrable_domain_stands_apart() {
    for (url, before, domain, after) in [
        ("https://accounts.google.com", "accounts.", "google.com", ""),
        ("https://google.com/a?b=c", "", "google.com", ""),
        ("https://paypal.com.evil.net", "paypal.com.", "evil.net", ""),
        ("https://www.shop.co.uk", "www.", "shop.co.uk", ""),
        ("https://login.bank.com.my", "login.", "bank.com.my", ""),
        ("https://paypal.github.io", "", "paypal.github.io", ""),
        (
            "https://a.b.web.core.windows.net",
            "a.",
            "b.web.core.windows.net",
            "",
        ),
        ("https://github.io", "", "github.io", ""),
        ("https://Example.COM.:8443/x", "", "example.com", ":8443"),
        ("https://example.com:443", "", "example.com", ""),
        ("https://bank.com@evil.example/", "", "evil.example", ""),
        ("https://evil.net\\@bank.com/", "", "evil.net", ""),
        ("https://127.0.0.1:3000", "", "127.0.0.1", ":3000"),
        ("https://[::1]:3000", "", "[::1]", ":3000"),
        ("https://localhost", "", "localhost", ""),
    ] {
        let s = site(url);
        assert_eq!(
            (
                s.before.as_str(),
                s.domain.as_str(),
                s.after.as_str(),
                s.idn
            ),
            (before, domain, after, false),
            "{url}"
        );
    }
}

/// The Cyrillic letters of "аррӏе" draw like "apple". The card shows `xn--` and a warning, never the letters alone.
#[test]
fn a_host_with_other_letters_is_shown_as_punycode_with_a_warning() {
    for (url, domain) in [
        ("https://аррӏе.com", "xn--80ak6aa92e.com"),
        ("https://xn--80ak6aa92e.com", "xn--80ak6aa92e.com"),
        ("https://login.bücher.example", "xn--bcher-kva.example"),
        ("https://例え。テスト", "xn--r8jz45g.xn--zckzah"),
    ] {
        let s = site(url);
        assert_eq!(s.domain, domain, "{url}");
        assert!(s.idn, "{url}");
        assert!(s.origin.is_ascii(), "{url}");
    }
    assert!(
        site("https://xn--80ak6aa92e.evil.net").idn,
        "in the part before the domain too"
    );
}

#[test]
fn an_address_that_cannot_be_trusted_says_so() {
    let state = |near: Option<&str>, out: Option<&str>| WebPlace::read(near, out).state;
    let ok = Some("https://a.com");
    assert_eq!(state(ok, ok), OriginState::Ok);
    assert_eq!(state(None, ok), OriginState::Unread);
    assert_eq!(state(ok, None), OriginState::Unread);
    for url in [
        "file:///x",
        "app://a",
        "about:blank",
        "",
        "https://",
        "https://a b.com",
        "https://a.com:99999",
        "https://a..com",
    ] {
        assert_eq!(page(url).state, OriginState::Unread, "{url}");
        assert_eq!(page(url).site, None, "{url}");
    }
    let http = Some("http://a.com");
    assert_eq!(state(http, http), OriginState::Http);
    assert_eq!(state(ok, http), OriginState::Http);
    assert_eq!(state(http, ok), OriginState::Http);
    let frame = WebPlace::read(Some("https://evil.net"), ok);
    assert_eq!(frame.state, OriginState::FrameOriginMismatch);
    assert_eq!(
        frame.site.unwrap().domain,
        "evil.net",
        "the frame that gets the words comes first"
    );
    assert_eq!(frame.outer.unwrap().domain, "a.com");
}

fn at(web: Option<WebPlace>) -> VerifiedPlace {
    VerifiedPlace {
        app_name: "Notes Pro".into(),
        bundle_id: "com.example.notes".into(),
        team_id: "ABCDE12345".into(),
        signer: None,
        web,
    }
}

#[test]
fn another_address_is_a_move_and_only_a_good_one_may_be_filled() {
    let first = at(Some(page("https://a.com/login")));
    assert!(!at(Some(page("https://a.com/done"))).moved_from(&first));
    assert!(at(Some(page("https://b.com"))).moved_from(&first));
    assert!(at(Some(page("http://a.com"))).moved_from(&first));
    assert!(
        at(Some(page("https://a.com"))).moved_from(&at(None)),
        "an app screen that turned into a page"
    );
    assert!(
        !at(Some(WebPlace::read(None, None))).moved_from(&first),
        "unread is its own warning"
    );
    assert!(first.may_fill() && at(None).may_fill());
    for web in [
        page("http://a.com"),
        WebPlace::read(None, None),
        WebPlace::read(Some("https://b.com"), Some("https://a.com")),
    ] {
        assert!(!at(Some(web)).may_fill());
    }
}
