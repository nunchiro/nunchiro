//! Local append-only ACP turn usage ledger (`<home>/usage/acp.jsonl`, mode 0600, symlink-refused, bounded rotation).
//! Records verified per-turn token usage from ACP `session/prompt` responses only — never live `usage_update` context
//! occupancy. ADR #0001 strict: zero OAuth token reads, zero outbound network calls.
use super::{Budget, Event, MAX_LINE, MAX_NAME, MAX_PATH, next_line, open_regular, price_of};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{BufReader, Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::Mutex,
};

const LEDGER_DIR: &str = "usage";
const LEDGER_FILE: &str = "acp.jsonl";
const LEDGER_PREV: &str = "acp.jsonl.1";
/// Rotate `acp.jsonl` -> `acp.jsonl.1` once it reaches 4 MiB (<= 8 MiB total on disk).
const LEDGER_MAX_BYTES: u64 = 4 << 20;

static LEDGER_LOCK: Mutex<()> = Mutex::new(());

/// Verified per-turn (or cumulative) ACP token usage parsed from a `session/prompt` response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PromptUsage {
    pub model: Option<String>,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub thinking: u64,
    pub cumulative: bool,
}

/// One JSONL row persisted in `<home>/usage/acp.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpTurnRecord {
    pub ts: i64,
    pub provider: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    #[serde(default)]
    pub thinking: u64,
    #[serde(default)]
    pub cost_micro: u64,
}

/// Tracks cumulative token totals reported on `session/prompt` results for one live ACP session,
/// emitting only verified monotonic deltas (a drop on compaction or reset adds zero tokens).
#[derive(Debug, Default)]
pub(crate) struct CumulativeTracker {
    last: Option<[u64; 5]>,
}

impl CumulativeTracker {
    pub(crate) fn delta(&mut self, u: &PromptUsage) -> Option<PromptUsage> {
        let cur = [u.input, u.output, u.cache_read, u.cache_write, u.thinking];
        let prev = self.last.replace(cur);
        let diff = match prev {
            None => cur,
            Some(p) => {
                if cur.iter().zip(p).any(|(c, prev)| *c < prev) {
                    return None;
                }
                [
                    cur[0] - p[0],
                    cur[1] - p[1],
                    cur[2] - p[2],
                    cur[3] - p[3],
                    cur[4] - p[4],
                ]
            }
        };
        if diff.iter().sum::<u64>() == 0 {
            return None;
        }
        Some(PromptUsage {
            model: u.model.clone(),
            input: diff[0],
            output: diff[1],
            cache_read: diff[2],
            cache_write: diff[3],
            thinking: diff[4],
            cumulative: false,
        })
    }
}

fn first_u64(obj: &Value, keys: &[&str]) -> Option<u64> {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_u64))
}

fn short_str(v: Option<&Value>, max: usize) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= max)
        .map(String::from)
}

const INPUT_KEYS: &[&str] = &[
    "inputTokens",
    "input_tokens",
    "promptTokens",
    "prompt_tokens",
    "promptTokenCount",
];
const OUTPUT_KEYS: &[&str] = &[
    "outputTokens",
    "output_tokens",
    "completionTokens",
    "completion_tokens",
    "candidatesTokenCount",
];
const CACHE_READ_KEYS: &[&str] = &[
    "cachedReadTokens",
    "cached_read_tokens",
    "cacheReadInputTokens",
    "cache_read_input_tokens",
    "cachedInputTokens",
    "cached_input_tokens",
    "cachedContentTokenCount",
];
const CACHE_WRITE_KEYS: &[&str] = &[
    "cachedWriteTokens",
    "cached_write_tokens",
    "cacheCreationInputTokens",
    "cache_creation_input_tokens",
];
const THINKING_KEYS: &[&str] = &[
    "thoughtTokens",
    "thought_tokens",
    "thoughtsTokenCount",
    "reasoningTokens",
    "reasoning_tokens",
    "reasoningOutputTokens",
    "reasoning_output_tokens",
];
const TOTAL_KEYS: &[&str] = &["totalTokens", "total_tokens", "totalTokenCount"];

