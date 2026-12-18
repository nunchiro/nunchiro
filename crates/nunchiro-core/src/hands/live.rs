//! Ephemeral memory-only single-window live frames and synthetic bot cursor telemetry.
//!
//! Stores at most 1 latest validated live frame (JPEG/PNG <= 320 KiB, <= 10s staleness TTL)
//! and 1 latest clamped synthetic bot cursor per active `bundle_id` strictly in memory —
//! ZERO disk persistence, ZERO agent visibility, immediate clear on Kill-Switch / lease end.
use super::witness::ElementRing;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum decoded byte length of one live stream frame (320 KiB).
pub const LIVE_FRAME_MAX_BYTES: usize = 320 * 1024;
/// Maximum staleness age of a cached live frame before it is omitted (10 seconds).
pub const LIVE_FRAME_STALE_TTL_MS: u64 = 10_000;
/// Idle watchdog TTL: auto-stop stream if the owner window stops polling live frames (> 15s).
pub const LIVE_POLL_WATCHDOG_MS: u64 = 15_000;
/// Maximum lifetime of a synthetic cursor indicator after the last verb update (30 seconds).
pub const CURSOR_STALE_TTL_MS: u64 = 30_000;
const FPS_WINDOW_MS: u64 = 3_000;
const MAX_FPS_SAMPLES: usize = 16;

/// Design Book accent token names used for synthetic bot cursors (zero hex literals).
pub const ACCENT_TOKENS: &[&str] = &[
    "--light-run",
    "--nav-tone-purple",
    "--nav-tone-teal",
    "--nav-tone-indigo",
    "--nav-tone-green",
    "--nav-tone-pink",
];

/// Latest synthetic bot cursor position and metadata for an active leased bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotCursor {
    pub bundle_id: String,
    pub x: f64,
    pub y: f64,
    pub window_w: f64,
    pub window_h: f64,
    pub label: String,
    pub verb: String,
    pub accent_token: String,
    pub active: bool,
    pub seq: u64,
    pub ts_ms: u64,
}

/// Validated live frame push payload from the verified helper.
#[derive(Debug, Clone)]
pub struct LiveFramePushInput {
    pub bundle_id: String,
    pub window_title: String,
    pub content_type: String,
    pub frame_b64: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
    pub stopped: bool,
}

/// Read-only snapshot returned inline for `HandsReq::LiveFrame`.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveFrameSnapshot {
    pub active: bool,
    pub bundle_id: Option<String>,
    pub window_title: Option<String>,
    pub content_type: Option<String>,
    pub frame_b64: Option<String>,
    pub sha256: Option<String>,
    pub width: u32,
    pub height: u32,
    pub seq: u64,
    pub ts_ms: u64,
    pub fps: f64,
    pub cursor: Option<BotCursor>,
}

impl Default for LiveFrameSnapshot {
    fn default() -> Self {
        Self {
            active: false,
            bundle_id: None,
            window_title: None,
            content_type: None,
            frame_b64: None,
            sha256: None,
            width: 0,
            height: 0,
            seq: 0,
            ts_ms: 0,
            fps: 0.0,
            cursor: None,
        }
    }
}

#[derive(Debug, Clone)]
struct LiveFrameEntry {
    window_title: String,
    content_type: String,
    frame_b64: String,
    sha256: String,
    width: u32,
    height: u32,
    seq: u64,
    ts_ms: u64,
}

#[derive(Debug, Clone)]
struct StreamEntry {
    stream_gen: u64,
    bundle_id: String,
    window_title: String,
    last_owner_poll_ms: u64,
    frame: Option<LiveFrameEntry>,
    recent_frame_ts: VecDeque<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamMetaUpdate {
    Updated,
    SupersededSameBundle,
    Inactive,
}

#[derive(Default)]
struct LiveState {
    next_stream_gen: u64,
    streams: HashMap<String, StreamEntry>,
    cursors: HashMap<String, BotCursor>,
    cursor_seq: u64,
}

/// Per-home memory-only store for live single-window frames and synthetic bot cursors.
#[derive(Default)]
pub struct LiveStore {
    state: Mutex<LiveState>,
}

/// Returns the isolated per-home memory-only `LiveStore`.
pub fn for_home(home: &Path) -> Arc<LiveStore> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<LiveStore>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_default().clone()
}

