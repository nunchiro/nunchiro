//! Read-only Tailscale peer discovery (`tailscale status --json`) and transport classification.
//! Bounded (2 s timeout), fail-closed on missing/offline CLI or invalid peer fields, and never reads keys.
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    net::IpAddr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};

const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(2);
const PEER_CACHE_TTL: Duration = Duration::from_secs(30);
const MAX_PEERS: usize = 500;
const EXTRA_TAILSCALE_PATHS: [&str; 3] = [
    "/usr/local/bin/tailscale",
    "/opt/homebrew/bin/tailscale",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
];

struct PeerCache {
    fetched_at: Instant,
    override_bin: Option<OsString>,
    path_env: Option<OsString>,
    peers: Vec<TailscalePeer>,
}

static PEER_CACHE: Mutex<Option<PeerCache>> = Mutex::new(None);

/// `100.64.0.0/10` (Tailscale IPv4 CGNAT) and `fd7a:115c:a1e0::/48` (Tailscale IPv6 ULA).
pub fn is_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 100 && (o[1] & 0xc0) == 64
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0
        }
    }
}

/// True when `host` is a `*.ts.net` MagicDNS name or a Tailscale IPv4/IPv6 address.
pub fn is_tailscale_host(host: &str) -> bool {
    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return false;
    }
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        return is_tailscale_ip(ip);
    }
    let lower = unbracketed.to_ascii_lowercase();
    lower.len() > ".ts.net".len() && lower.ends_with(".ts.net")
}

/// True when a stored/reported transport string indicates Tailscale (`tailscale` or `ssh+tailscale`).
pub fn is_tailscale_transport(transport: &str) -> bool {
    let t = transport.trim();
    t.eq_ignore_ascii_case("tailscale") || t.eq_ignore_ascii_case("ssh+tailscale")
}

/// Classify a machine's transport from its effective host/alias without spawning any process.
/// When an explicit `host` is set, classify strictly from `host` (ignoring `alias`).
pub fn classify_host(host: Option<&str>, alias: &str) -> &'static str {
    let effective = host.filter(|h| !h.trim().is_empty()).unwrap_or(alias);
    if is_tailscale_host(effective) {
        "tailscale"
    } else {
        "ssh"
    }
}

/// Classify a machine's transport using both direct Tailscale host/IP checks and discovered peers.
pub fn classify_transport(
    host: Option<&str>,
    alias: &str,
    peers: &[TailscalePeer],
) -> &'static str {
    if classify_host(host, alias) == "tailscale" {
        return "tailscale";
    }
    let effective = host.filter(|h| !h.trim().is_empty()).unwrap_or(alias);
    if peers.iter().any(|p| p.matches_host(effective)) {
        return "tailscale";
    }
    "ssh"
}

/// A validated, non-secret Tailscale peer from `tailscale status --json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailscalePeer {
    pub name: String,
    pub host: String,
    pub dns_name: Option<String>,
    pub ipv4: Option<String>,
    pub all_ips: Vec<String>,
    pub online: bool,
    pub os: Option<String>,
}

impl TailscalePeer {
    /// True when `candidate` refers to this peer's MagicDNS name, any of its Tailscale IPs,
    /// or its bare short MagicDNS label.
    pub fn matches_host(&self, candidate: &str) -> bool {
        let norm = candidate.trim().trim_end_matches('.');
        if norm.is_empty() {
            return false;
        }
        let unbracketed = norm
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(norm);
        if self
            .dns_name
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(unbracketed))
        {
            return true;
        }
        if self
            .all_ips
            .iter()
            .any(|ip| ip.eq_ignore_ascii_case(unbracketed))
        {
            return true;
        }
        if !unbracketed.contains('.')
            && self
                .dns_name
                .as_deref()
                .and_then(|d| d.split('.').next())
                .is_some_and(|label| label.eq_ignore_ascii_case(unbracketed))
        {
            return true;
        }
        false
    }
}

