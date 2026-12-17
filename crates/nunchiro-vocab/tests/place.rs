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

/// The bold part is what its owner had to register. A label that is a public suffix in one country is an ordinary name in
/// another, so `google.go.ai` is a name under `go.ai` that its owner gave away, and it is never bold.
#[test]
fn only_a_real_public_suffix_moves_the_bold_part() {
    for (host, before, domain) in [
        ("accounts.google.go.ai", "accounts.google.", "go.ai"),
        ("login.web.io", "login.", "web.io"),
        ("google.me.io", "google.", "me.io"),
        ("google.id.ai", "google.", "id.ai"),
        ("google.in.ai", "google.", "in.ai"),
        ("google.info.io", "google.", "info.io"),
        ("google.web.de", "google.", "web.de"),
        ("google.co.de", "google.", "co.de"),
        ("accounts.google.co.uk", "accounts.", "google.co.uk"),
        ("accounts.google.co.kr", "accounts.", "google.co.kr"),
        ("accounts.google.co.jp", "accounts.", "google.co.jp"),
        ("accounts.google.com.au", "accounts.", "google.com.au"),
        ("accounts.google.com.br", "accounts.", "google.com.br"),
        ("accounts.google.com.hk", "accounts.", "google.com.hk"),
        ("accounts.google.com.tr", "accounts.", "google.com.tr"),
        ("accounts.google.com.ua", "accounts.", "google.com.ua"),
        ("accounts.google.com.ng", "accounts.", "google.com.ng"),
        ("accounts.google.co.th", "accounts.", "google.co.th"),
        ("accounts.google.co.il", "accounts.", "google.co.il"),
        ("accounts.google.co.za", "accounts.", "google.co.za"),
        ("accounts.google.co.id", "accounts.", "google.co.id"),
        ("accounts.google.co.ke", "accounts.", "google.co.ke"),
        ("accounts.google.com.np", "accounts.", "google.com.np"),
        ("www.service.gov.uk", "www.", "service.gov.uk"),
        ("a.b.go.jp", "a.", "b.go.jp"),
        (
            "accounts-google.up.railway.app",
            "",
            "accounts-google.up.railway.app",
        ),
        (
            "login.google.s3.us-east-1.amazonaws.com",
            "login.",
            "google.s3.us-east-1.amazonaws.com",
        ),
        (
            "google.s3-website-us-west-2.amazonaws.com",
            "",
            "google.s3-website-us-west-2.amazonaws.com",
        ),
        (
            "google.s3.dualstack.eu-west-1.amazonaws.com",
            "",
            "google.s3.dualstack.eu-west-1.amazonaws.com",
        ),
        (
            "google.execute-api.ap-northeast-2.amazonaws.com",
            "",
            "google.execute-api.ap-northeast-2.amazonaws.com",
        ),
        (
            "google.s3.cn-north-1.amazonaws.com.cn",
            "",
            "google.s3.cn-north-1.amazonaws.com.cn",
        ),
        ("s3.google.amazonaws.com", "s3.", "google.amazonaws.com"),
    ] {
        let s = site(&format!("https://{host}"));
        assert_eq!(
            (s.before.as_str(), s.domain.as_str()),
            (before, domain),
            "{host}"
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
    assert!(
        first.moved_from(&at(Some(WebPlace::read(None, None)))),
        "nobody saw this address before the owner started"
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

/// The helper reads the address first and the core reads it again. Both must come to the same origin, or a fill is refused
/// for a page that is the right one, or allowed for one that is not.
#[test]
fn the_helper_and_the_core_read_the_same_origin() {
    let rows = include_str!("../../../helper/Fixtures/origins.tsv");
    let plain = |raw: &str| {
        let mut parts = raw.split("\\u{");
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let (hex, rest) = part.split_once('}').expect("a whole escape");
            out.extend(u32::from_str_radix(hex, 16).ok().and_then(char::from_u32));
            out.push_str(rest);
        }
        out
    };
    let rows: Vec<_> = rows.lines().filter(|l| !l.starts_with('#')).collect();
    assert!(rows.len() > 30);
    for row in rows {
        let (url, origin) = row.split_once('\t').expect("an address and its origin");
        let read = page(&plain(url)).site.map(|s| s.origin);
        assert_eq!(read.as_deref().unwrap_or("-"), origin, "{url}");
        if let Some(read) = read {
            assert_eq!(site(&read).origin, read, "reading it again changes nothing");
        }
    }
}
