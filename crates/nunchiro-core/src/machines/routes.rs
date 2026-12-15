//! Durable sticky routing (`remote-routes.v1.json`): persists `session_id -> machine`
//! on the Home core so follow-up commands route by session id across core restarts.
//! Unlinking a machine invalidates its routes and bumps its alias generation so a reused
//! alias never inherits stale routes.
use crate::store;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub const FILE_NAME: &str = "remote-routes.v1.json";
pub const VERSION: u32 = 1;
const STORE_MAX_BYTES: u64 = 512 * 1024;
const MAX_ROUTES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteEntry {
    pub machine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_gen: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
    #[serde(default)]
    pub updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteStore {
    pub version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub generations: BTreeMap<String, u64>,
    #[serde(default)]
    pub routes: BTreeMap<String, RouteEntry>,
}

impl Default for RouteStore {
    fn default() -> Self {
        Self::new()
    }
}

impl RouteStore {
    pub fn new() -> Self {
        Self {
            version: VERSION,
            generations: BTreeMap::new(),
            routes: BTreeMap::new(),
        }
    }

    pub fn path(home: &Path) -> PathBuf {
        home.join(FILE_NAME)
    }

    /// Load durable routes from `<home>/remote-routes.v1.json`, pruning any entry whose machine
    /// is not in `listed_aliases` or whose generation does not match.
    pub fn load(home: &Path, listed_aliases: &[String]) -> Self {
        let bytes = match store::read_regular(&Self::path(home)) {
            Ok(b) => b,
            Err(_) => return Self::new(),
        };
        let Ok(mut parsed) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::new();
        };
        if parsed.version != VERSION {
            return Self::new();
        }
        let listed: BTreeSet<&str> = listed_aliases.iter().map(String::as_str).collect();
        parsed.routes.retain(|id, entry| {
            store::valid_id(id)
                && super::valid_alias(&entry.machine).is_ok()
                && listed.contains(entry.machine.as_str())
                && entry.link_gen.unwrap_or(0)
                    == parsed.generations.get(&entry.machine).copied().unwrap_or(0)
        });
        parsed
    }

    /// Persist atomically to `<home>/remote-routes.v1.json`.
    pub fn save(&self, home: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        store::write_capped(&Self::path(home), &bytes, STORE_MAX_BYTES)
    }

    pub fn machine_for(&self, session_id: &str) -> Option<&str> {
        let entry = self.routes.get(session_id)?;
        let current_gen = self.generations.get(&entry.machine).copied().unwrap_or(0);
        if entry.link_gen.unwrap_or(0) != current_gen {
            return None;
        }
        Some(&entry.machine)
    }

    /// Record or update a route. Returns `true` when the store changed and should be persisted.
    pub fn record(
        &mut self,
        session_id: &str,
        alias: &str,
        parent: Option<String>,
        project: Option<PathBuf>,
        now_ms: u64,
    ) -> bool {
        if !store::valid_id(session_id) || super::valid_alias(alias).is_err() {
            return false;
        }
        let epoch = self.generations.get(alias).copied().unwrap_or(0);
        if let Some(existing) = self.routes.get(session_id) {
            let existing_gen = self
                .generations
                .get(&existing.machine)
                .copied()
                .unwrap_or(0);
            if existing.machine != alias && existing.link_gen.unwrap_or(0) == existing_gen {
                // Carbon S1.1: never allow a different peer to overwrite an active live route.
                return false;
            }
            if existing.machine == alias
                && existing.link_gen == Some(epoch)
                && (parent.is_none() || existing.parent == parent)
                && (project.is_none() || existing.project == project)
            {
                return false;
            }
        }
        let (keep_parent, keep_project) = match self.routes.get(session_id) {
            Some(old) if old.machine == alias && old.link_gen == Some(epoch) => (
                parent.or_else(|| old.parent.clone()),
                project.or_else(|| old.project.clone()),
            ),
            _ => (parent, project),
        };
        self.routes.insert(
            session_id.to_string(),
            RouteEntry {
                machine: alias.to_string(),
                link_gen: Some(epoch),
                parent: keep_parent,
                project: keep_project,
                updated_ms: now_ms,
            },
        );
        self.evict_oldest();
        true
    }

    /// Invalidate all routes for `alias` and bump its generation so a reused alias never
    /// re-attaches old routes.
    pub fn invalidate_machine(&mut self, alias: &str) -> bool {
        let before = self.routes.len();
        self.routes.retain(|_, entry| entry.machine != alias);
        let epoch = self.generations.entry(alias.to_string()).or_insert(0);
        *epoch = epoch.saturating_add(1);
        before != self.routes.len() || *epoch > 0
    }

    fn evict_oldest(&mut self) {
        while self.routes.len() > MAX_ROUTES {
            let Some(oldest) = self
                .routes
                .iter()
                .min_by_key(|(_, e)| e.updated_ms)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.routes.remove(&oldest);
        }
    }
}

/// Recomputes snapshot descendant counts after remote rows are merged into the local snapshot.
pub(super) fn merge_snapshot_children(
    rows: &mut [crate::api::Session],
    local_len: usize,
    children: &BTreeMap<(String, String), super::Child>,
) {
    if rows.len() <= local_len {
        return;
    }
    let parents = children
        .iter()
        .map(|((_, id), c)| (id.as_str(), c.parent.as_str()));
    crate::queue::child_counts::recompute_after_remote_merge(
        rows,
        &super::meta::local_label(),
        parents,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_persists_invalidates_on_unlink_and_never_reattaches() {
        let dir = std::env::temp_dir().join(format!("ns-routes-{}", store::new_id().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = RouteStore::new();
        assert!(store.record("sess-1", "macbook", None, None, 100));
        assert!(!store.record("sess-1", "macbook", None, None, 200));
        store.save(&dir).unwrap();

        // Survives restart when alias is still listed.
        let reloaded = RouteStore::load(&dir, &["macbook".into()]);
        assert_eq!(reloaded.machine_for("sess-1"), Some("macbook"));

        // Unlink invalidates routes and increments generation.
        let mut after_unlink = reloaded;
        assert!(after_unlink.invalidate_machine("macbook"));
        after_unlink.save(&dir).unwrap();
        assert_eq!(after_unlink.machine_for("sess-1"), None);

        // Even after re-adding alias "macbook", stale route never re-attaches.
        let reused = RouteStore::load(&dir, &["macbook".into()]);
        assert_eq!(reused.machine_for("sess-1"), None);
        assert_eq!(reused.generations.get("macbook"), Some(&1));

        let _ = std::fs::remove_dir_all(&dir);
    }

    // Carbon S1.1: a different peer must never overwrite an active live session route owned by another machine.
    #[test]
    fn different_peer_cannot_hijack_active_route() {
        let mut store = RouteStore::new();
        assert!(store.record("sess-1", "z-honest", None, None, 100));
        assert!(
            !store.record("sess-1", "a-evil", None, None, 200),
            "different peer must not overwrite active route"
        );
        assert_eq!(store.machine_for("sess-1"), Some("z-honest"));

        // After the owning machine is invalidated (unlinked), another machine may claim it.
        assert!(store.invalidate_machine("z-honest"));
        assert!(store.record("sess-1", "b-new", None, None, 300));
        assert_eq!(store.machine_for("sess-1"), Some("b-new"));
    }
}
