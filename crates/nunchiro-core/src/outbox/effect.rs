//! Durable, fail-closed effect state machine for helper outward actions.
//!
//! Lifecycle: `Pending -> UndoWindow -> Ready -> Executing -> Applied | Refused | Unknown`.
//! Every state transition persists atomically to `<home>/outbox-effects.json` via
//! `store::write_capped` (and reads via `store::read_regular` with `O_NOFOLLOW`), and
//! `claim_for_dispatch` persists `Executing` before returning a lock-free `DispatchPermit`.
use crate::outbox::{EXPIRE_MS, SPEND_MS, UNDO_MS};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const EFFECTS_VERSION: u64 = 1;
pub const EFFECTS_FILE: &str = "outbox-effects.json";
const EFFECTS_LOCK_FILE: &str = ".outbox-effects.lock";
pub const MAX_TERMINAL_RECORDS: usize = 512;

fn lock_for_home(home: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let mut map = LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.entry(key).or_default().clone()
}

struct FileFlock(std::fs::File);

impl Drop for FileFlock {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an open lock file owned by this guard.
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

fn acquire_flock(home: &Path) -> Result<FileFlock, String> {
    let lock_path = home.join(EFFECTS_LOCK_FILE);
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| format!("effect store lock open failed: {e}"))?;
    loop {
        // SAFETY: `file` is a valid fd opened exclusively for locking.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc == 0 {
            return Ok(FileFlock(file));
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        return Err(format!("effect store flock failed: {err}"));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectState {
    Pending { created_at: u64, expires_at: u64 },
    UndoWindow { yes_at: u64, undo_until: u64 },
    Ready { ready_at: u64, expires_at: u64 },
    Executing { started_at: u64 },
    Applied { finished_at: u64 },
    Refused { finished_at: u64, reason: String },
    Unknown { at: u64, reason: String },
}

impl EffectState {
    /// Returns `true` when the effect permit is still pre-dispatch live (`Pending`, `UndoWindow`,
    /// or `Ready`).
    pub fn is_live(&self) -> bool {
        matches!(
            self,
            EffectState::Pending { .. }
                | EffectState::UndoWindow { .. }
                | EffectState::Ready { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectRecord {
    pub id: String,
    pub resource: String,
    pub op: String,
    pub args_hash: String,
    pub binding_hash: String,
    pub epoch: u64,
    pub state: EffectState,
    #[serde(default)]
    pub reconciled: bool,
    /// When it was sent off, kept once its result is unknown: the owner's card says when the action was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Applied,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPermit {
    pub id: String,
    pub resource: String,
    pub op: String,
    pub args_hash: String,
    pub binding_hash: String,
    pub epoch: u64,
    pub started_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Disk {
    version: u64,
    last_wall_ms: u64,
    records: Vec<EffectRecord>,
}

pub struct EffectStore {
    path: PathBuf,
    last_wall_ms: u64,
    records: Vec<EffectRecord>,
}

impl EffectStore {
    /// Serializes a read-modify-write transaction on `<home>/outbox-effects.json` under both
    /// an in-process per-home mutex and an OS `flock(LOCK_EX)` on `.outbox-effects.lock`.
    pub fn with_lock<T>(
        home: &Path,
        f: impl FnOnce(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        let mem = lock_for_home(home);
        let _mem_guard = mem.lock().unwrap_or_else(|e| e.into_inner());
        let _file_guard = acquire_flock(home)?;
        let mut store = Self::open(home)?;
        f(&mut store)
    }

    pub fn open(home: &Path) -> Result<Self, String> {
        let path = home.join(EFFECTS_FILE);
        let bytes = match crate::store::read_regular(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    path,
                    last_wall_ms: 0,
                    records: Vec::new(),
                });
            }
            Err(e) => return Err(format!("effect store unreadable: {e}")),
        };
        let disk: Disk =
            serde_json::from_slice(&bytes).map_err(|e| format!("effect store malformed: {e}"))?;
        if disk.version != EFFECTS_VERSION {
            return Err("effect store has an unsupported version".into());
        }
        Ok(Self {
            path,
            last_wall_ms: disk.last_wall_ms,
            records: disk.records,
        })
    }

    pub fn recover_after_restart(home: &Path, now_ms: u64) -> Result<Self, String> {
        let mut store = Self::open(home)?;
        let mut changed = false;
        for rec in &mut store.records {
            match rec.state {
                EffectState::Pending { .. }
                | EffectState::UndoWindow { .. }
                | EffectState::Ready { .. } => {
                    rec.state = EffectState::Refused {
                        finished_at: now_ms,
                        reason: "restarted".into(),
                    };
                    changed = true;
                }
                EffectState::Executing { started_at } => {
                    rec.started_at = Some(started_at);
                    rec.state = EffectState::Unknown {
                        at: now_ms,
                        reason: "crash_or_restart_while_executing".into(),
                    };
                    rec.reconciled = false;
                    changed = true;
                }
                EffectState::Applied { .. }
                | EffectState::Refused { .. }
                | EffectState::Unknown { .. } => {}
            }
        }
        if store.last_wall_ms != now_ms {
            store.last_wall_ms = now_ms;
            changed = true;
        }
        if changed {
            store.prune_terminal();
            store.save()?;
        }
        Ok(store)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stage(
        &mut self,
        id: String,
        resource: String,
        op: String,
        args_hash: String,
        binding_hash: String,
        epoch: u64,
        now_ms: u64,
    ) -> Result<(), String> {
        if id.is_empty()
            || resource.is_empty()
            || op.is_empty()
            || args_hash.is_empty()
            || binding_hash.is_empty()
        {
            return Err("effect record fields must be non-empty".into());
        }
        self.check_clock(now_ms)?;
        if self.records.iter().any(|r| r.id == id) {
            return Err("effect id already exists".into());
        }
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records.push(EffectRecord {
            id,
            resource,
            op,
            args_hash,
            binding_hash,
            epoch,
            state: EffectState::Pending {
                created_at: now_ms,
                expires_at: now_ms.saturating_add(EXPIRE_MS),
            },
            reconciled: false,
            started_at: None,
        });
        self.last_wall_ms = now_ms;
        self.save_or_rollback(prev_records, prev_wall)
    }

    /// Removes a newly staged `Pending` record during rollback (e.g. when Outbox card staging
    /// fails due to `CARDS_MAX`). Never deletes non-`Pending` records.
    pub fn remove_pending(&mut self, id: &str) -> Result<bool, String> {
        let Some(idx) = self.records.iter().position(|r| r.id == id) else {
            return Ok(false);
        };
        if !matches!(self.records[idx].state, EffectState::Pending { .. }) {
            return Err("cannot roll back non-pending effect record".into());
        }
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records.remove(idx);
        self.save_or_rollback(prev_records, prev_wall)?;
        Ok(true)
    }

    pub fn approve(&mut self, id: &str, now_ms: u64) -> Result<(), String> {
        self.check_clock(now_ms)?;
        let idx = self.index_of(id)?;
        let EffectState::Pending { expires_at, .. } = self.records[idx].state else {
            return Err("effect is not pending".into());
        };
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.last_wall_ms = now_ms;
        if now_ms >= expires_at {
            self.records[idx].state = EffectState::Refused {
                finished_at: now_ms,
                reason: "expired".into(),
            };
            self.save_or_rollback(prev_records, prev_wall)?;
            return Err("effect permit expired".into());
        }
        self.records[idx].state = EffectState::UndoWindow {
            yes_at: now_ms,
            undo_until: now_ms.saturating_add(UNDO_MS),
        };
        self.save_or_rollback(prev_records, prev_wall)
    }

    pub fn undo(&mut self, id: &str, now_ms: u64) -> Result<(), String> {
        self.check_clock(now_ms)?;
        let idx = self.index_of(id)?;
        let EffectState::UndoWindow { .. } = self.records[idx].state else {
            return Err("effect is not in its undo window".into());
        };
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records[idx].state = EffectState::Refused {
            finished_at: now_ms,
            reason: "undone".into(),
        };
        self.last_wall_ms = now_ms;
        self.save_or_rollback(prev_records, prev_wall)
    }

    pub fn refuse(
        &mut self,
        id: &str,
        now_ms: u64,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        self.check_clock(now_ms)?;
        let idx = self.index_of(id)?;
        if !matches!(
            self.records[idx].state,
            EffectState::Pending { .. }
                | EffectState::UndoWindow { .. }
                | EffectState::Ready { .. }
        ) {
            return Err("effect is no longer live".into());
        }
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records[idx].state = EffectState::Refused {
            finished_at: now_ms,
            reason: reason.into(),
        };
        self.last_wall_ms = now_ms;
        self.save_or_rollback(prev_records, prev_wall)
    }

    pub fn tick(&mut self, now_ms: u64) -> Result<Vec<String>, String> {
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        if now_ms < self.last_wall_ms {
            let expired = self.expire_live_on_clock_back(now_ms);
            self.save_or_rollback(prev_records, prev_wall)?;
            return Ok(expired);
        }
        let mut changed = Vec::new();
        for rec in &mut self.records {
            match rec.state {
                EffectState::Pending { expires_at, .. } if now_ms >= expires_at => {
                    rec.state = EffectState::Refused {
                        finished_at: now_ms,
                        reason: "expired".into(),
                    };
                    changed.push(rec.id.clone());
                }
                EffectState::UndoWindow { undo_until, .. } if now_ms >= undo_until => {
                    rec.state = EffectState::Ready {
                        ready_at: now_ms,
                        expires_at: now_ms.saturating_add(SPEND_MS),
                    };
                    changed.push(rec.id.clone());
                }
                EffectState::Ready { expires_at, .. } if now_ms >= expires_at => {
                    rec.state = EffectState::Refused {
                        finished_at: now_ms,
                        reason: "lapsed".into(),
                    };
                    changed.push(rec.id.clone());
                }
                _ => {}
            }
        }
        self.last_wall_ms = now_ms;
        if !changed.is_empty() {
            self.save_or_rollback(prev_records, prev_wall)?;
        }
        Ok(changed)
    }

    pub fn claim_for_dispatch(
        &mut self,
        id: &str,
        binding_hash: &str,
        epoch: u64,
        now_ms: u64,
    ) -> Result<DispatchPermit, String> {
        self.check_clock(now_ms)?;
        let idx = self.index_of(id)?;
        let EffectState::Ready { expires_at, .. } = self.records[idx].state else {
            return Err("effect is not ready for dispatch".into());
        };
        if now_ms >= expires_at {
            let prev_records = self.records.clone();
            let prev_wall = self.last_wall_ms;
            self.records[idx].state = EffectState::Refused {
                finished_at: now_ms,
                reason: "lapsed".into(),
            };
            self.last_wall_ms = now_ms;
            self.save_or_rollback(prev_records, prev_wall)?;
            return Err("effect permit expired before dispatch".into());
        }
        if self.records[idx].binding_hash != binding_hash {
            return Err("effect binding hash mismatch".into());
        }
        if self.records[idx].epoch != epoch {
            return Err("effect epoch mismatch".into());
        }
        let resource = self.records[idx].resource.clone();
        if self.resource_blocked(&resource) {
            return Err("resource is blocked by an in-flight or unreconciled effect".into());
        }
        let permit = DispatchPermit {
            id: self.records[idx].id.clone(),
            resource,
            op: self.records[idx].op.clone(),
            args_hash: self.records[idx].args_hash.clone(),
            binding_hash: self.records[idx].binding_hash.clone(),
            epoch: self.records[idx].epoch,
            started_at: now_ms,
        };
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records[idx].state = EffectState::Executing { started_at: now_ms };
        self.last_wall_ms = now_ms;
        // Persist Executing before returning DispatchPermit; never dispatch if disk write fails.
        self.save_or_rollback(prev_records, prev_wall)?;
        Ok(permit)
    }

    pub fn finish_applied(&mut self, id: &str, now_ms: u64) -> Result<(), String> {
        self.finish_executing(
            id,
            now_ms,
            EffectState::Applied {
                finished_at: now_ms,
            },
        )
    }

    pub fn finish_refused(
        &mut self,
        id: &str,
        now_ms: u64,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        self.finish_executing(
            id,
            now_ms,
            EffectState::Refused {
                finished_at: now_ms,
                reason: reason.into(),
            },
        )
    }

    pub fn finish_unknown(
        &mut self,
        id: &str,
        now_ms: u64,
        reason: impl Into<String>,
    ) -> Result<(), String> {
        self.finish_executing(
            id,
            now_ms,
            EffectState::Unknown {
                at: now_ms,
                reason: reason.into(),
            },
        )
    }

    pub fn reconcile_unknown(
        &mut self,
        id: &str,
        outcome: ReconcileOutcome,
        now_ms: u64,
    ) -> Result<(), String> {
        let idx = self.index_of(id)?;
        if !matches!(self.records[idx].state, EffectState::Unknown { .. })
            || self.records[idx].reconciled
        {
            return Err("effect is not an unreconciled unknown record".into());
        }
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        if now_ms < self.last_wall_ms {
            self.expire_live_on_clock_back(now_ms);
        } else {
            self.last_wall_ms = now_ms;
        }
        self.records[idx].reconciled = true;
        self.records[idx].state = match outcome {
            ReconcileOutcome::Applied => EffectState::Applied {
                finished_at: now_ms,
            },
            ReconcileOutcome::Refused => EffectState::Refused {
                finished_at: now_ms,
                reason: "reconciled_refused".into(),
            },
        };
        self.save_or_rollback(prev_records, prev_wall)
    }

    pub fn get(&self, id: &str) -> Option<&EffectRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    pub fn is_live(&self, id: &str) -> bool {
        self.get(id).is_some_and(|r| r.state.is_live())
    }

    pub fn records(&self) -> &[EffectRecord] {
        &self.records
    }

    /// The records whose result is unknown and not settled yet: each blocks its target.
    pub fn unsettled(&self) -> impl Iterator<Item = &EffectRecord> {
        self.records
            .iter()
            .filter(|r| matches!(r.state, EffectState::Unknown { .. }) && !r.reconciled)
    }

    pub fn resource_blocked(&self, resource: &str) -> bool {
        self.records.iter().any(|r| {
            r.resource == resource
                && (matches!(r.state, EffectState::Executing { .. })
                    || (matches!(r.state, EffectState::Unknown { .. }) && !r.reconciled))
        })
    }

    pub fn last_wall_ms(&self) -> u64 {
        self.last_wall_ms
    }

    fn finish_executing(&mut self, id: &str, now_ms: u64, next: EffectState) -> Result<(), String> {
        let idx = self.index_of(id)?;
        let EffectState::Executing { started_at } = self.records[idx].state else {
            return Err("effect is not executing".into());
        };
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        if now_ms < self.last_wall_ms {
            self.expire_live_on_clock_back(now_ms);
        } else {
            self.last_wall_ms = now_ms;
        }
        self.records[idx].started_at =
            matches!(next, EffectState::Unknown { .. }).then_some(started_at);
        self.records[idx].state = next;
        self.records[idx].reconciled = false;
        self.save_or_rollback(prev_records, prev_wall)
    }

    fn index_of(&self, id: &str) -> Result<usize, String> {
        self.records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| "effect record not found".into())
    }

    fn check_clock(&mut self, now_ms: u64) -> Result<(), String> {
        if now_ms < self.last_wall_ms {
            let prev_records = self.records.clone();
            let prev_wall = self.last_wall_ms;
            self.expire_live_on_clock_back(now_ms);
            self.save_or_rollback(prev_records, prev_wall)?;
            return Err("clock moved backward: live permits expired".into());
        }
        Ok(())
    }

    fn expire_live_on_clock_back(&mut self, now_ms: u64) -> Vec<String> {
        let mut expired = Vec::new();
        for rec in &mut self.records {
            if matches!(
                rec.state,
                EffectState::Pending { .. }
                    | EffectState::UndoWindow { .. }
                    | EffectState::Ready { .. }
            ) {
                rec.state = EffectState::Refused {
                    finished_at: now_ms,
                    reason: "clock_moved_back".into(),
                };
                expired.push(rec.id.clone());
            }
        }
        self.last_wall_ms = now_ms;
        expired
    }

    fn prune_terminal(&mut self) {
        let mut terminal: Vec<(u64, usize)> =
            self.records
                .iter()
                .enumerate()
                .filter_map(|(idx, r)| match r.state {
                    EffectState::Applied { finished_at }
                    | EffectState::Refused { finished_at, .. } => Some((finished_at, idx)),
                    _ => None,
                })
                .collect();
        if terminal.len() <= MAX_TERMINAL_RECORDS {
            return;
        }
        let drop_count = terminal.len() - MAX_TERMINAL_RECORDS;
        terminal.sort_unstable();
        let mut drop_flags = vec![false; self.records.len()];
        for &(_, idx) in &terminal[..drop_count] {
            drop_flags[idx] = true;
        }
        let mut i = 0;
        self.records.retain(|_| {
            let keep = !drop_flags[i];
            i += 1;
            keep
        });
    }

    fn save(&self) -> Result<(), String> {
        let disk = Disk {
            version: EFFECTS_VERSION,
            last_wall_ms: self.last_wall_ms,
            records: self.records.clone(),
        };
        let bytes = serde_json::to_vec(&disk).map_err(|e| e.to_string())?;
        crate::store::write_capped(&self.path, &bytes, crate::store::READ_MAX)
    }

    fn save_or_rollback(
        &mut self,
        prev_records: Vec<EffectRecord>,
        prev_wall: u64,
    ) -> Result<(), String> {
        self.prune_terminal();
        if let Err(e) = self.save() {
            self.records = prev_records;
            self.last_wall_ms = prev_wall;
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-effect-test-{tag}-{}-{}",
            std::process::id(),
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn effect_fsm_full_lifecycle_and_persist_before_dispatch() {
        let home = temp_home("lifecycle");
        let t0 = 1_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "eff-1".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "args-hash-1".into(),
                "bind-1".into(),
                1,
                t0,
            )
            .unwrap();
        assert_eq!(store.last_wall_ms(), t0);
        assert_eq!(store.records().len(), 1);
        assert_eq!(
            store.get("eff-1").unwrap().state,
            EffectState::Pending {
                created_at: t0,
                expires_at: t0 + EXPIRE_MS,
            }
        );

        // Undo cancels an UndoWindow permit before undo_until.
        store
            .stage(
                "eff-undo".into(),
                "reminders:default".into(),
                "reminder_add".into(),
                "args-hash-u".into(),
                "bind-u".into(),
                1,
                t0 + 10,
            )
            .unwrap();
        store.approve("eff-undo", t0 + 20).unwrap();
        let t_undo = t0 + 20 + UNDO_MS - 1;
        store.undo("eff-undo", t_undo).unwrap();
        assert_eq!(
            store.get("eff-undo").unwrap().state,
            EffectState::Refused {
                finished_at: t_undo,
                reason: "undone".into(),
            }
        );

        // Direct owner refusal on a live permit.
        store
            .stage(
                "eff-refuse".into(),
                "reminders:default".into(),
                "reminder_complete".into(),
                "args-hash-r".into(),
                "bind-r".into(),
                1,
                t_undo + 10,
            )
            .unwrap();
        store
            .refuse("eff-refuse", t_undo + 20, "owner_denied")
            .unwrap();
        assert_eq!(
            store.get("eff-refuse").unwrap().state,
            EffectState::Refused {
                finished_at: t_undo + 20,
                reason: "owner_denied".into(),
            }
        );

        // Approve eff-1 -> UndoWindow -> tick past UNDO_MS -> Ready.
        let t_yes = t_undo + 100;
        store.approve("eff-1", t_yes).unwrap();
        assert_eq!(
            store.get("eff-1").unwrap().state,
            EffectState::UndoWindow {
                yes_at: t_yes,
                undo_until: t_yes + UNDO_MS,
            }
        );
        let t_ready = t_yes + UNDO_MS;
        store.tick(t_ready).unwrap();
        assert_eq!(
            store.get("eff-1").unwrap().state,
            EffectState::Ready {
                ready_at: t_ready,
                expires_at: t_ready + SPEND_MS,
            }
        );

        // Persist-before-dispatch: if the store folder cannot be written, claim fails and does not dispatch.
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o500)).unwrap();
        let blocked = store.claim_for_dispatch("eff-1", "bind-1", 1, t_ready + 10);
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            blocked.is_err(),
            "claim_for_dispatch must fail when persistence fails"
        );
        assert_eq!(
            store.get("eff-1").unwrap().state,
            EffectState::Ready {
                ready_at: t_ready,
                expires_at: t_ready + SPEND_MS,
            }
        );

        // Writable again: claim succeeds AND Executing is already on disk before finish_applied.
        let permit = store
            .claim_for_dispatch("eff-1", "bind-1", 1, t_ready + 20)
            .unwrap();
        assert_eq!(permit.id, "eff-1");
        assert_eq!(permit.resource, "calendar:work");
        let reloaded = EffectStore::open(&home).unwrap();
        assert_eq!(
            reloaded.get("eff-1").unwrap().state,
            EffectState::Executing {
                started_at: t_ready + 20,
            }
        );

        // Complete as Applied and verify persisted.
        store.finish_applied("eff-1", t_ready + 50).unwrap();
        let reloaded = EffectStore::open(&home).unwrap();
        assert_eq!(
            reloaded.get("eff-1").unwrap().state,
            EffectState::Applied {
                finished_at: t_ready + 50,
            }
        );

        // Executing -> Refused when helper reports a clean refusal.
        store
            .stage(
                "eff-fail".into(),
                "calendar:work".into(),
                "calendar_move".into(),
                "args-f".into(),
                "bind-f".into(),
                1,
                t_ready + 60,
            )
            .unwrap();
        store.approve("eff-fail", t_ready + 61).unwrap();
        store.tick(t_ready + 61 + UNDO_MS).unwrap();
        store
            .claim_for_dispatch("eff-fail", "bind-f", 1, t_ready + 62 + UNDO_MS)
            .unwrap();
        store
            .finish_refused("eff-fail", t_ready + 70 + UNDO_MS, "not_found")
            .unwrap();
        assert_eq!(
            store.get("eff-fail").unwrap().state,
            EffectState::Refused {
                finished_at: t_ready + 70 + UNDO_MS,
                reason: "not_found".into(),
            }
        );

        // Symlinked store file is refused via O_NOFOLLOW.
        let link_home = temp_home("symlink");
        let target = home.join(EFFECTS_FILE);
        std::os::unix::fs::symlink(&target, link_home.join(EFFECTS_FILE)).unwrap();
        assert!(EffectStore::open(&link_home).is_err());

        let _ = std::fs::remove_dir_all(&link_home);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_rechecks_binding_epoch_and_expiry_on_dispatch() {
        let home = temp_home("recheck");
        let t0 = 2_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "eff-1".into(),
                "shortcut:morning".into(),
                "shortcut_run".into(),
                "args-1".into(),
                "bind-good".into(),
                3,
                t0,
            )
            .unwrap();
        store.approve("eff-1", t0 + 10).unwrap();
        let t_ready = t0 + 10 + UNDO_MS;
        store.tick(t_ready).unwrap();

        // Wrong binding hash refused.
        assert!(
            store
                .claim_for_dispatch("eff-1", "bind-wrong", 3, t_ready + 5)
                .is_err()
        );
        // Wrong epoch refused.
        assert!(
            store
                .claim_for_dispatch("eff-1", "bind-good", 4, t_ready + 6)
                .is_err()
        );
        // Expired at dispatch time refused and transitioned to Refused.
        assert!(
            store
                .claim_for_dispatch("eff-1", "bind-good", 3, t_ready + SPEND_MS)
                .is_err()
        );
        assert_eq!(
            store.get("eff-1").unwrap().state,
            EffectState::Refused {
                finished_at: t_ready + SPEND_MS,
                reason: "lapsed".into(),
            }
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_backward_clock_expires_live_permits_fail_closed() {
        let home = temp_home("clock");
        let t0 = 5_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "p1".into(),
                "calendar:a".into(),
                "calendar_create".into(),
                "a1".into(),
                "b1".into(),
                1,
                t0,
            )
            .unwrap();
        store
            .stage(
                "u1".into(),
                "calendar:b".into(),
                "calendar_move".into(),
                "a2".into(),
                "b2".into(),
                1,
                t0 + 1,
            )
            .unwrap();
        store.approve("u1", t0 + 2).unwrap();
        store
            .stage(
                "r1".into(),
                "reminders:c".into(),
                "reminder_add".into(),
                "a3".into(),
                "b3".into(),
                1,
                t0 + 3,
            )
            .unwrap();
        store.approve("r1", t0 + 4).unwrap();
        let t_ready = t0 + 4 + UNDO_MS;
        store.tick(t_ready).unwrap();
        // Stage a fresh pending and undo after t_ready so all three live states exist together.
        store
            .stage(
                "p2".into(),
                "reminders:d".into(),
                "reminder_complete".into(),
                "a4".into(),
                "b4".into(),
                1,
                t_ready + 1,
            )
            .unwrap();
        store
            .stage(
                "u2".into(),
                "shortcut:e".into(),
                "shortcut_run".into(),
                "a5".into(),
                "b5".into(),
                1,
                t_ready + 2,
            )
            .unwrap();
        store.approve("u2", t_ready + 3).unwrap();

        // Backward clock jump: dispatch must fail and expire all live permits immediately on disk.
        let jumped = t_ready - 5_000;
        assert!(store.claim_for_dispatch("r1", "b3", 1, jumped).is_err());

        let reloaded = EffectStore::open(&home).unwrap();
        for id in ["p1", "u1", "r1", "p2", "u2"] {
            assert_eq!(
                reloaded.get(id).unwrap().state,
                EffectState::Refused {
                    finished_at: jumped,
                    reason: "clock_moved_back".into(),
                },
                "permit {id} must expire fail-closed on backward clock jump"
            );
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_restart_expires_permits_and_marks_executing_unknown_blocking_resource() {
        let home = temp_home("restart");
        let t0 = 9_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "pend".into(),
                "calendar:a".into(),
                "calendar_create".into(),
                "a1".into(),
                "b1".into(),
                1,
                t0,
            )
            .unwrap();
        store
            .stage(
                "undo".into(),
                "calendar:b".into(),
                "calendar_move".into(),
                "a2".into(),
                "b2".into(),
                1,
                t0 + 1,
            )
            .unwrap();
        store.approve("undo", t0 + 2).unwrap();
        store
            .stage(
                "ready".into(),
                "reminders:c".into(),
                "reminder_add".into(),
                "a3".into(),
                "b3".into(),
                1,
                t0 + 3,
            )
            .unwrap();
        store.approve("ready", t0 + 4).unwrap();
        store
            .stage(
                "exec".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "a4".into(),
                "b4".into(),
                1,
                t0 + 5,
            )
            .unwrap();
        store.approve("exec", t0 + 6).unwrap();

        let t_ready = t0 + 6 + UNDO_MS;
        store.tick(t_ready).unwrap();
        store
            .claim_for_dispatch("exec", "b4", 1, t_ready + 1)
            .unwrap();

        // Keep an undo-window record live right before crash.
        store
            .stage(
                "undo2".into(),
                "reminders:d".into(),
                "reminder_complete".into(),
                "a5".into(),
                "b5".into(),
                1,
                t_ready + 2,
            )
            .unwrap();
        store.approve("undo2", t_ready + 3).unwrap();

        // Simulate core restart.
        let t_boot = t_ready + 60_000;
        let recovered = EffectStore::recover_after_restart(&home, t_boot).unwrap();
        for id in ["pend", "undo", "ready", "undo2"] {
            assert_eq!(
                recovered.get(id).unwrap().state,
                EffectState::Refused {
                    finished_at: t_boot,
                    reason: "restarted".into(),
                },
                "{id} must fail-closed on restart"
            );
        }
        let exec = recovered.get("exec").unwrap();
        assert_eq!(
            exec.state,
            EffectState::Unknown {
                at: t_boot,
                reason: "crash_or_restart_while_executing".into(),
            }
        );
        assert!(!exec.reconciled);
        assert!(recovered.resource_blocked("calendar:work"));
        assert!(!recovered.resource_blocked("calendar:a"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_unknown_blocks_resource_until_owner_reconciles() {
        let home = temp_home("unknown");
        let t0 = 12_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "first".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "a1".into(),
                "b1".into(),
                1,
                t0,
            )
            .unwrap();
        store.approve("first", t0 + 1).unwrap();
        let t_ready = t0 + 1 + UNDO_MS;
        store.tick(t_ready).unwrap();
        store
            .claim_for_dispatch("first", "b1", 1, t_ready + 1)
            .unwrap();
        store
            .finish_unknown("first", t_ready + 50, "helper_timeout")
            .unwrap();
        assert!(store.resource_blocked("calendar:work"));

        // Stage and ready a second effect on the same resource and another on a different resource.
        store
            .stage(
                "second".into(),
                "calendar:work".into(),
                "calendar_move".into(),
                "a2".into(),
                "b2".into(),
                1,
                t_ready + 60,
            )
            .unwrap();
        store.approve("second", t_ready + 61).unwrap();
        store
            .stage(
                "other".into(),
                "reminders:home".into(),
                "reminder_add".into(),
                "a3".into(),
                "b3".into(),
                1,
                t_ready + 62,
            )
            .unwrap();
        store.approve("other", t_ready + 63).unwrap();
        let t_ready2 = t_ready + 63 + UNDO_MS;
        store.tick(t_ready2).unwrap();

        // Same resource is blocked; unrelated resource is allowed.
        assert!(
            store
                .claim_for_dispatch("second", "b2", 1, t_ready2 + 1)
                .is_err()
        );
        let other_permit = store
            .claim_for_dispatch("other", "b3", 1, t_ready2 + 2)
            .unwrap();
        assert_eq!(other_permit.id, "other");
        store.finish_applied("other", t_ready2 + 5).unwrap();

        // Owner reconciles the unknown effect -> resource unblocks -> second dispatches cleanly.
        store
            .reconcile_unknown("first", ReconcileOutcome::Applied, t_ready2 + 10)
            .unwrap();
        assert!(!store.resource_blocked("calendar:work"));
        assert!(store.get("first").unwrap().reconciled);
        let permit = store
            .claim_for_dispatch("second", "b2", 1, t_ready2 + 20)
            .unwrap();
        assert_eq!(permit.id, "second");

        // Reconciling an unknown as Refused also unblocks the resource.
        store
            .finish_unknown("second", t_ready2 + 30, "helper_disconnected")
            .unwrap();
        assert!(store.resource_blocked("calendar:work"));
        store
            .reconcile_unknown("second", ReconcileOutcome::Refused, t_ready2 + 40)
            .unwrap();
        assert!(!store.resource_blocked("calendar:work"));
        assert_eq!(
            store.get("second").unwrap().state,
            EffectState::Refused {
                finished_at: t_ready2 + 40,
                reason: "reconciled_refused".into(),
            }
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_late_undo_before_tick_succeeds() {
        let home = temp_home("late-undo");
        let t0 = 15_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "eff-late".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "args-late".into(),
                "bind-late".into(),
                1,
                t0,
            )
            .unwrap();
        store.approve("eff-late", t0 + 10).unwrap();
        // Undo arrives after undo_until, before tick() advances the record to Ready.
        let t_late = t0 + 10 + UNDO_MS + 5_000;
        store.undo("eff-late", t_late).unwrap();
        assert_eq!(
            store.get("eff-late").unwrap().state,
            EffectState::Refused {
                finished_at: t_late,
                reason: "undone".into(),
            }
        );
        // Subsequent tick must not turn it into Ready, and reload preserves Refused.
        store.tick(t_late + 1_000).unwrap();
        let reloaded = EffectStore::open(&home).unwrap();
        assert_eq!(
            reloaded.get("eff-late").unwrap().state,
            EffectState::Refused {
                finished_at: t_late,
                reason: "undone".into(),
            }
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_missing_id_does_not_mutate_memory_or_disk() {
        let home = temp_home("missing-id");
        let t0 = 20_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "live-1".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "args-1".into(),
                "bind-1".into(),
                1,
                t0,
            )
            .unwrap();
        let disk_before = std::fs::read(home.join(EFFECTS_FILE)).unwrap();
        let mem_before = store.records().to_vec();

        // Missing ID with forward and backward timestamps must not mutate in-memory or disk state.
        assert!(
            store
                .reconcile_unknown("missing", ReconcileOutcome::Applied, t0 + 5_000)
                .is_err()
        );
        assert!(
            store
                .reconcile_unknown("missing", ReconcileOutcome::Refused, t0 - 5_000)
                .is_err()
        );
        assert!(store.finish_applied("missing", t0 + 5_000).is_err());
        assert!(store.finish_refused("missing", t0 - 5_000, "err").is_err());
        assert!(
            store
                .finish_unknown("missing", t0 - 5_000, "timeout")
                .is_err()
        );

        assert_eq!(store.last_wall_ms(), t0);
        assert_eq!(store.records(), mem_before.as_slice());
        assert_eq!(std::fs::read(home.join(EFFECTS_FILE)).unwrap(), disk_before);
        let reloaded = EffectStore::open(&home).unwrap();
        assert_eq!(reloaded.last_wall_ms(), t0);
        assert_eq!(reloaded.records(), mem_before.as_slice());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_prunes_oldest_terminal_records_and_uses_compact_json() {
        let home = temp_home("prune");
        let mut now = 30_000_000u64;
        let mut store = EffectStore::open(&home).unwrap();

        // Keep one record in each non-terminal state (different resources).
        store
            .stage(
                "keep-unknown".into(),
                "calendar:unk".into(),
                "calendar_create".into(),
                "a".into(),
                "b".into(),
                1,
                now,
            )
            .unwrap();
        now += 1;
        store.approve("keep-unknown", now).unwrap();
        now += UNDO_MS;
        store.tick(now).unwrap();
        now += 1;
        store
            .claim_for_dispatch("keep-unknown", "b", 1, now)
            .unwrap();
        now += 1;
        store
            .finish_unknown("keep-unknown", now, "timeout")
            .unwrap();

        now += 1;
        store
            .stage(
                "keep-exec".into(),
                "calendar:exec".into(),
                "calendar_create".into(),
                "a".into(),
                "b".into(),
                1,
                now,
            )
            .unwrap();
        now += 1;
        store.approve("keep-exec", now).unwrap();
        now += UNDO_MS;
        store.tick(now).unwrap();
        now += 1;
        store.claim_for_dispatch("keep-exec", "b", 1, now).unwrap();

        now += 1;
        store
            .stage(
                "keep-ready".into(),
                "calendar:ready".into(),
                "calendar_create".into(),
                "a".into(),
                "b".into(),
                1,
                now,
            )
            .unwrap();
        now += 1;
        store.approve("keep-ready", now).unwrap();
        now += UNDO_MS;
        store.tick(now).unwrap();

        now += 1;
        store
            .stage(
                "keep-undo".into(),
                "calendar:undo".into(),
                "calendar_create".into(),
                "a".into(),
                "b".into(),
                1,
                now,
            )
            .unwrap();
        now += 1;
        store.approve("keep-undo", now).unwrap();

        now += 1;
        store
            .stage(
                "keep-pending".into(),
                "calendar:pending".into(),
                "calendar_create".into(),
                "a".into(),
                "b".into(),
                1,
                now,
            )
            .unwrap();
        // Seed MAX_TERMINAL_RECORDS - 2 historical terminal records directly so we avoid 1,000+ redundant
        // fsyncs, then push the final 22 through real stage()/refuse() transitions to exercise pruning and persistence.
        let total_terminal = MAX_TERMINAL_RECORDS + 20;
        let seeded = MAX_TERMINAL_RECORDS - 2;
        for i in 0..seeded {
            now += 2;
            store.records.push(EffectRecord {
                id: format!("term-{i:04}"),
                resource: "reminders:bulk".into(),
                op: "reminder_add".into(),
                args_hash: "a".into(),
                binding_hash: "b".into(),
                epoch: 1,
                state: EffectState::Refused {
                    finished_at: now,
                    reason: "bulk".into(),
                },
                reconciled: false,
                started_at: None,
            });
        }
        for i in seeded..total_terminal {
            now += 1;
            let id = format!("term-{i:04}");
            store
                .stage(
                    id.clone(),
                    "reminders:bulk".into(),
                    "reminder_add".into(),
                    "a".into(),
                    "b".into(),
                    1,
                    now,
                )
                .unwrap();
            now += 1;
            store.refuse(&id, now, "bulk").unwrap();
        }

        let reloaded = EffectStore::open(&home).unwrap();
        let terminal_count = reloaded
            .records()
            .iter()
            .filter(|r| {
                matches!(
                    r.state,
                    EffectState::Applied { .. } | EffectState::Refused { .. }
                )
            })
            .count();
        assert_eq!(terminal_count, MAX_TERMINAL_RECORDS);
        // Oldest 20 terminal records were dropped; newest kept.
        assert!(reloaded.get("term-0000").is_none());
        assert!(reloaded.get("term-0019").is_none());
        assert!(reloaded.get("term-0020").is_some());
        assert!(
            reloaded
                .get(&format!("term-{:04}", total_terminal - 1))
                .is_some()
        );
        // All live and Unknown records remain intact.
        for id in [
            "keep-unknown",
            "keep-exec",
            "keep-ready",
            "keep-undo",
            "keep-pending",
        ] {
            assert!(reloaded.get(id).is_some(), "{id} must never be pruned");
        }
        // Compact JSON stays well below store::READ_MAX and has no pretty-print newlines.
        let raw = std::fs::read(home.join(EFFECTS_FILE)).unwrap();
        assert!(!raw.contains(&b'\n'), "effect store must be compact JSON");
        assert!((raw.len() as u64) < crate::store::READ_MAX / 2);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_restart_with_backward_clock_resets_wall_and_allows_new_stage() {
        let home = temp_home("restart-clock-back");
        let t0 = 50_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        store
            .stage(
                "pre-restart".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "a1".into(),
                "b1".into(),
                1,
                t0,
            )
            .unwrap();
        assert_eq!(store.last_wall_ms(), t0);

        // Clock jumped backward across restart.
        let t_boot = t0 - 120_000;
        let mut recovered = EffectStore::recover_after_restart(&home, t_boot).unwrap();
        assert_eq!(recovered.last_wall_ms(), t_boot);
        assert_eq!(
            recovered.get("pre-restart").unwrap().state,
            EffectState::Refused {
                finished_at: t_boot,
                reason: "restarted".into(),
            }
        );
        // First post-restart stage succeeds without spurious backward-clock failure.
        recovered
            .stage(
                "post-restart".into(),
                "calendar:work".into(),
                "calendar_create".into(),
                "a2".into(),
                "b2".into(),
                2,
                t_boot + 10,
            )
            .unwrap();
        assert!(matches!(
            recovered.get("post-restart").unwrap().state,
            EffectState::Pending { .. }
        ));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn effect_fsm_executing_blocks_concurrent_dispatch_on_same_resource() {
        let home = temp_home("serial-resource");
        let t0 = 60_000_000;
        let mut store = EffectStore::open(&home).unwrap();
        for (id, res, t) in [
            ("e1", "calendar:work", t0),
            ("e2", "calendar:work", t0 + 20),
            ("e3", "reminders:home", t0 + 40),
        ] {
            store
                .stage(
                    id.into(),
                    res.into(),
                    "calendar_create".into(),
                    "a".into(),
                    "b".into(),
                    1,
                    t,
                )
                .unwrap();
            store.approve(id, t + 10).unwrap();
        }
        let t_ready = t0 + 50 + UNDO_MS;
        store.tick(t_ready).unwrap();

        store.claim_for_dispatch("e1", "b", 1, t_ready + 1).unwrap();
        assert!(store.resource_blocked("calendar:work"));
        assert!(!store.resource_blocked("reminders:home"));
        // Concurrent dispatch on the same resource is refused while e1 is Executing.
        assert!(store.claim_for_dispatch("e2", "b", 1, t_ready + 2).is_err());
        // Different resource is not blocked.
        store.claim_for_dispatch("e3", "b", 1, t_ready + 3).unwrap();
        store.finish_applied("e3", t_ready + 4).unwrap();

        // Finishing e1 unblocks calendar:work so e2 can dispatch.
        store.finish_applied("e1", t_ready + 5).unwrap();
        assert!(!store.resource_blocked("calendar:work"));
        let p2 = store.claim_for_dispatch("e2", "b", 1, t_ready + 6).unwrap();
        assert_eq!(p2.id, "e2");
        let _ = std::fs::remove_dir_all(&home);
    }
}
