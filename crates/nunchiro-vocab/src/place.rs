//! Where the owner is about to sign in, as Nunchiro itself read it: the app from its code signature and the address from
//! the live page. Nothing here may come from an agent.
//!
//! Pure: the helper and the desktop app bring the raw origins, this file splits and judges them once for both.
use crate::host::PUBLIC_SUFFIXES;
use core::net::{Ipv4Addr, Ipv6Addr};
use serde::{Deserialize, Serialize};

/// What can be said about the address of a web page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OriginState {
    /// `https`, and the frame with the form has the address of the whole page.
    Ok,
    /// The page has no encryption.
    Http,
    /// The frame with the form comes from another address than the page around it.
    FrameOriginMismatch,
    /// The address could not be read. A state of a newer Nunchiro counts as this too.
    #[serde(other)]
    Unread,
}

/// One address, split so that the part somebody had to register stands out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Site {
    /// Scheme, host and port, with the host in ASCII (`xn--`).
    pub origin: String,
    /// What stands before the registrable domain, with its dot. Anybody may choose this part.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before: String,
    /// The registrable domain, or the whole host when it has none (an IP address, `localhost`).
    pub domain: String,
    /// The port with its colon, when it is not the usual one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after: String,
    /// The host has letters outside ASCII, which can look like other letters.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub idn: bool,
}

/// The web page of a place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WebPlace {
    pub state: OriginState,
    /// The frame that has the form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<Site>,
    /// The page around it, when that is another address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer: Option<Site>,
}

/// The app and the page the owner's hands would type into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct VerifiedPlace {
    pub app_name: String,
    pub bundle_id: String,
    pub team_id: String,
    /// The maker named in the app's signing certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer: Option<String>,
    /// Absent: a screen of the app itself, with no web page in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebPlace>,
}

impl VerifiedPlace {
    /// Whether the address is another one than `first` had. An address that cannot be read now is its own warning.
    pub fn moved_from(&self, first: &Self) -> bool {
        match (&first.web, &self.web) {
            (None, now) => now.is_some(),
            (Some(a), Some(b)) => match (&a.site, &b.site) {
                (Some(a), Some(b)) => a.origin != b.origin,
                // It could not be read when the owner started, so this is the first address they can check.
                (None, Some(_)) => true,
                (_, None) => false,
            },
            (Some(_), None) => false,
        }
    }

    /// Whether a saved login could ever be filled here: an app screen, or a page that is `Ok`.
    pub fn may_fill(&self) -> bool {
        self.web.as_ref().is_none_or(|w| w.state == OriginState::Ok)
    }
}

impl WebPlace {
    /// Judges the addresses of the frame with the form and of the page around it.
    pub fn read(nearest: Option<&str>, outermost: Option<&str>) -> Self {
        let (Some((near_tls, near)), Some((out_tls, out))) =
            (nearest.and_then(split), outermost.and_then(split))
        else {
            return Self {
                state: OriginState::Unread,
                site: None,
                outer: None,
            };
        };
        let same = near.origin == out.origin;
        let state = match (near_tls && out_tls, same) {
            (false, _) => OriginState::Http,
            (true, false) => OriginState::FrameOriginMismatch,
            (true, true) => OriginState::Ok,
        };
        Self {
            state,
            site: Some(near),
            outer: (!same).then_some(out),
        }
    }
}

/// Splits the address of a web page. `None` for anything that is not a plain `http` or `https` address. The flag says
/// whether it is `https`.
fn split(url: &str) -> Option<(bool, Site)> {
    let (scheme, rest) = url.split_once("://")?;
    let tls = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#', '\\']).next()?;
    // `https://bank.com@evil.com` is evil.com.
    let place = authority.rsplit('@').next()?;
    let (host, port) = match place.rfind(':') {
        Some(at) if !place.ends_with(']') => (&place[..at], Some(&place[at + 1..])),
        _ => (place, None),
    };
    let usual = if tls { "443" } else { "80" };
    let after = match port {
        None | Some("") => String::new(),
        Some(p) if p.parse::<u16>().is_err() => return None,
        Some(p) if p == usual => String::new(),
        Some(p) => format!(":{p}"),
    };
    let (host, idn) = ascii_host(host)?;
    let at = registrable(&host);
    let origin = format!("{}://{host}{after}", if tls { "https" } else { "http" });
    let site = Site {
        origin,
        before: host[..at].to_string(),
        domain: host[at..].to_string(),
        after,
        idn,
    };
    Some((tls, site))
}

