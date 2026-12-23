//! OpenRouter native provider:
//! - Short-lived 1-use OAuth PKCE sign-in on `127.0.0.1:0` with code exchange in core only.
//! - Dedicated no-dialog Keychain item (`start_secrets::keep` / `kept` / `forget_kept`); key never
//!   written to files, logs, errors, or diagnostics.
//! - Checked integer micro-USD parsing for `GET /api/v1/key` and `GET /api/v1/credits` with 60 s
//!   per-generation cache and single-flight refresh (no fresh authenticated result => no auto spend).
//! - Isolated harness seat builders for Claude Code (Anthropic skin), Codex (`responses`), and Hermes.
pub(crate) mod meter;
mod pkce;

pub(crate) fn valid_seat_model(model: &str) -> bool {
    is_valid_model_slug(model)
        && model.split_once('/').is_some_and(|(vendor, name)| {
            !vendor.contains(':') && !name.starts_with(':') && !name.contains('/')
        })
}

mod seats;

pub(crate) fn seat_root(home: &Path, id: &str) -> Result<PathBuf, String> {
    if !crate::store::valid_id(id) {
        return Err("operation not granted".into());
    }
    seats::ensure_private_subdir(home, &["openrouter-seats", id])
}

pub use seats::{
    ANTHROPIC_SKIN_BASE_URL, CODEX_OPENROUTER_BASE_URL, CODEX_OPENROUTER_ENV_KEY,
    CODEX_OPENROUTER_WIRE_API, ClaudeSkinSeat, CodexOpenrouterSeat, DEFAULT_SMALL_FAST_MODEL,
    HermesOpenrouterSeat, prepare_claude_skin_seat, prepare_codex_openrouter_seat,
    prepare_hermes_openrouter_seat, render_codex_openrouter_config, resolve_hermes_binary,
};

use crate::{
    start_secrets::{self, Kept},
    themes_online::Client,
};
use nunchiro_wire::{
    OpenrouterHarness, OpenrouterOverflowCap, OpenrouterStatus, ProviderReply, ProviderReq,
    WireResponse,
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const KEYCHAIN_SERVICE: &str = "Nunchiro OpenRouter key (core only)";
pub(crate) const OPENROUTER_AUTH_URL: &str = "https://openrouter.ai/auth";
const OPENROUTER_API_ORIGIN: &str = "https://openrouter.ai/";
const KEY_PATH: &str = "api/v1/key";
const CREDITS_PATH: &str = "api/v1/credits";
const EXCHANGE_PATH: &str = "api/v1/auth/keys";
const BODY_CAP: usize = 64 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const CACHE_TTL: Duration = Duration::from_secs(60);
const MAX_CAP_MICRO_USD: u64 = 1_000_000_000_000; // $1,000,000 upper sanity bound
const CONFIG_VERSION: u32 = 1;

/// Outcome of validating an incoming PKCE callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkceCallbackOutcome {
    pub accepted: bool,
    pub status_code: u16,
    pub error: Option<String>,
}

/// Secret byte buffer zeroed on drop and redacted in Debug output.
pub(crate) struct SecretBytes(Vec<u8>);

impl SecretBytes {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    pub(crate) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        for b in &mut self.0 {
            // Volatile zeroization so freed memory never retains key material.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validates an OpenRouter model slug (`1..=100` chars `[a-z0-9._:/-]`, rejecting `:free` for auto overflow).
pub fn is_valid_model_slug(s: &str) -> bool {
    if s.is_empty() || s.len() > 100 {
        return false;
    }
    if s.starts_with(['/', ':', '-'])
        || s.ends_with(['/', ':'])
        || s.contains("..")
        || s.contains("//")
    {
        return false;
    }
    if !s.bytes().all(|b| {
        b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || matches!(b, b'.' | b'_' | b':' | b'/' | b'-')
    }) {
        return false;
    }
    !s.split(':').skip(1).any(|tag| tag == "free")
}

/// Maps an OpenRouter model slug to its canonical maker label.
///
/// `anthropic/` -> `"anthropic"`, `openai/` -> `"openai"`, `google/` -> `"google"`,
/// `x-ai/` -> `"xai"`, other valid vendor -> `"other:<vendor>"`,
/// `openrouter/*` or no-vendor slug -> `"unknown"`.
pub fn maker_from_slug(slug: &str) -> Cow<'static, str> {
    let Some((vendor, rest)) = slug.split_once('/') else {
        return Cow::Borrowed("unknown");
    };
    if vendor.is_empty() || rest.is_empty() || vendor == "openrouter" {
        return Cow::Borrowed("unknown");
    }
    match vendor {
        "anthropic" => Cow::Borrowed("anthropic"),
        "openai" => Cow::Borrowed("openai"),
        "google" => Cow::Borrowed("google"),
        "x-ai" => Cow::Borrowed("xai"),
        other => {
            if other.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            }) && !other.contains("..")
            {
                Cow::Owned(format!("other:{other}"))
            } else {
                Cow::Borrowed("unknown")
            }
        }
    }
}

