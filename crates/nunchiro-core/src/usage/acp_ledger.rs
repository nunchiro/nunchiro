//! Local append-only ACP turn usage ledger (`<home>/usage/acp.jsonl`, mode 0600, symlink-refused, bounded rotation).
//! Records verified per-turn token usage from ACP `session/prompt` responses only — never live `usage_update` context
//! occupancy. ADR #0001 strict: zero OAuth token reads, zero outbound network calls.
use super::{Budget, Event, MAX_LINE, MAX_NAME, MAX_PATH, next_line, open_regular};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{BufReader, Read, Write},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
    },
    path::Path,
    sync::Mutex,
};

const LEDGER_DIR: &str = "usage";
const LEDGER_FILE: &str = "acp.jsonl";
const LEDGER_PREV: &str = "acp.jsonl.1";
const LEDGER_LOCK_FILE: &str = "acp.jsonl.lock";
/// Rotate `acp.jsonl` -> `acp.jsonl.1` once it reaches 4 MiB (<= 8 MiB total on disk).
const LEDGER_MAX_BYTES: u64 = 4 << 20;
/// Upper bound on any single agent-reported token counter (1e12) to prevent overflow/DoS.
const MAX_TURN_TOKENS: u64 = 1_000_000_000_000;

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
    /// Last persisted cumulative `[input, output, cache_read, cache_write, thinking]` watermark for this session,
    /// so a resumed/reconnected ACP process never double-counts prior cumulative totals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cum: Option<[u64; 5]>,
}

/// Tracks cumulative token totals reported on `session/prompt` results for one live ACP session,
/// emitting only verified monotonic deltas (a drop on compaction or reset adds zero tokens).
#[derive(Debug, Default)]
pub(crate) struct CumulativeTracker {
    last: Option<[u64; 5]>,
    hydrated_session: Option<String>,
}

fn tokens_within_bounds(vals: &[u64]) -> bool {
    vals.iter().all(|&v| v <= MAX_TURN_TOKENS)
}

impl CumulativeTracker {
    /// Hydrates the cumulative baseline for `(provider, session)` once from existing ledger files
    /// so resuming or reopening a seat only records deltas above the previously persisted total.
    pub(crate) fn hydrate_from_ledger(&mut self, home: &Path, provider: &str, session: &str) {
        if self.hydrated_session.as_deref() == Some(session) {
            return;
        }
        self.hydrated_session = Some(session.to_string());
        if self.last.is_some() {
            return;
        }
        let dir = home.join(LEDGER_DIR);
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
            return;
        }
        let mut last_cum: Option<[u64; 5]> = None;
        let mut buf = Vec::with_capacity(MAX_LINE.min(64 << 10));
        for name in [LEDGER_PREV, LEDGER_FILE] {
            let Some((file, meta)) = open_regular(&dir.join(name)) else {
                continue;
            };
            let len = meta.len().min(LEDGER_MAX_BYTES * 2);
            let mut reader = BufReader::with_capacity(64 << 10, file.take(len));
            while let Ok(true) = next_line(&mut reader, &mut buf) {
                let Ok(line) = std::str::from_utf8(&buf) else {
                    continue;
                };
                let Ok(rec) = serde_json::from_str::<AcpTurnRecord>(line) else {
                    continue;
                };
                if rec.provider != provider || rec.session.as_deref() != Some(session) {
                    continue;
                }
                if let Some(c) = rec.cum.filter(|c| tokens_within_bounds(c)) {
                    last_cum = Some(c);
                }
            }
        }
        self.last = last_cum;
    }

    pub(crate) fn delta(&mut self, u: &PromptUsage) -> Option<PromptUsage> {
        let cur = [u.input, u.output, u.cache_read, u.cache_write, u.thinking];
        if !tokens_within_bounds(&cur) {
            return None;
        }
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
        if diff.iter().copied().fold(0u64, u64::saturating_add) == 0 {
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
    if !tokens_within_bounds(&[raw_input, raw_output, cache_read, cache_write, thinking])
        || total.is_some_and(|t| t > MAX_TURN_TOKENS)
    {
        return None;
    }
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
    let (resolved, cum) = if usage.cumulative {
        if let Some(sid) = meta.session {
            tracker.hydrate_from_ledger(home, meta.provider, sid);
        }
        let cur = [
            usage.input,
            usage.output,
            usage.cache_read,
            usage.cache_write,
            usage.thinking,
        ];
        let Some(delta) = tracker.delta(&usage) else {
            return;
        };
        (delta, Some(cur))
    } else {
        (usage, None)
    };
    let model = resolved.model.as_deref().or(meta.fallback_model);
    append_turn(
        home,
        meta.provider,
        model,
        meta.project,
        meta.session,
        &resolved,
        cum,
        now,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append_turn(
    home: &Path,
    provider: &str,
    model: Option<&str>,
    project: Option<&Path>,
    session: Option<&str>,
    usage: &PromptUsage,
    cum: Option<[u64; 5]>,
    now: i64,
) {
    if provider.is_empty() || provider.len() > MAX_NAME || now <= 0 {
        return;
    }
    if !tokens_within_bounds(&[
        usage.input,
        usage.output,
        usage.cache_read,
        usage.cache_write,
        usage.thinking,
    ]) {
        return;
    }
    let parts = [
        usage.input,
        usage.output.saturating_add(usage.thinking),
        usage.cache_write,
        usage.cache_read,
    ];
    if parts.iter().copied().fold(0u64, u64::saturating_add) == 0 {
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
        cum: cum.filter(|c| tokens_within_bounds(c)),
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
    // Cross-process advisory lock so two cores sharing `home` cannot clobber rotation.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(LEDGER_LOCK_FILE))
        .ok()?;
    let lock_meta = lock.metadata().ok()?;
    if !lock_meta.is_file() || lock_meta.nlink() != 1 {
        return None;
    }
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return None;
    }
    let path = dir.join(LEDGER_FILE);
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if !meta.file_type().is_file() || meta.nlink() != 1 {
            return None;
        }
        if meta.len() >= LEDGER_MAX_BYTES {
            let prev = dir.join(LEDGER_PREV);
            if fs::symlink_metadata(&prev).is_ok_and(|m| !m.file_type().is_file() || m.nlink() != 1)
            {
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
    if !meta.is_file() || meta.nlink() != 1 {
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
    let mtime_oldest = oldest - super::DAY;
    let mut buf = Vec::with_capacity(MAX_LINE.min(64 << 10));
    for name in [LEDGER_FILE, LEDGER_PREV] {
        let path = dir.join(name);
        let Some((file, meta)) = open_regular(&path) else {
            continue;
        };
        let fresh = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
            .is_none_or(|t| t.as_secs() as i64 >= mtime_oldest);
        if !fresh {
            continue;
        }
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
            if !tokens_within_bounds(&[
                rec.input,
                rec.output,
                rec.cache_read,
                rec.cache_write,
                rec.thinking,
            ]) {
                continue;
            }
            let parts = [
                rec.input,
                rec.output.saturating_add(rec.thinking),
                rec.cache_write,
                rec.cache_read,
            ];
            let tokens: u64 = parts.iter().copied().fold(0u64, u64::saturating_add);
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
