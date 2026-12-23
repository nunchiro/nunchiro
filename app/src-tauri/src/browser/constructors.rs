//! Explicit browser view constructors and the single rollback path.
//! Every browser child webview is constructed here:
//! - `OwnerView`: owner spaces (`you` / `you:<id>`), allowed to mount the built-in store.
//! - `SealedAgentView`: default agent spaces, mounted on a per-space random named store, refusing the owner's store.
//! - `BoundAgentView`: agent spaces with an explicit named profile, refusing the built-in/owner store.
//! - `legacy_shared_view`: the one rollback path that mounts the owner's store for an agent when `browser.agent_default` is `"built-in"`.
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde_json::{Value, json};
use tauri::{AppHandle, WebviewUrl, webview::WebviewBuilder};

use super::view::{
    self, AgentDefault, BUILT_IN, OWNER_PROFILE, PROFILE_REVOKED_PREFIX, ProfileRef, Profiles,
    ViewKind,
};

const SEALED_STORES_FILE: &str = "browser-sealed-stores.json";
pub(super) const SEALED_STORES_MAX: usize = 256;
const SEALED_FILE_MAX: u64 = 64 * 1024;
const SETTINGS_FILE_MAX: u64 = 4 * 1024 * 1024;
static SEALED_FILE_LOCK: Mutex<()> = Mutex::new(());

/// Active named-profile metadata held on a `SpaceStore::Bound` space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundProfile {
    pub id: String,
    /// `Some(epoch)` for a Named Bot Profile binding; `None` for a legacy owner space-picked profile.
    pub epoch: Option<u64>,
    /// Normalized host allowlist (`browser.profiles.list[].hosts`).
    pub hosts: Vec<String>,
}

impl BoundProfile {
    /// Bot-bound profiles fail closed when `hosts` is empty; legacy space-picked profiles keep open behavior when empty.
    pub fn strict_empty(&self) -> bool {
        self.epoch.is_some()
    }
}

/// The active store binding of an open agent browser space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceStore {
    Sealed([u8; 16]),
    Bound(BoundProfile),
    LegacyShared,
}

impl SpaceStore {
    pub fn sealed_id(&self) -> Option<[u8; 16]> {
        match self {
            Self::Sealed(id) => Some(*id),
            _ => None,
        }
    }

    pub fn bound_profile(&self) -> Option<&BoundProfile> {
        match self {
            Self::Bound(bp) => Some(bp),
            _ => None,
        }
    }

    pub fn profile_id(&self) -> Option<&str> {
        match self {
            Self::Bound(bp) => Some(&bp.id),
            Self::LegacyShared => Some(BUILT_IN),
            Self::Sealed(_) => None,
        }
    }
}

