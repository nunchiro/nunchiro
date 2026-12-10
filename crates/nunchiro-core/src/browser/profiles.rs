//! Named bot browser profiles, normalized host allowlists, monotonic binding epochs, and revocation checks.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, Ipv6Addr};

use super::{AGENT_DEFAULT_KEY, AGENT_DEFAULT_SEALED};

/// Feature key storing the list of owner-defined browser profiles (and optional `hosts` allowlist per named profile).
pub const PROFILES_KEY: &str = "browser.profiles";
/// Feature key storing per-space owner profile picks (`[[space_id, profile_id], ...]`).
pub const SPACE_PROFILES_KEY: &str = "browser.space_profiles";
/// Feature key storing bot -> `{ profile_id, epoch }` bindings (window-only write).
pub const BOT_PROFILES_KEY: &str = "browser.bot_profiles";
/// Core-managed monotonic epoch counter persisted alongside `browser.bot_profiles` so restarts and unbinds never reuse an epoch.
pub const BOT_PROFILE_EPOCH_KEY: &str = "browser.bot_profile_epoch";

pub const BUILT_IN_PROFILE: &str = "default";
pub const OWNER_PROFILE: &str = "you";
pub const PROFILE_ID_MAX: usize = 32;
pub const NAMED_PROFILES_MAX: usize = 15;
pub const PROFILE_HOSTS_MAX: usize = 64;
pub const BOT_PROFILES_MAX: usize = 64;
pub const HOST_MAX: usize = 253;
pub const BOT_ID_MAX: usize = 80;

pub const PROFILE_REVOKED_PREFIX: &str = "profile_revoked:";

/// Authoritative profile binding carried on browser verb jobs for bound bots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProfileRef {
    pub id: String,
    pub epoch: u64,
    #[serde(default)]
    pub hosts: Vec<String>,
}

/// Stored binding entry in `browser.bot_profiles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotProfileBinding {
    pub profile_id: String,
    pub epoch: u64,
}

/// True only when `browser.agent_default` is explicitly `"sealed"`.
/// Absent (existing install before answering migration card) or `"built-in"` reads as shared/built-in.
pub fn agent_default_is_sealed(features: &BTreeMap<String, Value>) -> bool {
    features.get(AGENT_DEFAULT_KEY).and_then(Value::as_str) == Some(AGENT_DEFAULT_SEALED)
}

pub fn valid_named_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= PROFILE_ID_MAX
        && id != BUILT_IN_PROFILE
        && id != OWNER_PROFILE
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn valid_bot_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= BOT_ID_MAX
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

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

const PUBLIC_SUFFIXES: &[&str] = &[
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
        use std::fmt::Write;
        let _ = write!(out, "{:x}", segs[idx]);
        idx += 1;
    }
    out.push(']');
    out
}

/// Validates and normalizes an array of host allowlist strings.
pub fn normalize_hosts_value(val: &Value) -> Result<Vec<String>, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| "profile hosts must be a list of hostnames".to_string())?;
    if arr.len() > PROFILE_HOSTS_MAX {
        return Err(format!(
            "a browser profile may list at most {PROFILE_HOSTS_MAX} allowed hosts"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let raw = item
            .as_str()
            .ok_or_else(|| "profile hosts entries must be strings".to_string())?;
        let norm = normalize_host(raw)?;
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    Ok(out)
}

/// Reads named profiles (`id -> hosts`) from `browser.profiles`.
/// Matches the app's 15 named profile cap and skips invalid/built-in/owner IDs.
pub fn known_named_profiles(features: &BTreeMap<String, Value>) -> BTreeMap<String, Vec<String>> {
    let Some(profiles) = features.get(PROFILES_KEY) else {
        return BTreeMap::new();
    };
    known_named_profiles_from_value(profiles)
}

pub fn known_named_profiles_from_value(profiles: &Value) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for row in profiles
        .get("list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !valid_named_profile_id(id) || out.contains_key(id) {
            continue;
        }
        if out.len() >= NAMED_PROFILES_MAX {
            break;
        }
        let hosts = row
            .get("hosts")
            .and_then(|v| normalize_hosts_value(v).ok())
            .unwrap_or_default();
        out.insert(id.to_string(), hosts);
    }
    out
}

