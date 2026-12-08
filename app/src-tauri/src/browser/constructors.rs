//! Explicit browser view constructors and the single rollback path.
//! Every browser child webview is constructed here:
//! - `OwnerView`: owner spaces (`you` / `you:<id>`), allowed to mount the built-in store.
//! - `SealedAgentView`: default agent spaces, mounted on a per-space random named store, refusing the owner's store.
//! - `BoundAgentView`: agent spaces with an explicit named profile, refusing the built-in/owner store.
//! - `legacy_shared_view`: the one rollback path that mounts the owner's store for an agent when `browser.agent_default` is `"built-in"`.
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde_json::{Value, json};
use tauri::{AppHandle, WebviewUrl, webview::WebviewBuilder};

use super::view::{self, AgentDefault, BUILT_IN, Profiles, ViewKind};

const SEALED_STORES_FILE: &str = "browser-sealed-stores.json";
const SEALED_STORES_MAX: usize = 256;
static SEALED_FILE_LOCK: Mutex<()> = Mutex::new(());

/// The active store binding of an open agent browser space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceStore {
    Sealed([u8; 16]),
    Bound(String),
    LegacyShared,
}

impl SpaceStore {
    pub fn sealed_id(&self) -> Option<[u8; 16]> {
        match self {
            Self::Sealed(id) => Some(*id),
            _ => None,
        }
    }
}

/// Persists updated `browser.space_profiles` rows to core settings.
pub fn save_picks(rows: Value) -> Result<(), String> {
    let patch = json!({"features": {"browser.space_profiles": rows}});
    crate::core_call(json!({"op": "quit_settings", "patch": patch}))
        .map(|_| ())
        .ok_or_else(|| "The browser profile could not be saved".to_string())
}

/// Reads the live session ids from core so stale space profile rows can be pruned.
pub fn known_sessions() -> Option<Vec<String>> {
    let list = crate::core_call(json!({"op": "list"}))?;
    let ids = list["sessions"].as_array()?.iter();
    Some(
        ids.filter_map(|s| Some(s["id"].as_str()?.to_string()))
            .collect(),
    )
}

/// Rollback record for a newly allocated agent space store if its first view fails to build.
pub struct AllocatedStore {
    pub store: SpaceStore,
    pub agent_default: AgentDefault,
    pub before: Option<String>,
    pub saved: Option<String>,
}

/// Allocates the store binding for an agent space's first view, persisting any profile pick and recording sealed stores.
pub fn allocate_agent_store(space: &str, picked: Option<&str>) -> Result<AllocatedStore, String> {
    let profiles = Profiles::read()?;
    let before = profiles.pick_of(space).map(str::to_string);
    let (store, saved) = match profiles.resolve_agent(picked.or(before.as_deref()))? {
        ViewKind::Sealed => {
            let id = sealed_store_id()?;
            record_sealed_store(id);
            (SpaceStore::Sealed(id), None)
        }
        ViewKind::Bound(p) => {
            if before.as_deref() != Some(p.as_str()) {
                save_picks(profiles.picks_with(space, &p, known_sessions)?)?;
            }
            (SpaceStore::Bound(p.clone()), Some(p))
        }
        ViewKind::LegacyShared => {
            if before.as_deref() != Some(BUILT_IN) {
                save_picks(profiles.picks_with(space, BUILT_IN, known_sessions)?)?;
            }
            (SpaceStore::LegacyShared, Some(BUILT_IN.to_string()))
        }
    };
    Ok(AllocatedStore {
        store,
        agent_default: profiles.agent_default,
        before,
        saved,
    })
}

/// Reverts a newly allocated agent space store when building its first view failed.
pub fn rollback_agent_store(space: &str, alloc: AllocatedStore) {
    if let Some(id) = alloc.store.sealed_id() {
        unrecord_sealed_store(id);
    }
    if let Some(p) = alloc.saved
        && alloc.before.as_deref() != Some(p.as_str())
        && let Ok(now) = Profiles::read()
    {
        let _ = save_picks(now.picks_back(space, alloc.before.as_deref()));
    }
}