fn parse_usage_obj(obj: &Value, root: &Value, cumulative: bool) -> Option<PromptUsage> {
    if !obj.is_object() {
        return None;
    }
    let raw_input = first_u64(obj, INPUT_KEYS).unwrap_or(0);
    let raw_output = first_u64(obj, OUTPUT_KEYS).unwrap_or(0);
    let cache_read = first_u64(obj, CACHE_READ_KEYS).unwrap_or(0);
    let cache_write = first_u64(obj, CACHE_WRITE_KEYS).unwrap_or(0);
    let thinking = first_u64(obj, THINKING_KEYS).unwrap_or(0);
    let total = first_u64(obj, TOTAL_KEYS);
    let gemini_shape = obj.get("promptTokenCount").is_some();
    let input = if cache_read > 0
        && cache_read <= raw_input
        && (gemini_shape
            || total.is_some_and(|t| {
                t == raw_input.saturating_add(raw_output)
                    || t == raw_input
                        .saturating_add(raw_output)
                        .saturating_add(thinking)
            })) {
        raw_input - cache_read
    } else {
        raw_input
    };
    let output = if thinking > 0
        && thinking <= raw_output
        && total.is_some_and(|t| {
            t == input
                .saturating_add(raw_output)
                .saturating_add(cache_read)
                .saturating_add(cache_write)
        }) {
        raw_output - thinking
    } else {
        raw_output
    };
    let is_cumulative = cumulative || obj["cumulative"].as_bool().unwrap_or(false);
    let sum = input
        .saturating_add(output)
        .saturating_add(cache_read)
        .saturating_add(cache_write)
        .saturating_add(thinking);
    if sum == 0 && !is_cumulative {
        return None;
    }
    let model =
        short_str(obj.get("model"), MAX_NAME).or_else(|| short_str(root.get("model"), MAX_NAME));
    Some(PromptUsage {
        model,
        input,
        output,
        cache_read,
        cache_write,
        thinking,
        cumulative: is_cumulative,
    })
}

/// Extracts verified token usage from an ACP `session/prompt` JSON-RPC `result` object.
pub(crate) fn extract_prompt_usage(result: &Value) -> Option<PromptUsage> {
    if !result.is_object() {
        return None;
    }
    let meta = result.get("_meta");
    for candidate in [
        result.get("usage"),
        result.get("tokenUsage"),
        result.get("usageMetadata"),
        meta.and_then(|m| m.get("usage")),
        meta.and_then(|m| m.get("tokenUsage")),
    ] {
        if let Some(u) = candidate.and_then(|c| parse_usage_obj(c, result, false)) {
            return Some(u);
        }
    }
    for candidate in [
        result.get("totalTokenUsage"),
        result.get("total_token_usage"),
        result.get("totalUsage"),
        meta.and_then(|m| m.get("totalTokenUsage")),
    ] {
        if let Some(u) = candidate.and_then(|c| parse_usage_obj(c, result, true)) {
            return Some(u);
        }
    }
    None
}

pub(crate) struct TurnMeta<'a> {
    pub provider: &'a str,
    pub fallback_model: Option<&'a str>,
    pub project: Option<&'a Path>,
    pub session: Option<&'a str>,
}

/// Records one verified ACP turn into `<home>/usage/acp.jsonl` (0600, symlink-refused, rotated at 4 MiB).
pub(crate) fn record_turn(
    home: &Path,
    meta: TurnMeta<'_>,
    tracker: &mut CumulativeTracker,
    usage: Option<PromptUsage>,
    now: i64,
) {
    let Some(usage) = usage else { return };
    let resolved = if usage.cumulative {
        let Some(delta) = tracker.delta(&usage) else {
            return;
        };
        delta
    } else {
        usage
    };
    let model = resolved.model.as_deref().or(meta.fallback_model);
    append_turn(
        home,
        meta.provider,
        model,
        meta.project,
        meta.session,
        &resolved,
        now,
    );
}