/// Reads stored `browser.bot_profiles` entries (`bot_id -> BotProfileBinding`).
pub fn stored_bot_profiles(
    features: &BTreeMap<String, Value>,
) -> BTreeMap<String, BotProfileBinding> {
    let Some(map) = features.get(BOT_PROFILES_KEY).and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (bot_id, entry) in map {
        if !valid_bot_id(bot_id) || out.len() >= BOT_PROFILES_MAX {
            continue;
        }
        let Some(profile_id) = entry
            .get("profile_id")
            .or_else(|| entry.get("profile"))
            .and_then(Value::as_str)
            .or_else(|| entry.as_str())
        else {
            continue;
        };
        if !valid_named_profile_id(profile_id) {
            continue;
        }
        let epoch = entry.get("epoch").and_then(Value::as_u64).unwrap_or(0);
        out.insert(
            bot_id.clone(),
            BotProfileBinding {
                profile_id: profile_id.to_string(),
                epoch,
            },
        );
    }
    out
}

/// Current monotonic epoch persisted in `features` (maximum of the stored counter and any binding's epoch).
pub fn current_epoch(features: &BTreeMap<String, Value>) -> u64 {
    let counter = features
        .get(BOT_PROFILE_EPOCH_KEY)
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let max_entry = stored_bot_profiles(features)
        .values()
        .map(|b| b.epoch)
        .max()
        .unwrap_or(0);
    counter.max(max_entry)
}

/// Resolves an active `ProfileRef` for `bot_id` if and only if:
/// - `browser.agent_default` is `"sealed"`,
/// - `bot_id` has a valid binding in `browser.bot_profiles` with `epoch > 0` (or valid stored binding),
/// - the bound `profile_id` is not built-in/`"you"` and exists in `browser.profiles.list`.
pub fn active_bot_profile_ref(
    features: &BTreeMap<String, Value>,
    bot_id: &str,
) -> Option<ProfileRef> {
    if !agent_default_is_sealed(features) {
        return None;
    }
    let binding = stored_bot_profiles(features).remove(bot_id)?;
    if binding.epoch == 0 {
        return None;
    }
    let named = known_named_profiles(features);
    let hosts = named.get(&binding.profile_id)?.clone();
    Some(ProfileRef {
        id: binding.profile_id,
        epoch: binding.epoch,
        hosts,
    })
}

/// Validates a `browser.profiles` patch value and returns a normalized value (with normalized `hosts` on rows).
pub fn check_and_normalize_profiles(value: &Value) -> Result<Value, String> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let obj = value
        .as_object()
        .ok_or_else(|| "browser.profiles must be a JSON object".to_string())?;
    let mut out = obj.clone();
    if let Some(list_val) = obj.get("list") {
        let arr = list_val
            .as_array()
            .ok_or_else(|| "browser.profiles.list must be an array".to_string())?;
        let mut norm_list = Vec::with_capacity(arr.len());
        for row in arr {
            let Some(row_obj) = row.as_object() else {
                norm_list.push(row.clone());
                continue;
            };
            let mut norm_row = row_obj.clone();
            let id = row_obj
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(hosts_val) = row_obj.get("hosts") {
                if hosts_val.is_null() {
                    norm_row.remove("hosts");
                } else {
                    let hosts = normalize_hosts_value(hosts_val)?;
                    if id == BUILT_IN_PROFILE && !hosts.is_empty() {
                        return Err(
                            "the built-in browser profile cannot carry a bot host allowlist".into(),
                        );
                    }
                    if hosts.is_empty() {
                        norm_row.remove("hosts");
                    } else {
                        norm_row.insert("hosts".into(), json!(hosts));
                    }
                }
            }
            norm_list.push(Value::Object(norm_row));
        }
        out.insert("list".into(), Value::Array(norm_list));
    }
    Ok(Value::Object(out))
}