/// The built-in owner store identifier (salted with `NUNCHIRO_HOME` in debug harnesses, matching `view::store_id(BUILT_IN)`).
pub fn you_store_id() -> [u8; 16] {
    view::store_id(BUILT_IN)
}

/// The unsalted owner store identifier (always checked alongside `you_store_id` so neither salted nor raw bytes can leak into an agent view).
pub fn raw_you_store_id() -> [u8; 16] {
    view::digest16("nunchiro-browser-space:you")
}

/// Refuses any identifier equal to the owner's store (salted or unsalted).
pub fn refuse_you_store(id: [u8; 16]) -> Result<[u8; 16], String> {
    if id == you_store_id() || id == raw_you_store_id() {
        return Err("agent browser views cannot mount the owner's store".into());
    }
    Ok(id)
}

/// Generates a fresh 16-byte CSPRNG store identifier (RFC 4122 v4 bits) guaranteed not to equal the owner's store.
pub fn sealed_store_id() -> Result<[u8; 16], String> {
    let mut rng = fs::File::open("/dev/urandom")
        .map_err(|e| format!("cannot open /dev/urandom for sealed browser store: {e}"))?;
    for _ in 0..3 {
        let mut id = [0u8; 16];
        rng.read_exact(&mut id)
            .map_err(|e| format!("cannot read random bytes for sealed browser store: {e}"))?;
        id[6] = (id[6] & 0x0f) | 0x40;
        id[8] = (id[8] & 0x3f) | 0x80;
        if let Ok(checked) = refuse_you_store(id) {
            return Ok(checked);
        }
    }
    Err("could not allocate a non-owner sealed browser store identifier".into())
}

/// Resolves a named agent profile's store identifier, refusing the built-in profile and the owner's store by equality.
pub fn bound_store_id(profile: &str) -> Result<[u8; 16], String> {
    if profile == BUILT_IN {
        return Err("bound agent views cannot use the built-in profile".into());
    }
    refuse_you_store(view::store_id(profile))
}

/// Constructor 1: the owner's own browser views (`you` and `you:<id>`).
pub struct OwnerView;

impl OwnerView {
    pub fn builder(label: &str, url: tauri::Url, profile: &str) -> WebviewBuilder<tauri::Wry> {
        WebviewBuilder::new(label, WebviewUrl::External(url))
            .data_store_identifier(view::store_id(profile))
    }
}

/// Constructor 2: sealed agent views on a per-space random named store; refuses the owner's store by equality.
pub struct SealedAgentView;

impl SealedAgentView {
    pub fn builder(
        label: &str,
        url: tauri::Url,
        store_id: [u8; 16],
    ) -> Result<WebviewBuilder<tauri::Wry>, String> {
        let id = refuse_you_store(store_id)?;
        Ok(WebviewBuilder::new(label, WebviewUrl::External(url)).data_store_identifier(id))
    }
}

/// Constructor 3: agent views bound to an explicit non-default named profile; refuses the owner's store by equality.
pub struct BoundAgentView;

impl BoundAgentView {
    pub fn builder(
        label: &str,
        url: tauri::Url,
        profile: &str,
    ) -> Result<WebviewBuilder<tauri::Wry>, String> {
        let id = bound_store_id(profile)?;
        Ok(WebviewBuilder::new(label, WebviewUrl::External(url)).data_store_identifier(id))
    }
}

/// The single rollback path that mounts the owner's built-in store for an agent space when `browser.agent_default` is `"built-in"`.
pub fn legacy_shared_view(
    label: &str,
    url: tauri::Url,
    agent_default: AgentDefault,
) -> Result<WebviewBuilder<tauri::Wry>, String> {
    if agent_default != AgentDefault::BuiltIn {
        return Err("agent browsers are sealed and cannot mount the built-in store".into());
    }
    Ok(WebviewBuilder::new(label, WebviewUrl::External(url)).data_store_identifier(you_store_id()))
}

