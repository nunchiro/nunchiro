//! Pure host allowlist validation and normalization (zero I/O, zero network calls).
use core::fmt::Write;
use core::net::{Ipv4Addr, Ipv6Addr};

pub const HOST_MAX: usize = 253;

/// Normalizes and validates one allowed host entry for a Named Bot Profile.
///
/// Rules:
/// - Lowercase ASCII only (IDNs must be punycode `xn--...` to prevent homograph spoofing).
/// - Rejects wildcards (`*`), schemes, paths, queries, fragments, ports, userinfo, whitespace, and control chars.
/// - Allows exact IPv4 addresses, canonical bracketed IPv6 addresses (`[::1]`), exact `localhost`, and
///   multi-label RFC 1123 DNS hostnames (at least 2 labels, TLD containing at least one ASCII letter).
/// - Strips a single trailing dot on DNS hostnames; rejects leading dots and empty labels (`..`).
pub fn normalize_host(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() > HOST_MAX {
        return Err("invalid profile host: must be 1 to 253 ASCII characters".into());
    }
    if !raw.is_ascii()
        || raw.bytes().any(|b| {
            b.is_ascii_whitespace()
                || b.is_ascii_control()
                || matches!(b, b'*' | b'/' | b'\\' | b'?' | b'#' | b'@' | b'%')
        })
    {
        return Err(format!(
            "invalid profile host {raw:?}: expected a bare ASCII hostname or IP address without wildcards, schemes, or paths"
        ));
    }

    let lower = raw.to_ascii_lowercase();

    // IPv6 literal: either bracketed `[::1]` or bare `::1` (must contain `:` and parse as Ipv6Addr).
    if lower.contains(':') {
        let inner = if let Some(rest) = lower.strip_prefix('[') {
            rest.strip_suffix(']')
                .ok_or_else(|| format!("invalid profile host {raw:?}: unbalanced IPv6 brackets"))?
        } else if lower.contains('[') || lower.contains(']') {
            return Err(format!(
                "invalid profile host {raw:?}: invalid bracket syntax"
            ));
        } else {
            lower.as_str()
        };
        let addr: Ipv6Addr = inner.parse().map_err(|_| {
            format!(
                "invalid profile host {raw:?}: ports are not allowed and IPv6 literal is invalid"
            )
        })?;
        return Ok(format_ipv6(addr));
    }

    if lower.contains('[') || lower.contains(']') {
        return Err(format!(
            "invalid profile host {raw:?}: brackets are only valid for IPv6 addresses"
        ));
    }

    // Strip a single trailing dot for DNS names; reject leading dot or double dots.
    let stripped = lower.strip_suffix('.').unwrap_or(&lower);
    if stripped.is_empty() || stripped.starts_with('.') || stripped.ends_with('.') {
        return Err(format!("invalid profile host {raw:?}: invalid dot syntax"));
    }

    // Exact IPv4 literal.
    if let Ok(v4) = stripped.parse::<Ipv4Addr>() {
        if lower.ends_with('.') {
            return Err(format!(
                "invalid profile host {raw:?}: IPv4 address cannot have a trailing dot"
            ));
        }
        return Ok(v4.to_string());
    }

    if stripped == "localhost" {
        return Ok("localhost".into());
    }

    let labels: Vec<&str> = stripped.split('.').collect();
    if labels.len() < 2 {
        return Err(format!(
            "invalid profile host {raw:?}: single-label hostnames are not allowed"
        ));
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!(
                "invalid profile host {raw:?}: invalid hostname label {label:?}"
            ));
        }
    }
    // TLD must contain at least one ASCII letter (blocks ambiguous numeric forms like `127.1`).
    let tld = labels[labels.len() - 1];
    if !tld.bytes().any(|b| b.is_ascii_lowercase()) {
        return Err(format!(
            "invalid profile host {raw:?}: top-level label must contain a letter"
        ));
    }
    if PUBLIC_SUFFIXES.contains(&stripped) {
        return Err(format!(
            "invalid profile host {raw:?}: public suffixes are too broad; specify a specific domain or subdomain"
        ));
    }

    Ok(stripped.to_string())
}

pub(crate) const PUBLIC_SUFFIXES: &[&str] = &[
    "co.uk",
    "org.uk",
    "ac.uk",
    "gov.uk",
    "com.au",
    "net.au",
    "org.au",
    "co.jp",
    "ne.jp",
    "or.jp",
    "co.kr",
    "or.kr",
    "com.cn",
    "com.tw",
    "com.br",
    "co.nz",
    "co.in",
    "github.io",
    "pages.dev",
    "netlify.app",
    "vercel.app",
    "herokuapp.com",
    "appspot.com",
    "cloudfront.net",
    "amazonaws.com",
    "web.app",
    "firebaseapp.com",
    "blogspot.com",
    "workers.dev",
    "azurewebsites.net",
    "s3.amazonaws.com",
    "fly.dev",
    "onrender.com",
    "railway.app",
    "up.railway.app",
    "supabase.co",
    "glitch.me",
    "replit.dev",
];

/// Formats an IPv6 address using the WHATWG URL serializer (`[::ffff:7f00:1]` for IPv4-mapped addresses).
fn format_ipv6(addr: Ipv6Addr) -> String {
    let segs = addr.segments();
    let (mut best_start, mut best_len) = (0usize, 0usize);
    let mut i = 0;
    while i < 8 {
        if segs[i] == 0 {
            let start = i;
            while i < 8 && segs[i] == 0 {
                i += 1;
            }
            if i - start > best_len {
                best_start = start;
                best_len = i - start;
            }
        } else {
            i += 1;
        }
    }
    let compress = best_len >= 2;
    let mut out = String::with_capacity(42);
    out.push('[');
    let mut idx = 0;
    while idx < 8 {
        if compress && idx == best_start {
            out.push_str("::");
            idx += best_len;
            continue;
        }
        if idx > 0 && !(compress && idx == best_start + best_len) {
            out.push(':');
        }
        let _ = write!(out, "{:x}", segs[idx]);
        idx += 1;
    }
    out.push(']');
    out
}