/// Parses and validates a caller-supplied `browser.bot_profiles` patch value (`bot_id -> profile_id`).
fn parse_bot_profiles_patch(value: &Value) -> Result<BTreeMap<String, String>, String> {
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    let map = value
        .as_object()
        .ok_or_else(|| "browser.bot_profiles must be a JSON object".to_string())?;
    if map.len() > BOT_PROFILES_MAX {
        return Err(format!(
            "browser.bot_profiles may hold at most {BOT_PROFILES_MAX} bot bindings"
        ));
    }
    let mut parsed = BTreeMap::new();
    for (bot_id, entry) in map {
        if !valid_bot_id(bot_id) {
            return Err(format!(
                "invalid bot id in browser.bot_profiles: {bot_id:?}"
            ));
        }
        let obj = entry.as_object().ok_or_else(|| {
            format!("browser.bot_profiles.{bot_id}: expected an object with \"profile_id\"")
        })?;
        for key in obj.keys() {
            if !matches!(key.as_str(), "profile_id" | "epoch") {
                return Err(format!(
                    "browser.bot_profiles.{bot_id}: unknown field {key:?}"
                ));
            }
        }
        if let Some(ep) = obj.get("epoch")
            && !ep.is_u64()
        {
            return Err(format!(
                "browser.bot_profiles.{bot_id}.epoch must be a non-negative integer"
            ));
        }
        let profile_id = obj
            .get("profile_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!("browser.bot_profiles.{bot_id}: missing string field \"profile_id\"")
            })?;
        if profile_id == BUILT_IN_PROFILE || profile_id == OWNER_PROFILE {
            return Err(
                "bot browser profile bindings cannot point to the built-in or owner store".into(),
            );
        }
        if !valid_named_profile_id(profile_id) {
            return Err(format!(
                "invalid browser profile id {profile_id:?} in browser.bot_profiles"
            ));
        }
        parsed.insert(bot_id.clone(), profile_id.to_string());
    }
    Ok(parsed)
}

fn default_named_profile_from_value(profiles: &Value) -> Option<String> {
    let known = known_named_profiles_from_value(profiles);
    profiles
        .get("default")
        .and_then(Value::as_str)
        .filter(|id| known.contains_key(*id))
        .map(String::from)
}

fn space_profile_ids_from_value(val: &Value) -> BTreeSet<String> {
    val.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row.as_array()?.get(1)?.as_str())
        .filter(|id| valid_named_profile_id(id))
        .map(String::from)
        .collect()
}

/// Returns the known named profile id explicitly picked for `session_id` in `browser.space_profiles`, if any.
pub fn space_profile_pick_id(
    features: &BTreeMap<String, Value>,
    session_id: &str,
) -> Option<String> {
    let known = known_named_profiles(features);
    features
        .get(SPACE_PROFILES_KEY)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|row| {
            let arr = row.as_array()?;
            (arr.first()?.as_str()? == session_id)
                .then(|| arr.get(1)?.as_str())
                .flatten()
        })
        .filter(|id| known.contains_key(*id))
        .map(String::from)
}

/// Returns `browser.profiles.default` when it names a known non-built-in profile.
pub fn default_named_profile_id(features: &BTreeMap<String, Value>) -> Option<String> {
    features
        .get(PROFILES_KEY)
        .and_then(default_named_profile_from_value)
}

/// Resolves an owner-controlled named profile pick (`browser.space_profiles` or non-private
/// `browser.profiles.default`) that is not a bot binding.
pub fn owner_named_profile_pick(
    features: &BTreeMap<String, Value>,
    session_id: Option<&str>,
    bot_id: Option<&str>,
    is_private: bool,
) -> Option<String> {
    if let Some(sid) = session_id {
        let has_row = features
            .get(SPACE_PROFILES_KEY)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|row| {
                row.as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                    == Some(sid)
            });
        if has_row {
            return space_profile_pick_id(features, sid);
        }
    }
    if let Some(bid) = bot_id
        && features
            .get(BOT_PROFILES_KEY)
            .and_then(Value::as_object)
            .is_some_and(|map| map.contains_key(bid))
    {
        return None;
    }
    if is_private {
        return None;
    }
    default_named_profile_id(features)
}