fn bundle_key(bundle_id: &str) -> String {
    bundle_id.trim().to_ascii_lowercase()
}

fn is_valid_sha(sha: &str) -> bool {
    sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

fn magic_matches(content_type: &str, bytes: &[u8]) -> bool {
    match content_type {
        "image/png" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => {
            bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
        }
        _ => false,
    }
}

fn accent_for_caller(caller_key: &str) -> String {
    let digest = Sha256::digest(caller_key.as_bytes());
    let idx = (digest[0] as usize) % ACCENT_TOKENS.len();
    ACCENT_TOKENS[idx].to_string()
}

fn compute_fps(samples: &VecDeque<u64>, now_ms: u64) -> f64 {
    let recent = samples
        .iter()
        .filter(|&&t| now_ms.saturating_sub(t) <= FPS_WINDOW_MS)
        .count();
    if recent == 0 {
        return 0.0;
    }
    let window_sec = (FPS_WINDOW_MS as f64) / 1000.0;
    (((recent as f64) / window_sec) * 10.0).round() / 10.0
}

fn clamp_cursor_coords(
    x: f64,
    y: f64,
    window_w: f64,
    window_h: f64,
) -> Option<(f64, f64, f64, f64)> {
    if !x.is_finite() || !y.is_finite() || !window_w.is_finite() || !window_h.is_finite() {
        return None;
    }
    if window_w <= 0.0 || window_h <= 0.0 {
        return None;
    }
    let cx = ((x.clamp(0.0, window_w)) * 100.0).round() / 100.0;
    let cy = ((y.clamp(0.0, window_h)) * 100.0).round() / 100.0;
    let ww = (window_w * 100.0).round() / 100.0;
    let wh = (window_h * 100.0).round() / 100.0;
    Some((cx, cy, ww, wh))
}

const MAX_FRAME_DIMENSION: u32 = 4096;
const MAX_WINDOW_TITLE_CHARS: usize = 256;

fn sanitize_text(raw: &str, max_chars: usize) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
        .take(max_chars)
        .collect()
}

fn sanitize_label(raw: &str) -> String {
    let cleaned = sanitize_text(raw, 48);
    if cleaned.is_empty() {
        "Hands".to_string()
    } else {
        cleaned
    }
}

fn sanitize_window_title(raw: &str) -> String {
    sanitize_text(raw, MAX_WINDOW_TITLE_CHARS)
}

fn reap_watchdog_expired(st: &mut LiveState, now_ms: u64) -> Vec<String> {
    let mut expired = Vec::new();
    st.streams.retain(|_, entry| {
        let alive = now_ms.saturating_sub(entry.last_owner_poll_ms) <= LIVE_POLL_WATCHDOG_MS;
        if !alive {
            expired.push(entry.bundle_id.clone());
        }
        alive
    });
    expired
}