pub(crate) fn append_turn(
    home: &Path,
    provider: &str,
    model: Option<&str>,
    project: Option<&Path>,
    session: Option<&str>,
    usage: &PromptUsage,
    now: i64,
) {
    if provider.is_empty() || provider.len() > MAX_NAME || now <= 0 {
        return;
    }
    let parts = [
        usage.input,
        usage.output.saturating_add(usage.thinking),
        usage.cache_write,
        usage.cache_read,
    ];
    if parts.iter().sum::<u64>() == 0 {
        return;
    }
    let model = model
        .filter(|m| !m.is_empty() && m.len() <= MAX_NAME)
        .map(String::from);
    let project = project
        .and_then(|p| p.to_str())
        .filter(|p| !p.is_empty() && p.len() <= MAX_PATH)
        .map(String::from);
    let session = session
        .filter(|s| !s.is_empty() && s.len() <= MAX_NAME)
        .map(String::from);
    let cost_micro = model
        .as_deref()
        .and_then(price_of)
        .map_or(0, |p| parts.iter().zip(p).map(|(n, r)| n * r / 1000).sum());
    let rec = AcpTurnRecord {
        ts: now,
        provider: provider.to_string(),
        model,
        project,
        session,
        input: usage.input,
        output: usage.output,
        cache_read: usage.cache_read,
        cache_write: usage.cache_write,
        thinking: usage.thinking,
        cost_micro,
    };
    let Ok(mut line) = serde_json::to_vec(&rec) else {
        return;
    };
    line.push(b'\n');
    let _ = write_line(home, &line);
}

fn write_line(home: &Path, line: &[u8]) -> Option<()> {
    let dir = home.join(LEDGER_DIR);
    crate::store::private_dir(&dir).ok()?;
    let _guard = LEDGER_LOCK.lock().ok()?;
    let path = dir.join(LEDGER_FILE);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_file() {
            return None;
        }
        if meta.len() >= LEDGER_MAX_BYTES {
            let prev = dir.join(LEDGER_PREV);
            if fs::symlink_metadata(&prev).is_ok_and(|m| !m.file_type().is_file()) {
                return None;
            }
            let _ = fs::rename(&path, &prev);
        }
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    file.write_all(line).ok()
}

/// Scans `<home>/usage/acp.jsonl.1` and `<home>/usage/acp.jsonl` within `budget` and `horizon`,
/// handing each valid `(provider, Event)` to `each`.
pub(crate) fn scan_ledger(
    home: &Path,
    now: i64,
    horizon: i64,
    budget: &mut Budget,
    each: &mut dyn FnMut(&str, &Event) -> bool,
) {
    let dir = home.join(LEDGER_DIR);
    if !fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
        return;
    }
    let oldest = now - horizon;
    let mut buf = Vec::with_capacity(MAX_LINE.min(64 << 10));
    for name in [LEDGER_PREV, LEDGER_FILE] {
        let path = dir.join(name);
        let Some((file, meta)) = open_regular(&path) else {
            continue;
        };
        let len = meta.len().min(LEDGER_MAX_BYTES * 2);
        if budget.files == 0 || budget.bytes < len {
            budget.partial = true;
            break;
        }
        budget.files -= 1;
        budget.bytes -= len;
        let mut reader = BufReader::with_capacity(64 << 10, file.take(len));
        while let Ok(true) = next_line(&mut reader, &mut buf) {
            let Ok(line) = std::str::from_utf8(&buf) else {
                continue;
            };
            let Ok(rec) = serde_json::from_str::<AcpTurnRecord>(line) else {
                continue;
            };
            if rec.ts <= 0
                || rec.ts < oldest
                || rec.provider.is_empty()
                || rec.provider.len() > MAX_NAME
            {
                continue;
            }
            let parts = [
                rec.input,
                rec.output.saturating_add(rec.thinking),
                rec.cache_write,
                rec.cache_read,
            ];
            let tokens: u64 = parts.iter().sum();
            if tokens == 0 {
                continue;
            }
            let event = Event {
                at: rec.ts,
                tokens,
                parts,
                model: rec.model.filter(|m| !m.is_empty() && m.len() <= MAX_NAME),
                cwd: rec.project.filter(|p| !p.is_empty() && p.len() <= MAX_PATH),
                session: rec.session.filter(|s| !s.is_empty() && s.len() <= MAX_NAME),
            };
            if !each(&rec.provider, &event) {
                budget.partial = true;
                return;
            }
        }
    }
}