/// Persists `browser.space_profiles` rows built on `read` to core settings.
pub fn save_picks(read: &Profiles, rows: Value) -> Result<(), String> {
    let features = [("browser.space_profiles".to_string(), rows)];
    let failed = "The browser profile could not be saved";
    read.save(features.into_iter().collect(), failed, crate::core_reply)
        // An agent reads this one too, so it gets a sentence and not the code.
        .map_err(|e| match e.as_str() {
            view::SETTING_CHANGED => "The browser profiles changed meanwhile; try again".into(),
            _ => e,
        })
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

/// Allocates the store binding for an agent space's first view, honoring an authoritative bot `ProfileRef`
/// when provided (refusing built-in/owner stores, inactive epochs, and `browser.agent_default == "built-in"`).
pub fn allocate_agent_store_for(
    space: &str,
    picked: Option<&str>,
    job_profile: Option<&ProfileRef>,
) -> Result<AllocatedStore, String> {
    let profiles = Profiles::read()?;
    if let Some(pref) = job_profile {
        if profiles.agent_default != AgentDefault::Sealed {
            return Err(format!(
                "{PROFILE_REVOKED_PREFIX} bot browser profile bindings are refused while browser.agent_default is \"built-in\""
            ));
        }
        if !profiles.is_binding_active(pref) {
            return Err(format!(
                "{PROFILE_REVOKED_PREFIX} browser profile binding for {:?} (epoch {}) is no longer active",
                pref.id, pref.epoch
            ));
        }
        let _ = bound_store_id(&pref.id)?;
        return Ok(AllocatedStore {
            store: SpaceStore::Bound(BoundProfile {
                id: pref.id.clone(),
                epoch: Some(pref.epoch),
                hosts: pref.hosts.clone(),
            }),
            agent_default: profiles.agent_default,
            before: None,
            saved: None,
        });
    }
    let before = profiles.pick_of(space).map(str::to_string);
    let (store, saved) = match profiles.resolve_agent(picked.or(before.as_deref()))? {
        ViewKind::Sealed => (SpaceStore::Sealed(sealed_store_id()?), None),
        ViewKind::Bound(p) => {
            if before.as_deref() != Some(p.as_str()) {
                save_picks(&profiles, profiles.picks_with(space, &p, known_sessions)?)?;
            }
            let hosts = profiles.hosts_of(&p).to_vec();
            (
                SpaceStore::Bound(BoundProfile {
                    id: p.clone(),
                    epoch: None,
                    hosts,
                }),
                Some(p),
            )
        }
        ViewKind::LegacyShared => {
            if before.as_deref() != Some(BUILT_IN) {
                save_picks(
                    &profiles,
                    profiles.picks_with(space, BUILT_IN, known_sessions)?,
                )?;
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
        let _ = save_picks(&now, now.picks_back(space, alloc.before.as_deref()));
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

/// Resolves a named agent profile's store identifier, refusing the built-in/owner profile and the owner's store by equality.
pub fn bound_store_id(profile: &str) -> Result<[u8; 16], String> {
    if profile == BUILT_IN || profile == OWNER_PROFILE {
        return Err("bound agent views cannot use the built-in or owner profile".into());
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

    /// Constructs a bound agent view after enforcing the profile's `hosts` allowlist on the initial URL.
    pub fn builder_with_hosts(
        label: &str,
        url: tauri::Url,
        profile: &str,
        hosts: &[String],
        strict_empty: bool,
    ) -> Result<WebviewBuilder<tauri::Wry>, String> {
        view::check_host_allowlist(&url, profile, hosts, strict_empty)?;
        Self::builder(label, url, profile)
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
        SpaceStore::Bound(bp) => {
            BoundAgentView::builder_with_hosts(label, url, &bp.id, &bp.hosts, bp.strict_empty())
        }
        SpaceStore::LegacyShared => legacy_shared_view(label, url, agent_default),
    }
}

pub(super) fn hex_encode(id: [u8; 16]) -> String {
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

fn open_regular(path: &Path) -> std::io::Result<fs::File> {
    let not_regular =
        || std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file");
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match opts.open(path) {
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(not_regular()),
        res => res?,
    };
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    Ok(file)
}

fn read_regular_capped(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let file = open_regular(path)?;
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "file exceeds read limit",
        ));
    }
    Ok(bytes)
}

pub(super) fn read_ids(path: &Path) -> Vec<[u8; 16]> {
    let Ok(bytes) = read_regular_capped(path, SEALED_FILE_MAX) else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_slice::<Vec<String>>(&bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in list {
        if let Some(id) = hex_decode(&s)
            && refuse_you_store(id).is_ok()
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    if out.len() > SEALED_STORES_MAX {
        out.drain(..out.len() - SEALED_STORES_MAX);
    }
    out
}

pub(super) fn write_ids(path: &Path, ids: &[[u8; 16]]) {
    if ids.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Retain the newest IDs when at capacity so newly created sealed stores are never silently dropped.
    let start = ids.len().saturating_sub(SEALED_STORES_MAX);
    let hexes: Vec<String> = ids[start..].iter().map(|id| hex_encode(*id)).collect();
    let Ok(bytes) = serde_json::to_vec(&hexes) else {
        return;
    };
    let Ok(nonce) = sealed_store_id() else {
        return;
    };
    let tmp = path.with_file_name(format!(
        "{SEALED_STORES_FILE}.{}.{}.tmp",
        std::process::id(),
        hex_encode(nonce)
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let wrote = opts.open(&tmp).and_then(|mut file| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    });
    if wrote.is_err() {
        let _ = fs::remove_file(&tmp);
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

/// Removes a sealed store and unrecords it *only* if WebKit removal succeeded, so failures retry next startup.
pub(super) fn remove_and_unrecord_sealed(
    id: [u8; 16],
    remove: impl FnOnce([u8; 16]) -> Result<(), String>,
    unrecord: impl FnOnce([u8; 16]),
) -> Result<(), String> {
    remove(id)?;
    unrecord(id);
    Ok(())
}

/// Known profile store identifiers from core settings (or `settings.json` on disk if core is not ready yet),
/// failing closed whenever neither source can be read/parsed so startup cleanup never deletes a named profile store.
pub(super) fn protected_profile_stores_from(
    core: Result<Profiles, String>,
    settings_path: &Path,
) -> Result<Vec<[u8; 16]>, String> {
    let profiles = match core {
        Ok(p) => p,
        Err(_) => match read_regular_capped(settings_path, SETTINGS_FILE_MAX) {
            Ok(bytes) => {
                let val: Value = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("invalid settings.json: {e}"))?;
                if !val.is_object() {
                    return Err("settings.json is not a JSON object".into());
                }
                Profiles::from_features(&val["features"])
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        },
    };
    Ok(profiles
        .list
        .iter()
        .map(|(id, _)| view::store_id(id))
        .collect())
}

fn protected_profile_stores() -> Result<Vec<[u8; 16]>, String> {
    let path = crate::home()?.join("settings.json");
    protected_profile_stores_from(Profiles::read(), &path)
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
    let Ok(protected) = protected_profile_stores() else {
        return;
    };
    // `live_sealed_stores()` is read *after* `candidates`: `with_agent_store` always marks a new store live
    // in `SPACES` before calling `record_sealed_store`, so a live store in this process is never swept.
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
