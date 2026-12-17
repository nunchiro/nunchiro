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
                _ => false,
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
/// shared hosts and the usual second levels of country domains. The whole address is always shown beside it, so a
/// suffix it does not know makes the bold part shorter and never hides who owns the rest.
fn registrable(host: &str) -> usize {
    let labels: Vec<&str> = host.split('.').collect();
    if host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok() || labels.len() < 2 {
        return 0;
    }
    let tail = |n: usize| labels[labels.len() - n.min(labels.len())..].join(".");
    let listed = |n: usize| {
        labels.len() >= n && {
            let t = tail(n);
            PUBLIC_SUFFIXES.contains(&t.as_str()) || SHARED_HOSTS.contains(&t.as_str())
        }
    };
    let country =
        labels[labels.len() - 1].len() == 2 && COUNTRY_SECOND.contains(&labels[labels.len() - 2]);
    let suffix = (2..=4)
        .rev()
        .find(|n| listed(*n))
        .unwrap_or(1 + usize::from(country));
    host.len() - tail(suffix + 1).len()
}

/// Second levels under which countries sell names, as in `example.co.th`.
const COUNTRY_SECOND: &[&str] = &[
    "ac", "asn", "co", "com", "edu", "firm", "gen", "go", "gob", "gouv", "gov", "gv", "id", "in",
    "ind", "info", "lg", "ltd", "me", "mil", "ne", "net", "nhs", "nom", "or", "org", "pe", "plc",
    "re", "sch", "web",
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