/// The host in ASCII, and whether it had or stands for other letters.
fn ascii_host(raw: &str) -> Option<(String, bool)> {
    if let Some(inner) = raw.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let ip: Ipv6Addr = inner.parse().ok()?;
        return Some((format!("[{ip}]"), false));
    }
    let host = raw.strip_suffix('.').unwrap_or(raw).to_lowercase();
    let labels: Option<Vec<String>> = host
        // The full stops that browsers read as a dot too.
        .split(['.', '\u{3002}', '\u{ff0e}', '\u{ff61}'])
        .map(|label| {
            if label.is_ascii() {
                Some(label.to_string())
            } else {
                Some(format!("xn--{}", punycode(label)?))
            }
        })
        .collect();
    let host = labels?.join(".");
    let fine = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    };
    if host.len() > crate::HOST_MAX || !host.split('.').all(fine) {
        return None;
    }
    let idn = host.split('.').any(|l| l.starts_with("xn--"));
    Some((host, idn))
}

/// Where the registrable domain starts in `host`. Nunchiro carries no copy of the Public Suffix List: it knows common
/// shared hosts and the second levels under which countries sell names. The whole address is always shown beside it, so a
/// suffix it does not know makes the bold part shorter and never hides who owns the rest. The other way round is the
/// danger: a name taken for a suffix puts the label before it, which anybody may choose, in bold.
fn registrable(host: &str) -> usize {
    let labels: Vec<&str> = host.split('.').collect();
    if host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok() || labels.len() < 2 {
        return 0;
    }
    let tail = |n: usize| labels[labels.len() - n.min(labels.len())..].join(".");
    let listed = |n: usize| {
        labels.len() >= n && {
            let t = tail(n);
            PUBLIC_SUFFIXES.contains(&t.as_str())
                || SHARED_HOSTS.contains(&t.as_str())
                || regional_aws(&t)
        }
    };
    let country = country_second(labels[labels.len() - 2], labels[labels.len() - 1]);
    let suffix = (2..=6)
        .rev()
        .find(|n| listed(*n))
        .unwrap_or(1 + usize::from(country));
    host.len() - tail(suffix + 1).len()
}

/// Whether `second.country` is a suffix under which that country sells names, as in `example.co.th`.
fn country_second(second: &str, country: &str) -> bool {
    COUNTRY_ANY.contains(&country)
        || COUNTRY_SECOND
            .iter()
            .any(|(c, seconds)| *c == country && seconds.split(' ').any(|s| s == second))
}

/// The services of Amazon that give every customer a name of their own under a region, as in
/// `example.s3.eu-west-1.amazonaws.com`.
fn regional_aws(suffix: &str) -> bool {
    let Some(service) = suffix
        .strip_suffix(".amazonaws.com")
        .or_else(|| suffix.strip_suffix(".amazonaws.com.cn"))
    else {
        return false;
    };
    let region = |r: &str| {
        r.split('-').count() >= 3 && !r.contains('.') && r.ends_with(|c: char| c.is_ascii_digit())
    };
    if let Some((name, at)) = service.split_once('.') {
        return match name {
            "execute-api" => region(at),
            "s3" | "s3-website" => region(at.strip_prefix("dualstack.").unwrap_or(at)),
            _ => false,
        };
    }
    let old = service.strip_prefix("s3-website-");
    old.or_else(|| service.strip_prefix("s3-"))
        .is_some_and(region)
}

/// Countries where every second level is such a suffix.
const COUNTRY_ANY: &[&str] = &["er", "fk", "jm", "mm", "np", "pg"];