impl LiveStore {
    /// Marks a single-window live stream active for `bundle_id` (evicting any prior bundle stream
    /// so at most one single-window live stream runs per home at a time) and returns its monotonic
    /// stream generation ID.
    pub fn start_stream(&self, bundle_id: &str, window_title: &str, now_ms: u64) -> u64 {
        let key = bundle_key(bundle_id);
        if key.is_empty() {
            return 0;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.next_stream_gen = st.next_stream_gen.saturating_add(1);
        let stream_gen = st.next_stream_gen;
        st.streams.clear();
        st.streams.insert(
            key,
            StreamEntry {
                stream_gen,
                bundle_id: bundle_id.trim().to_string(),
                window_title: sanitize_window_title(window_title),
                last_owner_poll_ms: now_ms,
                frame: None,
                recent_frame_ts: VecDeque::with_capacity(MAX_FPS_SAMPLES),
            },
        );
        stream_gen
    }

    /// Returns the active stream generation ID for `bundle_id`, if any.
    pub fn stream_gen(&self, bundle_id: &str) -> Option<u64> {
        let key = bundle_key(bundle_id);
        if key.is_empty() {
            return None;
        }
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.streams.get(&key).map(|e| e.stream_gen)
    }

    /// Stops the live stream for `bundle_id` ONLY if its current generation matches `stream_gen`.
    /// Returns `true` if the matching generation was removed.
    pub fn stop_stream_if_gen(&self, bundle_id: &str, stream_gen: u64) -> bool {
        let key = bundle_key(bundle_id);
        if key.is_empty() || stream_gen == 0 {
            return false;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st
            .streams
            .get(&key)
            .is_some_and(|e| e.stream_gen == stream_gen)
        {
            st.streams.remove(&key);
            true
        } else {
            false
        }
    }

    fn update_stream_meta_if_gen(
        &self,
        bundle_id: &str,
        stream_gen: u64,
        window_title: &str,
        now_ms: u64,
    ) -> StreamMetaUpdate {
        let key = bundle_key(bundle_id);
        if key.is_empty() || stream_gen == 0 {
            return StreamMetaUpdate::Inactive;
        }
        let clean_title = sanitize_window_title(window_title);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match st.streams.get_mut(&key) {
            Some(entry) if entry.stream_gen == stream_gen => {
                if !clean_title.is_empty() {
                    entry.window_title = clean_title;
                }
                entry.last_owner_poll_ms = entry.last_owner_poll_ms.max(now_ms);
                StreamMetaUpdate::Updated
            }
            Some(_) => StreamMetaUpdate::SupersededSameBundle,
            None => StreamMetaUpdate::Inactive,
        }
    }

    /// Stops and clears the live stream + latest frame for `bundle_id` (or all streams when `None`).
    pub fn stop_stream(&self, bundle_id: Option<&str>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match bundle_id.map(bundle_key).filter(|k| !k.is_empty()) {
            Some(key) => {
                st.streams.remove(&key);
            }
            None => {
                st.streams.clear();
            }
        }
    }

    /// Validates image magic, decoded size <= 320 KiB, 64-hex SHA-256, active stream ownership,
    /// and owner-poll watchdog TTL before storing the single latest frame in memory.
    /// Returns `Ok(())` on store, or `Err(reason)` when rejected (helper must stop immediately).
    pub fn push_frame(&self, input: LiveFramePushInput, now_ms: u64) -> Result<(), String> {
        let key = bundle_key(&input.bundle_id);
        if key.is_empty() {
            return Err("live frame missing bundle_id".into());
        }
        let content_type = input.content_type.trim();
        if !matches!(content_type, "image/jpeg" | "image/png") {
            return Err("live frame content_type must be image/jpeg or image/png".into());
        }
        if input.width == 0
            || input.height == 0
            || input.width > MAX_FRAME_DIMENSION
            || input.height > MAX_FRAME_DIMENSION
        {
            return Err("live frame dimensions out of bounds (1..=4096)".into());
        }
        let claimed = input.sha256.trim();
        if !is_valid_sha(claimed) {
            return Err("live frame missing valid 64-hex sha256".into());
        }
        let decoded = crate::images::decode(input.frame_b64.trim())
            .map_err(|_| "live frame failed base64 decoding".to_string())?;
        if decoded.is_empty()
            || decoded.len() > LIVE_FRAME_MAX_BYTES
            || !magic_matches(content_type, &decoded)
        {
            return Err("live frame payload failed magic or 320 KiB size validation".into());
        }
        let actual_sha: String = Sha256::digest(&decoded)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !claimed.eq_ignore_ascii_case(&actual_sha) {
            return Err("live frame sha256 mismatch".into());
        }
        let clean_b64 = crate::images::encode(&decoded);
        let clean_title = sanitize_window_title(&input.window_title);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let expired = reap_watchdog_expired(&mut st, now_ms);
        if expired
            .iter()
            .any(|b| b.eq_ignore_ascii_case(input.bundle_id.trim()))
        {
            return Err("live stream idle watchdog expired; stop stream".into());
        }
        let Some(entry) = st.streams.get_mut(&key) else {
            return Err("live stream is not active for this bundle".into());
        };
        if !clean_title.is_empty() {
            entry.window_title = clean_title;
        }
        entry.frame = Some(LiveFrameEntry {
            window_title: entry.window_title.clone(),
            content_type: content_type.to_string(),
            frame_b64: clean_b64,
            sha256: actual_sha,
            width: input.width,
            height: input.height,
            seq: input.seq,
            ts_ms: now_ms,
        });
        entry.recent_frame_ts.push_back(now_ms);
        while entry.recent_frame_ts.len() > MAX_FPS_SAMPLES {
            entry.recent_frame_ts.pop_front();
        }
        Ok(())
    }

    /// Reads the latest non-stale live frame and synthetic bot cursor inline from memory,
    /// refreshing the owner poll watchdog timestamp for active streams.
    pub fn read_frame(
        &self,
        bundle_id: Option<&str>,
        now_ms: u64,
    ) -> (LiveFrameSnapshot, Vec<String>) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let expired = reap_watchdog_expired(&mut st, now_ms);
        let requested_key = bundle_id.map(bundle_key).filter(|k| !k.is_empty());
        let target_key = requested_key
            .clone()
            .or_else(|| st.streams.keys().next().cloned());

        let Some(key) = target_key else {
            return (LiveFrameSnapshot::default(), expired);
        };

        let cursor = st.cursors.get(&key).and_then(|c| {
            if now_ms.saturating_sub(c.ts_ms) <= CURSOR_STALE_TTL_MS {
                Some(c.clone())
            } else {
                None
            }
        });

        let Some(entry) = st.streams.get_mut(&key) else {
            return (LiveFrameSnapshot::default(), expired);
        };

        entry.last_owner_poll_ms = now_ms;
        let fps = compute_fps(&entry.recent_frame_ts, now_ms);
        let fresh_frame = entry
            .frame
            .as_ref()
            .filter(|f| now_ms.saturating_sub(f.ts_ms) <= LIVE_FRAME_STALE_TTL_MS)
            .cloned();
        if fresh_frame.is_none() {
            entry.frame = None;
        }
        let snap = match fresh_frame {
            Some(f) => LiveFrameSnapshot {
                active: true,
                bundle_id: Some(entry.bundle_id.clone()),
                window_title: Some(f.window_title),
                content_type: Some(f.content_type),
                frame_b64: Some(f.frame_b64),
                sha256: Some(f.sha256),
                width: f.width,
                height: f.height,
                seq: f.seq,
                ts_ms: f.ts_ms,
                fps,
                cursor,
            },
            None => LiveFrameSnapshot {
                active: true,
                bundle_id: Some(entry.bundle_id.clone()),
                window_title: Some(entry.window_title.clone()),
                fps,
                cursor,
                ..Default::default()
            },
        };
        (snap, expired)
    }

    /// Updates the synthetic bot cursor for `bundle_id` from a verified `ElementRing` center,
    /// clamping coordinates strictly within `[0, window_w] x [0, window_h]`.
    pub fn update_cursor_from_ring(
        &self,
        bundle_id: &str,
        ring: &ElementRing,
        label: &str,
        verb: &str,
        caller_key: &str,
        now_ms: u64,
    ) -> Option<BotCursor> {
        let cx = ring.x + ring.w / 2.0;
        let cy = ring.y + ring.h / 2.0;
        self.update_cursor_point(
            bundle_id,
            cx,
            cy,
            ring.window_w,
            ring.window_h,
            label,
            verb,
            caller_key,
            now_ms,
        )
    }

    /// Updates the synthetic bot cursor at `(x, y)` clamped strictly to `[0, window_w] x [0, window_h]`.
    #[allow(clippy::too_many_arguments)]
    pub fn update_cursor_point(
        &self,
        bundle_id: &str,
        x: f64,
        y: f64,
        window_w: f64,
        window_h: f64,
        label: &str,
        verb: &str,
        caller_key: &str,
        now_ms: u64,
    ) -> Option<BotCursor> {
        let key = bundle_key(bundle_id);
        if key.is_empty() {
            return None;
        }
        let (cx, cy, ww, wh) = clamp_cursor_coords(x, y, window_w, window_h)?;
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cursor_seq = st.cursor_seq.saturating_add(1);
        let cursor = BotCursor {
            bundle_id: bundle_id.trim().to_string(),
            x: cx,
            y: cy,
            window_w: ww,
            window_h: wh,
            label: sanitize_label(label),
            verb: sanitize_label(verb),
            accent_token: accent_for_caller(caller_key),
            active: true,
            seq: st.cursor_seq,
            ts_ms: now_ms,
        };
        st.cursors.insert(key, cursor.clone());
        Some(cursor)
    }

    /// Returns the latest non-stale cursor for `bundle_id`, if any.
    pub fn cursor(&self, bundle_id: &str, now_ms: u64) -> Option<BotCursor> {
        let key = bundle_key(bundle_id);
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.cursors.get(&key).and_then(|c| {
            if now_ms.saturating_sub(c.ts_ms) <= CURSOR_STALE_TTL_MS {
                Some(c.clone())
            } else {
                None
            }
        })
    }

    /// Immediately clears stream, frame, and cursor for `bundle_id`.
    /// Returns `true` if an active live stream was stopped for `bundle_id`.
    pub fn clear_bundle(&self, bundle_id: &str) -> bool {
        let key = bundle_key(bundle_id);
        if key.is_empty() {
            return false;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let had_stream = st.streams.remove(&key).is_some();
        st.cursors.remove(&key);
        had_stream
    }

    /// Immediately clears all live streams, frames, and cursors for this home.
    /// Returns `true` if any active live stream was stopped.
    pub fn clear_all(&self) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let had_stream = !st.streams.is_empty();
        st.streams.clear();
        st.cursors.clear();
        had_stream
    }

    /// Reaps any watchdog-expired streams and returns their bundle IDs so callers can notify the helper.
    pub fn reap_expired(&self, now_ms: u64) -> Vec<String> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        reap_watchdog_expired(&mut st, now_ms)
    }
}