fn parse_json_exponent(exp_str: &str) -> Option<i32> {
    let (neg, digits) = if let Some(rest) = exp_str.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = exp_str.strip_prefix('+') {
        (false, rest)
    } else {
        (false, exp_str)
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut val: i32 = 0;
    for b in digits.bytes() {
        val = val.checked_mul(10)?.checked_add(i32::from(b - b'0'))?;
    }
    if neg { val.checked_neg() } else { Some(val) }
}

/// Exact checked decimal-to-integer micro-USD parser from raw JSON number text (no `f64`).
///
/// Rejects negative numbers, NaN/Inf, quoted strings, malformed JSON numbers, and `u64` overflow.
/// When more than 6 fractional digits are present after applying any exponent, `round_up == true`
/// rounds upward (safe for spend/usage) and `round_up == false` truncates downward (safe for limits/credits).
pub fn parse_decimal_micro_usd(raw: &str, round_up: bool) -> Option<u64> {
    if raw.is_empty() || raw.starts_with(['-', '+']) {
        return None;
    }
    let (mantissa, exp) = match raw.find(['e', 'E']) {
        Some(idx) => (&raw[..idx], parse_json_exponent(&raw[idx + 1..])?),
        None => (raw, 0i32),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (i, f)
        }
        None => (mantissa, ""),
    };
    if int_part.is_empty()
        || !int_part.bytes().all(|b| b.is_ascii_digit())
        || (int_part.len() > 1 && int_part.starts_with('0'))
    {
        return None;
    }
    let mut digits: Vec<u8> = Vec::with_capacity(int_part.len() + frac_part.len());
    digits.extend(int_part.bytes().map(|b| b - b'0'));
    digits.extend(frac_part.bytes().map(|b| b - b'0'));
    let first_nz = digits.iter().position(|&d| d != 0);
    let Some(start) = first_nz else {
        return Some(0);
    };
    let sig = &digits[start..];
    let shift = i64::from(exp)
        .checked_add(6)?
        .checked_sub(frac_part.len() as i64)?;
    if shift >= 0 {
        if shift > 20 {
            return None;
        }
        let mut acc: u64 = 0;
        for &d in sig {
            acc = acc.checked_mul(10)?.checked_add(u64::from(d))?;
        }
        for _ in 0..shift {
            acc = acc.checked_mul(10)?;
        }
        return Some(acc);
    }
    let drop = shift.unsigned_abs();
    if drop >= sig.len() as u64 {
        return Some(u64::from(round_up));
    }
    let keep = sig.len() - (drop as usize);
    let mut acc: u64 = 0;
    for &d in &sig[..keep] {
        acc = acc.checked_mul(10)?.checked_add(u64::from(d))?;
    }
    let has_rem = sig[keep..].iter().any(|&d| d != 0);
    if has_rem && round_up {
        acc = acc.checked_add(1)?;
    }
    Some(acc)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredConfig {
    version: u32,
    #[serde(default)]
    harness: OpenrouterHarness,
    #[serde(default)]
    overflow_cap: OpenrouterOverflowCap,
}

impl Default for StoredConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            harness: OpenrouterHarness::Claude,
            overflow_cap: OpenrouterOverflowCap::Off,
        }
    }
}

fn config_path(home: &Path) -> PathBuf {
    home.join("providers/openrouter/config.json")
}

fn load_config(home: &Path) -> StoredConfig {
    let path = config_path(home);
    let Ok(file) = crate::store::open_regular(&path) else {
        return StoredConfig::default();
    };
    let Ok(bytes) = crate::store::read_capped(file, 64 * 1024) else {
        return StoredConfig::default();
    };
    serde_json::from_slice::<StoredConfig>(&bytes)
        .ok()
        .filter(|c| c.version == CONFIG_VERSION)
        .unwrap_or_default()
}