/// The second levels under which a country sells names. A pair that is not here is an ordinary name: anybody can own
/// `go.ai` or `web.io`.
const COUNTRY_SECOND: &[(&str, &str)] = &[
    ("uk", "ac co gov ltd me net nhs org plc police"),
    ("au", "asn com edu gov id net org"),
    ("nz", "ac co gen govt mil net org school"),
    ("za", "ac co edu gov law net nom org school web"),
    ("ie", "gov"),
    ("jp", "ac ad co ed go gr lg ne or"),
    ("kr", "ac co go hs mil ne or pe re sc"),
    ("cn", "ac com edu gov mil net org"),
    ("hk", "com edu gov idv net org"),
    ("mo", "com edu gov net org"),
    ("tw", "com edu gov idv mil net org"),
    ("sg", "com edu gov net org"),
    ("in", "ac co com edu firm gen gov ind mil net nic org res"),
    ("id", "ac biz co go mil my net or sch web"),
    ("my", "biz com edu gov mil name net org"),
    ("ph", "com edu gov mil net ngo org"),
    ("th", "ac co go in mi net or"),
    ("vn", "ac biz com edu gov health info name net org pro"),
    ("kh", "com edu gov net org"),
    ("la", "com edu gov info net org"),
    ("lk", "ac com edu gov net org sch"),
    ("bd", "ac co com edu gov info mil net org sch tv"),
    ("pk", "ac com edu gob gov net org web"),
    (
        "br",
        "adv app art blog com dev eco edu eng gov ind inf jus med mil net org pro srv tv",
    ),
    ("ar", "com edu gob gov int mil net org"),
    ("mx", "com edu gob net org"),
    ("co", "com edu gov mil net nom org"),
    ("pe", "com edu gob mil net nom org"),
    ("cl", "co gob gov mil"),
    ("ve", "co com edu gob gov info net org web"),
    ("ec", "com edu fin gob gov info med mil net org pro"),
    ("uy", "com edu gub mil net org"),
    ("py", "com coop edu gov mil net org"),
    ("bo", "com edu gob int mil net org tv"),
    ("cr", "ac co ed fi go or sa"),
    ("gt", "com edu gob ind mil net org"),
    ("pa", "ac com edu gob med net nom org"),
    ("do", "art com edu gob gov mil net org web"),
    ("sv", "com edu gob org"),
    ("hn", "com edu gob mil net org"),
    ("ni", "ac co com edu gob net nom org"),
    ("pr", "biz com edu gov info net org pro"),
    ("tt", "co com edu gov net org"),
    (
        "tr",
        "av bel biz com dr edu gen gov info k12 mil name net org pol tel tv web",
    ),
    ("il", "ac co gov idf k12 muni net org"),
    ("ae", "ac co gov mil net org sch"),
    ("sa", "com edu gov med net org pub sch"),
    ("qa", "com edu gov mil net org sch"),
    ("kw", "com edu gov net org"),
    ("bh", "com edu gov net org"),
    ("om", "co com edu gov med net org"),
    ("jo", "com edu gov mil net org"),
    ("lb", "com edu gov net org"),
    ("eg", "ac com edu gov info mil net org sci"),
    ("ma", "ac co gov net org press"),
    ("tn", "com ens fin gov ind info net org"),
    ("dz", "com edu gov net org"),
    ("ly", "com edu gov med net org plc sch"),
    ("ng", "com edu gov mil mobi name net org sch"),
    ("gh", "com edu gov mil org"),
    ("ke", "ac co go info me mobi ne or sc"),
    ("tz", "ac co go hotel info me mil ne or sc tv"),
    ("ug", "ac co com go ne or org sc"),
    ("et", "biz com edu gov info name net org"),
    ("zm", "ac co com edu gov net org sch"),
    ("zw", "ac co gov mil org"),
    ("bw", "ac co gov net org"),
    ("mz", "ac co edu gov net org"),
    ("mu", "ac co com gov net or org"),
    ("sn", "com edu gouv org"),
    ("ci", "ac co com ed edu go gouv net or org"),
    ("cm", "co com gov net"),
    ("ua", "com edu gov in net org"),
    ("pl", "biz com edu gov info mil net nom org shop sklep"),
    ("at", "ac co gv or"),
    ("be", "ac"),
    ("fr", "asso com gouv nom prd tm"),
    ("es", "com edu gob nom org"),
    ("pt", "com edu gov int net nome org publ"),
    ("gr", "com edu gov net org"),
    ("cy", "ac biz com gov ltd net org pro"),
    ("mt", "com edu net org"),
    ("hu", "co info org"),
    ("ro", "com firm info nom org tm"),
    ("rs", "ac co edu gov in org"),
    ("ba", "com edu gov mil net org"),
    ("mk", "com edu gov inf name net org"),
    ("al", "com edu gov mil net org"),
    ("ee", "com edu gov med org"),
    ("lv", "com edu gov id net org"),
    ("by", "com gov mil"),
    ("ge", "com edu gov net org"),
    ("am", "co com net org"),
    ("az", "biz co com edu gov info name net org pro"),
    ("kz", "com edu gov mil net org"),
    ("uz", "co com net org"),
    ("kg", "com edu gov mil net org"),
    ("fj", "ac biz com gov info net org pro"),
    ("io", "co com edu gov mil net nom org"),
    ("ai", "com net off org"),
    ("me", "ac co edu gov its net org priv"),
    ("im", "ac co com net org tt tv"),
    ("gg", "co net org"),
    ("je", "co net org"),
    ("gi", "com edu gov ltd mod org"),
    ("ag", "co com net nom org"),
    ("sh", "com gov mil net org"),
    ("ac", "com edu gov mil net org"),
    ("sc", "com edu gov net org"),
    ("vc", "com edu gov mil net org"),
    ("ws", "com edu gov net org"),
];