fn check_dedicated_profile_conflicts(
    bindings: &BTreeMap<String, String>,
    effective_default: Option<&str>,
    effective_space_profiles: &BTreeSet<String>,
    bot_side_error: bool,
) -> Result<(), String> {
    for (bot_id, profile_id) in bindings {
        if effective_default == Some(profile_id.as_str()) {
            return Err(if bot_side_error {
                format!(
                    "browser profile {profile_id:?} is the default browser profile; use a dedicated profile for bot {bot_id:?}"
                )
            } else {
                format!(
                    "browser profile {profile_id:?} is bound to bot {bot_id:?} and cannot be set as the default browser profile"
                )
            });
        }
        if effective_space_profiles.contains(profile_id) {
            return Err(if bot_side_error {
                format!(
                    "browser profile {profile_id:?} is already used by a browser space; use a dedicated profile for bot {bot_id:?}"
                )
            } else {
                format!(
                    "browser profile {profile_id:?} is bound to bot {bot_id:?} and cannot be picked for another space"
                )
            });
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_bot_profiles_patch(
    raw_bots: &Value,
    prev_bindings: &BTreeMap<String, BotProfileBinding>,
    prev_epoch: u64,
    effective_sealed: bool,
    resealing: bool,
    effective_profiles: &BTreeMap<String, Vec<String>>,
    effective_default: Option<&str>,
    effective_space_profiles: &BTreeSet<String>,
    out: &mut BTreeMap<String, Value>,
) -> Result<(bool, BTreeMap<String, String>), String> {
    let next_map = parse_bot_profiles_patch(raw_bots)?;
    let strict_removal = next_map.len() < prev_bindings.len()
        && next_map.iter().all(|(b, p)| {
            prev_bindings
                .get(b)
                .is_some_and(|prev| prev.profile_id == *p)
        });
    if !next_map.is_empty() && !effective_sealed && !strict_removal {
        return Err(
            "bot browser profile bindings are refused while browser.agent_default is \"built-in\""
                .into(),
        );
    }
    for (bot_id, profile_id) in &next_map {
        if !effective_profiles.contains_key(profile_id) {
            return Err(format!(
                "browser.bot_profiles.{bot_id}: unknown browser profile {profile_id:?}"
            ));
        }
    }
    if !strict_removal {
        check_dedicated_profile_conflicts(
            &next_map,
            effective_default,
            effective_space_profiles,
            true,
        )?;
    }
    let changed = (resealing && (!next_map.is_empty() || !prev_bindings.is_empty()))
        || prev_bindings.len() != next_map.len()
        || next_map
            .iter()
            .any(|(b, p)| prev_bindings.get(b).map(|x| x.profile_id.as_str()) != Some(p.as_str()))
        || prev_bindings.keys().any(|b| !next_map.contains_key(b));
    if changed {
        let (val, cursor) =
            stamp_changed_bot_epochs(&next_map, prev_bindings, prev_epoch, resealing, raw_bots)?;
        out.insert(BOT_PROFILES_KEY.to_string(), val);
        out.insert(BOT_PROFILE_EPOCH_KEY.to_string(), json!(cursor));
        return Ok((true, next_map));
    }
    // Unchanged binding map: preserve valid distinct epochs; assign fresh monotonic epochs to zero/duplicate rows.
    let mut cursor = prev_epoch;
    let mut seen_epochs = BTreeSet::new();
    let mut repaired = false;
    let mut kept = Map::new();
    for (bot_id, prev) in prev_bindings {
        let epoch = if prev.epoch > 0 && seen_epochs.insert(prev.epoch) {
            prev.epoch
        } else {
            cursor = cursor
                .checked_add(1)
                .ok_or_else(|| "browser profile epoch overflow".to_string())?;
            seen_epochs.insert(cursor);
            repaired = true;
            cursor
        };
        kept.insert(
            bot_id.clone(),
            json!({ "profile_id": prev.profile_id, "epoch": epoch }),
        );
    }
    let val = if kept.is_empty() && raw_bots.is_null() {
        Value::Null
    } else {
        Value::Object(kept)
    };
    out.insert(BOT_PROFILES_KEY.to_string(), val);
    if repaired {
        out.insert(BOT_PROFILE_EPOCH_KEY.to_string(), json!(cursor));
    }
    Ok((repaired, next_map))
}

fn stamp_changed_bot_epochs(
    next_map: &BTreeMap<String, String>,
    prev_bindings: &BTreeMap<String, BotProfileBinding>,
    prev_epoch: u64,
    resealing: bool,
    raw_bots: &Value,
) -> Result<(Value, u64), String> {
    let mut cursor = prev_epoch;
    let mut seen_epochs = BTreeSet::new();
    let mut stamped = Map::new();
    let mut bumped = false;
    for (bot_id, profile_id) in next_map {
        let epoch = match prev_bindings.get(bot_id) {
            Some(prev)
                if !resealing
                    && prev.profile_id == *profile_id
                    && prev.epoch > 0
                    && seen_epochs.insert(prev.epoch) =>
            {
                prev.epoch
            }
            _ => {
                cursor = cursor
                    .checked_add(1)
                    .ok_or_else(|| "browser profile epoch overflow".to_string())?;
                seen_epochs.insert(cursor);
                bumped = true;
                cursor
            }
        };
        stamped.insert(
            bot_id.clone(),
            json!({ "profile_id": profile_id, "epoch": epoch }),
        );
    }
    if !bumped {
        cursor = cursor
            .checked_add(1)
            .ok_or_else(|| "browser profile epoch overflow".to_string())?;
    }
    let val = if stamped.is_empty() && raw_bots.is_null() {
        Value::Null
    } else {
        Value::Object(stamped)
    };
    Ok((val, cursor))
}

fn apply_reseal_epoch_bump(
    prev_bindings: &BTreeMap<String, BotProfileBinding>,
    prev_epoch: u64,
    effective_profiles: &BTreeMap<String, Vec<String>>,
    out: &mut BTreeMap<String, Value>,
) -> Result<(), String> {
    let mut cursor = prev_epoch;
    let mut stamped = Map::new();
    for (bot_id, prev) in prev_bindings {
        if effective_profiles.contains_key(&prev.profile_id) {
            cursor = cursor
                .checked_add(1)
                .ok_or_else(|| "browser profile epoch overflow".to_string())?;
            stamped.insert(
                bot_id.clone(),
                json!({ "profile_id": prev.profile_id, "epoch": cursor }),
            );
        }
    }
    if cursor == prev_epoch {
        cursor = cursor
            .checked_add(1)
            .ok_or_else(|| "browser profile epoch overflow".to_string())?;
    }
    out.insert(BOT_PROFILES_KEY.to_string(), Value::Object(stamped));
    out.insert(BOT_PROFILE_EPOCH_KEY.to_string(), json!(cursor));
    Ok(())
}

struct EffectiveBrowserState {
    was_sealed: bool,
    effective_sealed: bool,
    resealing: bool,
    profiles: BTreeMap<String, Vec<String>>,
    default: Option<String>,
    space_profiles: BTreeSet<String>,
}

fn effective_browser_state(
    current: &BTreeMap<String, Value>,
    out: &BTreeMap<String, Value>,
) -> EffectiveBrowserState {
    let effective_agent_default = match out.get(AGENT_DEFAULT_KEY) {
        Some(Value::Null) => None,
        Some(v) => v.as_str(),
        None => current.get(AGENT_DEFAULT_KEY).and_then(Value::as_str),
    };
    let effective_sealed = effective_agent_default == Some(AGENT_DEFAULT_SEALED);
    let was_sealed = agent_default_is_sealed(current);
    let profiles = match out.get(PROFILES_KEY) {
        Some(Value::Null) => BTreeMap::new(),
        Some(v) => known_named_profiles_from_value(v),
        None => known_named_profiles(current),
    };
    let default = match out.get(PROFILES_KEY) {
        Some(Value::Null) => None,
        Some(v) => default_named_profile_from_value(v),
        None => default_named_profile_id(current),
    };
    let space_profiles = match out.get(SPACE_PROFILES_KEY) {
        Some(Value::Null) => BTreeSet::new(),
        Some(v) => space_profile_ids_from_value(v),
        None => current
            .get(SPACE_PROFILES_KEY)
            .map(space_profile_ids_from_value)
            .unwrap_or_default(),
    };
    EffectiveBrowserState {
        was_sealed,
        effective_sealed,
        resealing: !was_sealed && effective_sealed,
        profiles,
        default,
        space_profiles,
    }
}

/// Validates and rewrites a feature patch covering `browser.profiles`, `browser.space_profiles`,
/// `browser.bot_profiles`, `browser.bot_profile_epoch`, and `browser.agent_default` together atomically.
///
/// Returns `(rewritten_patch, bindings_changed)`.
pub(crate) fn prepare_browser_feature_patch(
    current: &BTreeMap<String, Value>,
    patch: &BTreeMap<String, Value>,
) -> Result<(BTreeMap<String, Value>, bool), String> {
    if patch.contains_key(BOT_PROFILE_EPOCH_KEY) {
        return Err(format!(
            "{BOT_PROFILE_EPOCH_KEY} is managed by the core and cannot be written directly"
        ));
    }

    let mut out = patch.clone();
    let profiles_touched = patch.contains_key(PROFILES_KEY);
    let space_profiles_touched = patch.contains_key(SPACE_PROFILES_KEY);
    let bot_profiles_touched = patch.contains_key(BOT_PROFILES_KEY);
    let agent_default_touched = patch.contains_key(AGENT_DEFAULT_KEY);
    if !profiles_touched
        && !space_profiles_touched
        && !bot_profiles_touched
        && !agent_default_touched
    {
        return Ok((out, false));
    }

    if let Some(raw_profiles) = patch.get(PROFILES_KEY) {
        out.insert(
            PROFILES_KEY.to_string(),
            check_and_normalize_profiles(raw_profiles)?,
        );
    }

    let eff = effective_browser_state(current, &out);
    let (was_sealed, effective_sealed, resealing) =
        (eff.was_sealed, eff.effective_sealed, eff.resealing);
    let (effective_profiles, effective_default, effective_space_profiles) =
        (eff.profiles, eff.default, eff.space_profiles);
    let prev_bindings = stored_bot_profiles(current);
    let prev_epoch = current_epoch(current);

    let (bot_changed, effective_bindings) = if let Some(raw_bots) = patch.get(BOT_PROFILES_KEY) {
        apply_bot_profiles_patch(
            raw_bots,
            &prev_bindings,
            prev_epoch,
            effective_sealed,
            resealing,
            &effective_profiles,
            effective_default.as_deref(),
            &effective_space_profiles,
            &mut out,
        )?
    } else {
        if profiles_touched && !prev_bindings.is_empty() {
            for (bot_id, binding) in &prev_bindings {
                if !effective_profiles.contains_key(&binding.profile_id) {
                    return Err(format!(
                        "browser profile {:?} is bound to bot {bot_id:?}; unbind it first",
                        binding.profile_id
                    ));
                }
            }
        }
        let cur: BTreeMap<String, String> = prev_bindings
            .iter()
            .map(|(b, e)| (b.clone(), e.profile_id.clone()))
            .collect();
        (false, cur)
    };

    if (profiles_touched || space_profiles_touched) && !effective_bindings.is_empty() {
        check_dedicated_profile_conflicts(
            &effective_bindings,
            effective_default.as_deref(),
            &effective_space_profiles,
            false,
        )?;
    }

    if bot_changed {
        return Ok((out, true));
    }

    // Switching browser.agent_default from "sealed" to "built-in" while bot bindings exist
    // bumps the monotonic epoch so active bound views close and queued bound verbs drop.
    if was_sealed && !effective_sealed && !prev_bindings.is_empty() {
        let next_epoch = prev_epoch
            .checked_add(1)
            .ok_or_else(|| "browser profile epoch overflow".to_string())?;
        out.insert(BOT_PROFILE_EPOCH_KEY.to_string(), json!(next_epoch));
        return Ok((out, true));
    }

    // Switching browser.agent_default from "built-in" back to "sealed" while bindings exist
    // advances every surviving binding to a fresh monotonic epoch so pre-rollback epochs never revive.
    if resealing && !prev_bindings.is_empty() {
        apply_reseal_epoch_bump(&prev_bindings, prev_epoch, &effective_profiles, &mut out)?;
        return Ok((out, true));
    }

    // Any browser.profiles edit wakes browser_next so active bound views refresh hosts even without bot bindings.
    Ok((out, profiles_touched))
}