fn save_config(home: &Path, cfg: &StoredConfig) -> Result<(), String> {
    let dir = seats::ensure_private_subdir(home, &["providers", "openrouter"])?;
    let path = dir.join("config.json");
    let bytes = serde_json::to_vec_pretty(cfg)
        .map_err(|_| "could not encode OpenRouter settings".to_string())?;
    crate::store::atomic_write(&path, &bytes)?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

fn validate_overflow_cap(cap: OpenrouterOverflowCap) -> Result<OpenrouterOverflowCap, String> {
    match cap {
        OpenrouterOverflowCap::Off => Ok(OpenrouterOverflowCap::Off),
        OpenrouterOverflowCap::PerRun { micro_usd }
        | OpenrouterOverflowCap::PerDay { micro_usd } => {
            if micro_usd == 0 {
                return Ok(OpenrouterOverflowCap::Off);
            }
            if micro_usd > MAX_CAP_MICRO_USD {
                return Err("OpenRouter overflow cap exceeds limit".into());
            }
            Ok(cap)
        }
    }
}

#[cfg(test)]
type TestApiOverride = (String, Option<PathBuf>);
#[cfg(test)]
static TEST_KEYCHAIN: LazyLock<Mutex<BTreeMap<PathBuf, Vec<u8>>>> = LazyLock::new(Default::default);
#[cfg(test)]
static TEST_API_OVERRIDE: LazyLock<Mutex<Option<TestApiOverride>>> =
    LazyLock::new(Default::default);

fn keychain_path(home: &Path) -> Option<PathBuf> {
    start_secrets::keychain(|k| std::env::var(k).ok()).filter(|_| {
        start_secrets::hardened()
            && (std::env::var_os("NUNCHIRO_KEYCHAIN").is_some() || !start_secrets::temp_home(home))
    })
}

fn register_key_for_logs(key: &SecretBytes) {
    if let Ok(text) = std::str::from_utf8(key.as_bytes()) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            crate::logs::register(trimmed, "openrouter");
        }
    }
}

fn load_key_bytes(home: &Path) -> Result<Option<SecretBytes>, String> {
    let loaded = match keychain_path(home) {
        Some(kc) => match start_secrets::kept(&kc, KEYCHAIN_SERVICE, home) {
            Kept::Absent => None,
            Kept::Refused => {
                return Err("the Keychain did not allow reading the OpenRouter key".into());
            }
            Kept::Data(bytes) => Some(SecretBytes::new(bytes)),
        },
        #[cfg(test)]
        None => TEST_KEYCHAIN
            .lock()
            .ok()
            .and_then(|m| m.get(home).cloned())
            .map(SecretBytes::new),
        #[cfg(not(test))]
        None => None,
    };
    if let Some(ref key) = loaded {
        register_key_for_logs(key);
    }
    Ok(loaded)
}

fn store_key_bytes(home: &Path, key: &SecretBytes) -> Result<(), String> {
    let text = std::str::from_utf8(key.as_bytes())
        .map(str::trim)
        .map_err(|_| "OpenRouter API key is invalid".to_string())?;
    if text.is_empty() || text.len() > 512 || text.chars().any(char::is_control) {
        return Err("OpenRouter API key is invalid".into());
    }
    if let Ok(Some(old)) = load_key_bytes(home)
        && let Ok(old_str) = std::str::from_utf8(old.as_bytes())
    {
        crate::logs::unregister(old_str.trim());
    }
    match keychain_path(home) {
        Some(kc) => start_secrets::keep(&kc, KEYCHAIN_SERVICE, home, text.as_bytes(), true)?,
        #[cfg(test)]
        None => {
            TEST_KEYCHAIN
                .lock()
                .map_err(|_| "OpenRouter Keychain unavailable".to_string())?
                .insert(home.to_path_buf(), text.as_bytes().to_vec());
        }
        #[cfg(not(test))]
        None => return Err("the Keychain is unavailable for storing the OpenRouter key".into()),
    }
    crate::logs::register(text, "openrouter");
    Ok(())
}

fn delete_key_bytes(home: &Path) {
    if let Ok(Some(old)) = load_key_bytes(home)
        && let Ok(old_str) = std::str::from_utf8(old.as_bytes())
    {
        crate::logs::unregister(old_str.trim());
    }
    match keychain_path(home) {
        Some(kc) => start_secrets::forget_kept(&kc, KEYCHAIN_SERVICE, home),
        #[cfg(test)]
        None => {
            if let Ok(mut m) = TEST_KEYCHAIN.lock() {
                m.remove(home);
            }
        }
        #[cfg(not(test))]
        None => {}
    }
}