/// Hosts that give every customer a name of their own, beside `PUBLIC_SUFFIXES`.
const SHARED_HOSTS: &[&str] = &[
    "azurefd.net",
    "azurestaticapps.net",
    "blob.core.windows.net",
    "codeberg.page",
    "cloudfunctions.net",
    "deno.dev",
    "duckdns.org",
    "framer.app",
    "framer.website",
    "gitbook.io",
    "gitlab.io",
    "godaddysites.com",
    "hf.space",
    "loca.lt",
    "lovable.app",
    "myshopify.com",
    "ngrok-free.app",
    "ngrok-free.dev",
    "ngrok.app",
    "ngrok.io",
    "notion.site",
    "r2.dev",
    "readthedocs.io",
    "repl.co",
    "replit.app",
    "run.app",
    "sharepoint.com",
    "square.site",
    "streamlit.app",
    "surge.sh",
    "translate.goog",
    "trycloudflare.com",
    "web.core.windows.net",
    "webflow.io",
    "weebly.com",
    "wixsite.com",
    "wixstudio.com",
    "wordpress.com",
];

/// RFC 3492, encoding only.
fn punycode(label: &str) -> Option<String> {
    const BASE: u32 = 36;
    const T_MIN: u32 = 1;
    const T_MAX: u32 = 26;
    let adapt = |delta: u32, points: u32, first: bool| {
        let mut delta = if first { delta / 700 } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((BASE - T_MIN) * T_MAX) / 2 {
            delta /= BASE - T_MIN;
            k += BASE;
        }
        k + (BASE * delta) / (delta + 38)
    };
    let digit = |d: u32| char::from_digit(d + 10, 36).or_else(|| char::from_digit(d - 26, 10));
    let input: Vec<u32> = label.chars().map(u32::from).collect();
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = u32::try_from(out.len()).ok()?;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias, mut done) = (128u32, 0u32, 72u32, basic);
    while (done as usize) < input.len() {
        let next = *input.iter().filter(|c| **c >= n).min()?;
        delta = delta.checked_add((next - n).checked_mul(done + 1)?)?;
        n = next;
        for c in &input {
            if *c < n {
                delta = delta.checked_add(1)?;
            }
            if *c != n {
                continue;
            }
            let (mut q, mut k) = (delta, BASE);
            loop {
                let t = k.saturating_sub(bias).clamp(T_MIN, T_MAX);
                if q < t {
                    break;
                }
                out.push(digit(t + (q - t) % (BASE - t))?);
                q = (q - t) / (BASE - t);
                k += BASE;
            }
            out.push(digit(q)?);
            bias = adapt(delta, done + 1, done == basic);
            delta = 0;
            done += 1;
        }
        delta = delta.checked_add(1)?;
        n += 1;
    }
    Some(out)
}