const LIVE_START_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(test)]
std::thread_local! {
    static AFTER_LIVE_FRAME_STORE_HOOK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_after_live_frame_store_hook(hook: Box<dyn FnOnce()>) {
    AFTER_LIVE_FRAME_STORE_HOOK.with(|cell| cell.set(Some(hook)));
}

#[cfg(test)]
fn run_after_live_frame_store_hook() {
    if let Some(hook) = AFTER_LIVE_FRAME_STORE_HOOK.with(|cell| cell.take()) {
        hook();
    }
}

/// Owner-window-only: start a throttled single-window `SCStream` for an active leased app.
pub(crate) fn handle_live_stream_start(
    home: &Path,
    caller: &super::HandsCaller,
    bundle_id: String,
    window_id: Option<u32>,
) -> Result<super::HandsReply, String> {
    super::check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(super::HandsRefusalCode::PermissionDenied
            .format("hands_live_stream_start is only allowed from the owner window"));
    }
    super::lease::refresh_kill_switch_from_broker(home);
    let (permit, allow_browser) = super::verbs::mint_target_permit(home, &bundle_id)?;
    let verified_bundle = permit.bundle_id().to_string();
    let verified_team = permit.team_id().to_string();
    let electron = permit.electron();
    drop(permit);
    let now_ms = crate::queue::now_ms();
    let leases = super::lease::for_home(home);
    if !leases.is_kill_switch_ready() || !leases.has_any_lease_for_bundle(&verified_bundle, now_ms)
    {
        return Err(super::HandsRefusalCode::AppDenied
            .format("hands_live_stream_start requires an active Hands lease for this app"));
    }
    let broker = super::broker::for_home(home);
    let ticket = broker.app_ticket(&verified_bundle);
    super::signin::refuse_picture(home, &verified_bundle)?;
    if !broker.status().available {
        return Err(super::HandsRefusalCode::Handoff
            .format("pixel_witness_unavailable: Nunchiro Hands helper is offline"));
    }
    let mut payload = serde_json::json!({
        "expected_bundle_id": verified_bundle,
        "expected_team_id": verified_team,
        "electron": electron,
        "allow_browser": allow_browser,
    });
    if let Some(wid) = window_id {
        payload["window_id"] = serde_json::json!(wid);
    }
    let store = for_home(home);
    let stream_gen = store.start_stream(&verified_bundle, "", now_ms);
    let data = match broker.run_picture(
        "live_stream_start",
        &ticket,
        payload,
        &super::gate::Authority::AppView {
            bundle_id: verified_bundle.clone(),
        },
        LIVE_START_WAIT,
    ) {
        Ok(d) => d,
        Err(err) => {
            if store.stop_stream_if_gen(&verified_bundle, stream_gen) {
                broker.request_live_stream_stop(Some(&verified_bundle));
            }
            return Err(err);
        }
    };
    finish_live_stream_start(
        home,
        &store,
        &leases,
        &broker,
        &verified_bundle,
        stream_gen,
        &data,
    )
}