fn api_client() -> Result<Client, String> {
    #[cfg(test)]
    if let Ok(guard) = TEST_API_OVERRIDE.lock()
        && let Some((origin, prog)) = guard.as_ref()
    {
        let mut c = Client::new(origin, HTTP_TIMEOUT)?;
        if let Some(p) = prog {
            c = c.with_program(p.clone());
        }
        return Ok(c);
    }
    Client::new(OPENROUTER_API_ORIGIN, HTTP_TIMEOUT)
}

#[derive(Deserialize)]
struct ExchangeResponse {
    key: String,
}

pub(super) fn exchange_authorization_code(
    code: &str,
    verifier: &str,
) -> Result<SecretBytes, String> {
    let payload = serde_json::to_vec(&serde_json::json!({
        "code": code,
        "code_verifier": verifier,
        "code_challenge_method": "S256",
    }))
    .map_err(|_| "OpenRouter sign-in could not encode exchange request".to_string())?;
    let payload = SecretBytes::new(payload);
    let client = api_client()?;
    let raw = client
        .post_json(EXCHANGE_PATH, BODY_CAP, payload.as_bytes())
        .map_err(|_| "OpenRouter sign-in could not exchange the authorization code".to_string())?;
    let raw = SecretBytes::new(raw);
    let parsed: ExchangeResponse = serde_json::from_slice(raw.as_bytes())
        .map_err(|_| "OpenRouter sign-in returned an unreadable key response".to_string())?;
    let parsed_key = SecretBytes::new(parsed.key.into_bytes());
    let trimmed = std::str::from_utf8(parsed_key.as_bytes())
        .map(str::trim)
        .map(|s| s.as_bytes().to_vec())
        .map_err(|_| "OpenRouter sign-in returned an unreadable key response".to_string())?;
    if trimmed.is_empty() {
        return Err("OpenRouter sign-in returned an empty API key".into());
    }
    Ok(SecretBytes::new(trimmed))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CreditSnapshot {
    key_label: Option<String>,
    key_limit_micro_usd: Option<u64>,
    key_limit_remaining_micro_usd: Option<u64>,
    key_usage_micro_usd: Option<u64>,
    key_usage_daily_micro_usd: Option<u64>,
    credits_total_micro_usd: Option<u64>,
    credits_usage_micro_usd: Option<u64>,
    credits_remaining_micro_usd: Option<u64>,
}

#[derive(Deserialize)]
struct KeyEnvelope {
    data: KeyData,
}

#[derive(Deserialize)]
struct KeyData {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    limit: Option<Box<serde_json::value::RawValue>>,
    #[serde(default)]
    limit_remaining: Option<Box<serde_json::value::RawValue>>,
    #[serde(default)]
    usage: Option<Box<serde_json::value::RawValue>>,
    #[serde(default)]
    usage_daily: Option<Box<serde_json::value::RawValue>>,
}

#[derive(Deserialize)]
struct CreditsEnvelope {
    data: CreditsData,
}

#[derive(Deserialize)]
struct CreditsData {
    total_credits: Box<serde_json::value::RawValue>,
    total_usage: Box<serde_json::value::RawValue>,
}

fn sanitize_label(label: Option<String>) -> Option<String> {
    let s = label?;
    let clean: String = s.chars().filter(|c| !c.is_control()).take(64).collect();
    let trimmed = clean.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_key_payload(bytes: &[u8]) -> Result<CreditSnapshot, String> {
    let env: KeyEnvelope = serde_json::from_slice(bytes)
        .map_err(|_| "OpenRouter key answer could not be read".to_string())?;
    let limit = match env.data.limit {
        Some(v) => Some(
            parse_decimal_micro_usd(v.get(), false)
                .ok_or("OpenRouter key answer had an invalid limit")?,
        ),
        None => None,
    };
    let limit_remaining = match env.data.limit_remaining {
        Some(v) => Some(
            parse_decimal_micro_usd(v.get(), false)
                .ok_or("OpenRouter key answer had an invalid remaining limit")?,
        ),
        None => None,
    };
    let usage = match env.data.usage {
        Some(v) => Some(
            parse_decimal_micro_usd(v.get(), true)
                .ok_or("OpenRouter key answer had an invalid usage")?,
        ),
        None => None,
    };
    let usage_daily = match env.data.usage_daily {
        Some(v) => Some(
            parse_decimal_micro_usd(v.get(), true)
                .ok_or("OpenRouter key answer had an invalid daily usage")?,
        ),
        None => None,
    };
    Ok(CreditSnapshot {
        key_label: sanitize_label(env.data.label),
        key_limit_micro_usd: limit,
        key_limit_remaining_micro_usd: limit_remaining,
        key_usage_micro_usd: usage,
        key_usage_daily_micro_usd: usage_daily,
        ..Default::default()
    })
}

fn parse_credits_payload(bytes: &[u8], snap: &mut CreditSnapshot) -> Result<(), String> {
    let env: CreditsEnvelope = serde_json::from_slice(bytes)
        .map_err(|_| "OpenRouter credits answer could not be read".to_string())?;
    let total = parse_decimal_micro_usd(env.data.total_credits.get(), false)
        .ok_or("OpenRouter credits answer had an invalid total")?;
    let used = parse_decimal_micro_usd(env.data.total_usage.get(), true)
        .ok_or("OpenRouter credits answer had an invalid usage")?;
    snap.credits_total_micro_usd = Some(total);
    snap.credits_usage_micro_usd = Some(used);
    snap.credits_remaining_micro_usd = Some(total.saturating_sub(used));
    Ok(())
}

fn fetch_key_and_credits(key: &SecretBytes) -> Result<CreditSnapshot, String> {
    let key_str = std::str::from_utf8(key.as_bytes())
        .map(str::trim)
        .map_err(|_| "OpenRouter API key is invalid".to_string())?;
    let auth_header = SecretBytes::new(format!("Authorization: Bearer {key_str}\n").into_bytes());
    let client = api_client()?;
    let key_bytes = client
        .get_with_headers(KEY_PATH, BODY_CAP, auth_header.as_bytes())
        .map_err(|_| "could not reach OpenRouter to check key limits".to_string())?;
    let mut snap = parse_key_payload(&key_bytes)?;
    let credits_bytes = client
        .get_with_headers(CREDITS_PATH, BODY_CAP, auth_header.as_bytes())
        .map_err(|_| "could not reach OpenRouter to check credits".to_string())?;
    parse_credits_payload(&credits_bytes, &mut snap)?;
    Ok(snap)
}

#[derive(Default)]
struct HomeCache {
    generation: u64,
    refreshing: bool,
    fetched_at: Option<Instant>,
    checked_at_ms: Option<u64>,
    snapshot: Option<CreditSnapshot>,
    error: Option<String>,
}

struct HomeSlot {
    state: Mutex<HomeCache>,
    cv: Condvar,
}

impl Default for HomeSlot {
    fn default() -> Self {
        Self {
            state: Mutex::new(HomeCache::default()),
            cv: Condvar::new(),
        }
    }
}

static CACHES: LazyLock<Mutex<HashMap<PathBuf, Arc<HomeSlot>>>> = LazyLock::new(Default::default);
static SEAT_GRANTS: LazyLock<Mutex<BTreeMap<PathBuf, BTreeSet<String>>>> =
    LazyLock::new(Default::default);

fn slot_for(home: &Path) -> Arc<HomeSlot> {
    let mut map = CACHES.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(home.to_path_buf()).or_default().clone()
}

fn bump_generation(home: &Path) {
    let slot = slot_for(home);
    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.generation = guard.generation.saturating_add(1);
    guard.fetched_at = None;
    guard.checked_at_ms = None;
    guard.snapshot = None;
    guard.error = None;
    slot.cv.notify_all();
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub(super) fn store_key_and_bump(home: &Path, key: &SecretBytes) -> Result<(), String> {
    store_key_bytes(home, key)?;
    bump_generation(home);
    Ok(())
}

pub(super) fn refresh_credits_after_connect(home: &Path) {
    let _ = refresh_credits_single_flight(home, true);
}

pub(crate) fn has_key(home: &Path) -> bool {
    matches!(load_key_bytes(home), Ok(Some(_)))
}

/// Refreshes `/api/v1/key` and `/api/v1/credits` with 60 s per-generation caching and single-flight coalescing.
pub(crate) fn refresh_credits_single_flight(
    home: &Path,
    force: bool,
) -> (Option<CreditSnapshot>, bool, Option<u64>, Option<String>) {
    let slot = slot_for(home);
    let generation = {
        let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let fresh = guard
                .fetched_at
                .is_some_and(|t| t.elapsed() < CACHE_TTL && guard.error.is_none());
            if !force && fresh {
                return (
                    guard.snapshot.clone(),
                    true,
                    guard.checked_at_ms,
                    guard.error.clone(),
                );
            }
            if !guard.refreshing {
                guard.refreshing = true;
                break guard.generation;
            }
            guard = slot.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            if !force {
                let is_fresh = guard
                    .fetched_at
                    .is_some_and(|t| t.elapsed() < CACHE_TTL && guard.error.is_none());
                return (
                    guard.snapshot.clone(),
                    is_fresh,
                    guard.checked_at_ms,
                    guard.error.clone(),
                );
            }
        }
    };

    let ended = meter::ended(home);
    let result = match load_key_bytes(home) {
        #[cfg(test)]
        Ok(Some(key)) if key.as_bytes() == b"fixture-balance" => slot
            .state
            .lock()
            .unwrap()
            .snapshot
            .clone()
            .ok_or_else(|| "provider_unverified".into()),
        Ok(Some(key)) => fetch_key_and_credits(&key),
        Ok(None) => Err("OpenRouter is not connected".into()),
        Err(e) => Err(e),
    };

    let mut guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.refreshing = false;
    if guard.generation == generation {
        let now = Instant::now();
        let ms = now_ms();
        match result {
            Ok(snap) => {
                meter::reconcile(home, &ended, &snap);
                guard.snapshot = Some(snap);
                guard.fetched_at = Some(now);
                guard.checked_at_ms = Some(ms);
                guard.error = None;
            }
            Err(e) => {
                guard.fetched_at = None;
                guard.checked_at_ms = Some(ms);
                guard.error = Some(e);
            }
        }
    }
    let out = (
        guard.snapshot.clone(),
        guard
            .fetched_at
            .is_some_and(|t| t.elapsed() < CACHE_TTL && guard.error.is_none()),
        guard.checked_at_ms,
        guard.error.clone(),
    );
    slot.cv.notify_all();
    out
}

/// True only when connected AND verified against OpenRouter within 60 s for the current key generation.
pub fn has_fresh_verified_credits(home: &Path) -> bool {
    let Ok(Some(_)) = load_key_bytes(home) else {
        return false;
    };
    let slot = slot_for(home);
    let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.snapshot.is_some()
        && guard.error.is_none()
        && guard.fetched_at.is_some_and(|t| t.elapsed() < CACHE_TTL)
}

/// Grants a specific local OpenRouter seat permission to read the Keychain key via `nunchiro provider key openrouter`.
pub fn grant_seat_key_access(home: &Path, session_id: &str) {
    let mut map = SEAT_GRANTS.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(home.to_path_buf())
        .or_default()
        .insert(session_id.to_string());
}

/// Revokes seat key access when an OpenRouter seat ends.
pub fn revoke_seat_key_access(home: &Path, session_id: &str) {
    let mut map = SEAT_GRANTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(set) = map.get_mut(home) {
        set.remove(session_id);
    }
}

/// True when `session_id` has an active OpenRouter key-helper grant for `home`.
pub fn seat_may_read_key(home: &Path, session_id: &str) -> bool {
    SEAT_GRANTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(home)
        .is_some_and(|set| set.contains(session_id))
}

/// Reads the OpenRouter API key from the Keychain for the socket-only `nunchiro provider key openrouter` helper.
pub fn read_key_for_helper(home: &Path) -> Result<String, String> {
    let Some(bytes) = load_key_bytes(home)? else {
        return Err("OpenRouter is not connected".into());
    };
    let s = std::str::from_utf8(bytes.as_bytes())
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "OpenRouter API key is invalid".to_string())?;
    crate::logs::register(s, "openrouter");
    Ok(s.to_string())
}

pub fn status(home: &Path, refresh: bool) -> Result<OpenrouterStatus, String> {
    let cfg = load_config(home);
    let connected = load_key_bytes(home)?.is_some();
    let hermes_installed = resolve_hermes_binary(home).is_some();
    if !connected {
        return Ok(OpenrouterStatus {
            connected: false,
            fresh: false,
            harness: cfg.harness,
            overflow_cap: cfg.overflow_cap,
            hermes_installed,
            ..Default::default()
        });
    }
    let (snap, fresh, checked_at_ms, credits_error) = if refresh {
        refresh_credits_single_flight(home, true)
    } else {
        let slot = slot_for(home);
        let guard = slot.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_fresh = guard
            .fetched_at
            .is_some_and(|t| t.elapsed() < CACHE_TTL && guard.error.is_none());
        (
            guard.snapshot.clone(),
            is_fresh,
            guard.checked_at_ms,
            guard.error.clone(),
        )
    };
    let snap = snap.unwrap_or_default();
    Ok(OpenrouterStatus {
        connected: true,
        key_label: snap.key_label,
        key_limit_micro_usd: snap.key_limit_micro_usd,
        key_limit_remaining_micro_usd: snap.key_limit_remaining_micro_usd,
        key_usage_micro_usd: snap.key_usage_micro_usd,
        key_usage_daily_micro_usd: snap.key_usage_daily_micro_usd,
        credits_total_micro_usd: snap.credits_total_micro_usd,
        credits_usage_micro_usd: snap.credits_usage_micro_usd,
        credits_remaining_micro_usd: snap.credits_remaining_micro_usd,
        fresh,
        checked_at_ms,
        credits_error,
        overflow_left_micro_usd: meter::left(home),
        harness: cfg.harness,
        overflow_cap: cfg.overflow_cap,
        hermes_installed,
    })
}

/// Dispatches an authorized `ProviderReq` (owner window or local Unix socket).
pub fn handle_request(home: &Path, req: ProviderReq) -> WireResponse<ProviderReply> {
    match req {
        ProviderReq::ProviderOpenrouterStatus { refresh } => Ok(ProviderReply::OpenrouterStatus {
            status: status(home, refresh)?,
        }),
        ProviderReq::ProviderOpenrouterConnect { limit_micro_usd } => {
            if let Some(limit) = limit_micro_usd
                && limit > MAX_CAP_MICRO_USD
            {
                return Err("OpenRouter overflow cap exceeds limit".into());
            }
            let (attempt_id, auth_url) = pkce::start_pkce(home, limit_micro_usd)?;
            Ok(ProviderReply::OpenrouterConnect {
                attempt_id,
                auth_url,
            })
        }
        ProviderReq::ProviderOpenrouterConnectState { attempt_id } => {
            let snap = pkce::pkce_state(home, &attempt_id)?;
            Ok(ProviderReply::OpenrouterConnectState {
                attempt_id,
                phase: snap.phase,
                error: snap.error,
            })
        }
        ProviderReq::ProviderOpenrouterConnectCancel { attempt_id } => {
            let snap = pkce::cancel_pkce(home, &attempt_id)?;
            Ok(ProviderReply::OpenrouterConnectState {
                attempt_id,
                phase: snap.phase,
                error: snap.error,
            })
        }
        ProviderReq::ProviderOpenrouterDisconnect => {
            delete_key_bytes(home);
            bump_generation(home);
            Ok(ProviderReply::OpenrouterStatus {
                status: status(home, false)?,
            })
        }
        ProviderReq::ProviderOpenrouterConfigure {
            harness,
            overflow_cap,
        } => {
            let mut cfg = load_config(home);
            if let Some(h) = harness {
                if h == OpenrouterHarness::Hermes && resolve_hermes_binary(home).is_none() {
                    return Err("Hermes is not installed; install Hermes or pick Claude Code or Codex for OpenRouter".into());
                }
                cfg.harness = h;
            }
            if let Some(c) = overflow_cap {
                cfg.overflow_cap = validate_overflow_cap(c)?;
            }
            save_config(home, &cfg)?;
            Ok(ProviderReply::OpenrouterStatus {
                status: status(home, false)?,
            })
        }
        ProviderReq::ProviderOpenrouterKey => Ok(ProviderReply::OpenrouterKey {
            key: read_key_for_helper(home)?,
        }),
    }
}

/// Test helper verifying PKCE callback state validation, duplicate rejection, and zero key leakage.
#[cfg(test)]
pub fn verify_pkce_callback_for_test(
    expected_state: &str,
    received_state: Option<&str>,
    code: Option<&str>,
    already_consumed: bool,
    secret_key: &str,
) -> PkceCallbackOutcome {
    let _guarded = SecretBytes::new(secret_key.as_bytes().to_vec());
    pkce::evaluate_callback(expected_state, received_state, code, None, already_consumed)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use tests::test_balance;