/// Dispatches an agent space's resolved store to its explicit constructor (or the single rollback path).
pub fn build_agent_view(
    label: &str,
    url: tauri::Url,
    store: &SpaceStore,
    agent_default: AgentDefault,
) -> Result<WebviewBuilder<tauri::Wry>, String> {
    match store {
        SpaceStore::Sealed(id) => SealedAgentView::builder(label, url, *id),
        SpaceStore::Bound(profile) => BoundAgentView::builder(label, url, profile),
        SpaceStore::LegacyShared => legacy_shared_view(label, url, agent_default),
    }
}

fn hex_encode(id: [u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut id = [0u8; 16];
    for (i, slot) in id.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(id)
}

fn sealed_file_path() -> Option<PathBuf> {
    crate::home().ok().map(|h| h.join(SEALED_STORES_FILE))
}

fn read_ids(path: &Path) -> Vec<[u8; 16]> {
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_slice::<Vec<String>>(&bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in list.into_iter().take(SEALED_STORES_MAX) {
        if let Some(id) = hex_decode(&s)
            && refuse_you_store(id).is_ok()
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

fn write_ids(path: &Path, ids: &[[u8; 16]]) {
    if ids.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let hexes: Vec<String> = ids
        .iter()
        .take(SEALED_STORES_MAX)
        .map(|id| hex_encode(*id))
        .collect();
    let Ok(bytes) = serde_json::to_vec(&hexes) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, bytes).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        let _ = fs::rename(&tmp, path);
    }
}

/// Records a newly created sealed store identifier so a crash or restart removes its orphaned WebKit store.
pub fn record_sealed_store(id: [u8; 16]) {
    if refuse_you_store(id).is_err() {
        return;
    }
    let Some(path) = sealed_file_path() else {
        return;
    };
    let _guard = SEALED_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = read_ids(&path);
    if !ids.contains(&id) {
        ids.push(id);
        write_ids(&path, &ids);
    }
}

/// Unrecords a sealed store identifier after its WebKit data store has been removed.
pub fn unrecord_sealed_store(id: [u8; 16]) {
    let Some(path) = sealed_file_path() else {
        return;
    };
    let _guard = SEALED_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = read_ids(&path);
    let before = ids.len();
    ids.retain(|other| *other != id);
    if ids.len() != before {
        write_ids(&path, &ids);
    }
}

/// Known profile store identifiers from core settings (or `settings.json` on disk if core is not ready yet),
/// so a tampered `browser-sealed-stores.json` can never delete a user profile's store.
fn protected_profile_stores() -> Vec<[u8; 16]> {
    let profiles = Profiles::read().ok().or_else(|| {
        let path = crate::home().ok()?.join("settings.json");
        let bytes = fs::read(path).ok()?;
        let val: Value = serde_json::from_slice(&bytes).ok()?;
        Some(Profiles::from_features(&val["features"]))
    });
    profiles
        .map(|p| {
            p.list
                .iter()
                .map(|(id, _)| view::store_id(id))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// Removes any orphaned sealed stores recorded by an earlier app process before crash or exit.
pub fn cleanup_sealed_stores_blocking(app: &AppHandle) {
    let Some(path) = sealed_file_path() else {
        return;
    };
    let candidates = {
        let _guard = SEALED_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        read_ids(&path)
    };
    if candidates.is_empty() {
        return;
    }
    let protected = protected_profile_stores();
    let live = super::agent::live_sealed_stores();
    let mut removed = Vec::new();
    for id in candidates {
        if refuse_you_store(id).is_err() || protected.contains(&id) || live.contains(&id) {
            continue;
        }
        if super::remove_store_by_id(app, id).is_ok() {
            removed.push(id);
        }
    }
    if !removed.is_empty() {
        let _guard = SEALED_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ids = read_ids(&path);
        ids.retain(|id| !removed.contains(id));
        write_ids(&path, &ids);
    }
}