fn finish_live_stream_start(
    home: &Path,
    store: &LiveStore,
    leases: &super::lease::LeaseManager,
    broker: &super::broker::Broker,
    verified_bundle: &str,
    stream_gen: u64,
    data: &serde_json::Value,
) -> Result<super::HandsReply, String> {
    if data.get("handoff").and_then(serde_json::Value::as_bool) == Some(true) {
        if store.stop_stream_if_gen(verified_bundle, stream_gen) {
            broker.request_live_stream_stop(Some(verified_bundle));
        }
        let detail = data
            .get("detail")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("pixel_witness_unavailable");
        return Err(super::HandsRefusalCode::Handoff
            .format(&format!("pixel_witness_unavailable: {detail}")));
    }
    let raw_title = data
        .get("window_title")
        .or_else(|| data.get("window"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let window_title = sanitize_window_title(raw_title);
    let finish_ms = crate::queue::now_ms();
    if !leases.is_kill_switch_ready()
        || !leases.has_any_lease_for_bundle(verified_bundle, finish_ms)
    {
        if store.stop_stream_if_gen(verified_bundle, stream_gen) {
            broker.request_live_stream_stop(Some(verified_bundle));
        }
        return Err(super::HandsRefusalCode::AppDenied
            .format("Hands lease ended while starting live stream"));
    }
    // The owner can have begun to sign in while the helper started the stream: its own stop went out before this one ran.
    let fenced = super::signin::refuse_picture(home, verified_bundle).and_then(|()| {
        super::steer::check_read(home, verified_bundle).map_err(|held| {
            super::HandsRefusalCode::Handoff.format(&format!("{}: {}", held.reason, held.detail))
        })
    });
    if let Err(told) = fenced {
        store.clear_bundle(verified_bundle);
        broker.request_live_stream_stop(Some(verified_bundle));
        broker.request_witness_evict(verified_bundle);
        return Err(told);
    }
    match store.update_stream_meta_if_gen(verified_bundle, stream_gen, &window_title, finish_ms) {
        StreamMetaUpdate::Updated => Ok(super::HandsReply::LiveStreamStatus {
            active: true,
            bundle_id: Some(verified_bundle.to_string()),
            window_title: Some(window_title),
            fps: 0.0,
        }),
        StreamMetaUpdate::Inactive => {
            broker.request_live_stream_stop(Some(verified_bundle));
            Err(super::HandsRefusalCode::Handoff.format("live stream stopped while starting"))
        }
        StreamMetaUpdate::SupersededSameBundle => {
            Err(super::HandsRefusalCode::Handoff.format("live stream superseded by a newer start"))
        }
    }
}

/// Owner-window-only: immediately stop an active single-window `SCStream` and clear ephemeral
/// live frames (O(1) non-blocking inline control path, never queued behind helper jobs).
pub(crate) fn handle_live_stream_stop(
    home: &Path,
    caller: &super::HandsCaller,
    bundle_id: Option<String>,
) -> Result<super::HandsReply, String> {
    super::check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(super::HandsRefusalCode::PermissionDenied
            .format("hands_live_stream_stop is only allowed from the owner window"));
    }
    let trimmed = bundle_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    for_home(home).stop_stream(trimmed.as_deref());
    super::broker::for_home(home).request_live_stream_stop(trimmed.as_deref());
    Ok(super::HandsReply::LiveStreamStatus {
        active: false,
        bundle_id: None,
        window_title: None,
        fps: 0.0,
    })
}

/// Owner-window-only inline read: returns the latest in-memory live frame + synthetic bot cursor.
pub(crate) fn handle_live_frame(
    home: &Path,
    caller: &super::HandsCaller,
    bundle_id: Option<String>,
) -> Result<super::HandsReply, String> {
    super::check_owner_not_under_holder(caller)?;
    if !caller.owner_window {
        return Err(super::HandsRefusalCode::PermissionDenied
            .format("hands_live_frame is only allowed from the owner window"));
    }
    super::lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let store = for_home(home);
    let (mut snap, expired) = store.read_frame(bundle_id.as_deref(), now_ms);
    let broker = super::broker::for_home(home);
    for bid in expired {
        broker.request_live_stream_stop(Some(&bid));
    }
    if snap.active
        && let Some(ref bid) = snap.bundle_id
        && (!super::lease::for_home(home).has_any_lease_for_bundle(bid, now_ms)
            || super::taint::locked(home, bid))
    {
        store.clear_bundle(bid);
        broker.request_live_stream_stop(Some(bid));
        snap = LiveFrameSnapshot::default();
    }
    Ok(super::HandsReply::LiveFrame {
        active: snap.active,
        bundle_id: snap.bundle_id,
        window_title: snap.window_title,
        content_type: snap.content_type,
        frame_b64: snap.frame_b64,
        sha256: snap.sha256,
        width: snap.width,
        height: snap.height,
        seq: snap.seq,
        ts_ms: snap.ts_ms,
        fps: snap.fps,
        cursor: snap.cursor.and_then(|c| serde_json::to_value(c).ok()),
    })
}

/// Helper-only push: validates and stores 1 ephemeral in-memory frame for an active leased stream,
/// or flips the stream inactive immediately when `input.stopped` is `true`.
pub(crate) fn handle_live_frame_push(
    home: &Path,
    caller: &super::HandsCaller,
    input: LiveFramePushInput,
) -> Result<super::HandsReply, String> {
    super::check_verified_helper(caller)?;
    super::lease::refresh_kill_switch_from_broker(home);
    let now_ms = crate::queue::now_ms();
    let bundle_id = input.bundle_id.trim().to_string();
    let store = for_home(home);
    if input.stopped {
        store.stop_stream(Some(&bundle_id));
        return Ok(super::HandsReply::Ack);
    }
    let leases = super::lease::for_home(home);
    let broker = super::broker::for_home(home);
    if !leases.is_kill_switch_ready() || !leases.has_any_lease_for_bundle(&bundle_id, now_ms) {
        store.clear_bundle(&bundle_id);
        broker.request_live_stream_stop(Some(&bundle_id));
        return Err(super::HandsRefusalCode::AppDenied
            .format("live frame rejected: no active Hands lease for this bundle"));
    }
    let signed_in = || {
        super::signin::refuse_picture(home, &bundle_id).inspect_err(|_| {
            store.clear_bundle(&bundle_id);
            broker.request_live_stream_stop(Some(&bundle_id));
        })
    };
    signed_in()?;
    let gen_before = store.stream_gen(&bundle_id);
    if let Err(err) = store.push_frame(input, now_ms) {
        let should_stop_helper = match gen_before {
            Some(g) => {
                store.stop_stream_if_gen(&bundle_id, g) || store.stream_gen(&bundle_id).is_none()
            }
            None => store.stream_gen(&bundle_id).is_none(),
        };
        if should_stop_helper {
            broker.request_live_stream_stop(Some(&bundle_id));
        }
        return Err(super::HandsRefusalCode::Handoff.format(&err));
    }
    #[cfg(test)]
    run_after_live_frame_store_hook();
    signed_in()?;
    // Post-store race guard: if a concurrent Kill-Switch or lease expiry fired during push_frame,
    // immediately evict the newly stored frame and instruct the helper to stop streaming.
    if !leases.is_kill_switch_ready()
        || !leases.has_any_lease_for_bundle(&bundle_id, crate::queue::now_ms())
    {
        store.clear_bundle(&bundle_id);
        broker.request_live_stream_stop(Some(&bundle_id));
        return Err(super::HandsRefusalCode::AppDenied
            .format("live frame evicted: Hands lease ended during frame push"));
    }
    Ok(super::HandsReply::Ack)
}

/// Dispatches live-stream `HandsReq` variants (`LiveStreamStart`, `LiveStreamStop`, `LiveFrame`,
/// `LiveFramePush`) and refuses any unexpected variant fail-closed.
pub(crate) fn handle_live_req(
    home: &Path,
    caller: &super::HandsCaller,
    req: super::HandsReq,
) -> Result<super::HandsReply, String> {
    match req {
        super::HandsReq::LiveStreamStart {
            bundle_id,
            window_id,
        } => handle_live_stream_start(home, caller, bundle_id, window_id),
        super::HandsReq::LiveStreamStop { bundle_id } => {
            handle_live_stream_stop(home, caller, bundle_id)
        }
        super::HandsReq::LiveFrame { bundle_id } => handle_live_frame(home, caller, bundle_id),
        super::HandsReq::LiveFramePush {
            bundle_id,
            window_title,
            content_type,
            frame_b64,
            sha256,
            width,
            height,
            seq,
            stopped,
        } => handle_live_frame_push(
            home,
            caller,
            LiveFramePushInput {
                bundle_id,
                window_title,
                content_type,
                frame_b64,
                sha256,
                width,
                height,
                seq,
                stopped,
            },
        ),
        _ => Err(super::HandsRefusalCode::UnsupportedOp.format("unexpected hands request")),
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