#[derive(Deserialize)]
struct StatusOutput {
    #[serde(rename = "Self")]
    self_node: Option<SelfNode>,
    #[serde(rename = "Peer", default)]
    peer: BTreeMap<String, PeerNode>,
}

#[derive(Deserialize)]
struct SelfNode {
    #[serde(rename = "ID")]
    id: Option<String>,
    #[serde(rename = "DNSName")]
    dns_name: Option<String>,
    #[serde(rename = "TailscaleIPs", default)]
    tailscale_ips: Vec<String>,
}

#[derive(Deserialize)]
struct PeerNode {
    #[serde(rename = "ID")]
    id: Option<String>,
    #[serde(rename = "HostName")]
    host_name: Option<String>,
    #[serde(rename = "DNSName")]
    dns_name: Option<String>,
    #[serde(rename = "TailscaleIPs", default)]
    tailscale_ips: Vec<String>,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "OS")]
    os: Option<String>,
}

fn sanitize_alias_candidate(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    if super::valid_alias(trimmed).is_ok() {
        return Some(trimmed.to_string());
    }
    // Reject obvious injection characters rather than mangling crafted strings into aliases.
    if trimmed
        .bytes()
        .any(|b| !(b.is_ascii_alphanumeric() || b" -_.".contains(&b)))
    {
        return None;
    }
    let normalized: String = trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .trim_start_matches('-')
        .chars()
        .take(128)
        .collect();
    super::valid_alias(&normalized).ok().map(|()| normalized)
}

fn is_self_peer(self_node: Option<&SelfNode>, peer: &PeerNode) -> bool {
    let Some(me) = self_node else {
        return false;
    };
    if let (Some(mid), Some(pid)) = (me.id.as_deref(), peer.id.as_deref())
        && !mid.is_empty()
        && mid == pid
    {
        return true;
    }
    if let (Some(mdns), Some(pdns)) = (me.dns_name.as_deref(), peer.dns_name.as_deref()) {
        let m = mdns.trim().trim_end_matches('.');
        let p = pdns.trim().trim_end_matches('.');
        if !m.is_empty() && m.eq_ignore_ascii_case(p) {
            return true;
        }
    }
    peer.tailscale_ips
        .iter()
        .any(|ip| me.tailscale_ips.iter().any(|mip| mip == ip))
}

fn parse_one_peer(peer: PeerNode) -> Option<TailscalePeer> {
    let dns_name = peer
        .dns_name
        .as_deref()
        .map(|s| s.trim().trim_end_matches('.'))
        .filter(|s| !s.is_empty())
        .filter(|s| super::discovery::validate(s, None, None).is_ok())
        .map(String::from);

    let mut ipv4: Option<String> = None;
    let mut all_ips = Vec::new();
    for raw_ip in &peer.tailscale_ips {
        let trimmed = raw_ip.trim();
        let Ok(ip) = trimmed.parse::<IpAddr>() else {
            continue;
        };
        if !is_tailscale_ip(ip) || super::discovery::validate(trimmed, None, None).is_err() {
            continue;
        }
        if ipv4.is_none()
            && let IpAddr::V4(v4) = ip
            && is_tailscale_ip(IpAddr::V4(v4))
        {
            ipv4 = Some(v4.to_string());
        }
        all_ips.push(trimmed.to_string());
    }

    let host = dns_name.clone().or_else(|| ipv4.clone())?;
    super::discovery::validate(&host, None, None).ok()?;

    let dns_label = dns_name.as_deref().and_then(|d| d.split('.').next());
    let name = dns_label
        .and_then(sanitize_alias_candidate)
        .or_else(|| peer.host_name.as_deref().and_then(sanitize_alias_candidate))
        .or_else(|| ipv4.as_deref().and_then(sanitize_alias_candidate))?;
    super::valid_alias(&name).ok()?;

    let os = peer
        .os
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
        .map(String::from);

    Some(TailscalePeer {
        name,
        host,
        dns_name,
        ipv4,
        all_ips,
        online: peer.online,
        os,
    })
}

/// Parse `tailscale status --json` into validated, sorted, non-self Tailscale peers.
pub fn parse_peers(json: &str) -> Vec<TailscalePeer> {
    let Ok(parsed) = serde_json::from_str::<StatusOutput>(json) else {
        return Vec::new();
    };
    let mut seen_hosts = BTreeSet::new();
    let mut out = Vec::new();
    for peer in parsed.peer.into_values() {
        if is_self_peer(parsed.self_node.as_ref(), &peer) {
            continue;
        }
        let Some(entry) = parse_one_peer(peer) else {
            continue;
        };
        if !seen_hosts.insert(entry.host.to_ascii_lowercase()) {
            continue;
        }
        out.push(entry);
        if out.len() >= MAX_PEERS {
            break;
        }
    }
    out.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

pub(crate) fn find_tailscale_bin_in(
    override_bin: Option<&OsStr>,
    path: Option<&OsStr>,
    extra: &[&str],
) -> Option<PathBuf> {
    if let Some(override_bin) = override_bin {
        if override_bin.is_empty() {
            return None;
        }
        let p = PathBuf::from(override_bin);
        return p.is_file().then_some(p);
    }
    let resolved = crate::process::resolve_program("tailscale", path);
    if resolved.is_file() {
        return Some(resolved);
    }
    extra.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// Resolve the `tailscale` binary from `NUNCHIRO_TAILSCALE`, `PATH`, or standard macOS/Unix locations.
pub fn find_tailscale_bin() -> Option<PathBuf> {
    find_tailscale_bin_in(
        std::env::var_os("NUNCHIRO_TAILSCALE").as_deref(),
        std::env::var_os("PATH").as_deref(),
        &EXTRA_TAILSCALE_PATHS,
    )
}

pub(crate) fn discover_peers_with_bin(bin: Option<&Path>) -> Vec<TailscalePeer> {
    let Some(bin) = bin else {
        return Vec::new();
    };
    let mut cmd = crate::process::command(bin);
    cmd.args(["status", "--json"]).stdin(Stdio::null());
    let Ok(out) = super::transport::output(cmd, DISCOVERY_TIMEOUT) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(text) = String::from_utf8(out.stdout) else {
        return Vec::new();
    };
    parse_peers(&text)
}

/// Bounded, read-only local Tailscale peer discovery. Never fails; returns empty if unavailable.
pub fn discover_peers() -> Vec<TailscalePeer> {
    let override_bin = std::env::var_os("NUNCHIRO_TAILSCALE");
    let path_env = std::env::var_os("PATH");
    let bin = find_tailscale_bin_in(
        override_bin.as_deref(),
        path_env.as_deref(),
        &EXTRA_TAILSCALE_PATHS,
    );
    let peers = discover_peers_with_bin(bin.as_deref());
    if let Ok(mut guard) = PEER_CACHE.lock() {
        *guard = Some(PeerCache {
            fetched_at: Instant::now(),
            override_bin,
            path_env,
            peers: peers.clone(),
        });
    }
    peers
}

/// Cached local Tailscale peer discovery (30 s TTL) for periodic background refreshes such as
/// `MachineDetails`, avoiding spawning `tailscale` on every 10 s Machines page poll.
pub fn discover_peers_cached() -> Vec<TailscalePeer> {
    let override_bin = std::env::var_os("NUNCHIRO_TAILSCALE");
    let path_env = std::env::var_os("PATH");
    let now = Instant::now();
    if let Ok(guard) = PEER_CACHE.lock()
        && let Some(cached) = guard.as_ref()
        && cached.override_bin == override_bin
        && cached.path_env == path_env
        && now.saturating_duration_since(cached.fetched_at) < PEER_CACHE_TTL
    {
        return cached.peers.clone();
    }
    discover_peers()
}

#[cfg(test)]
#[path = "tailscale_tests.rs"]
mod tests;
