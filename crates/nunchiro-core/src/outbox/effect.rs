//! Durable, fail-closed effect state machine for helper outward actions.
//!
//! Lifecycle: `Pending -> UndoWindow -> Ready -> Executing -> Applied | Refused | Unknown`.
//! Every state transition persists atomically to `<home>/outbox-effects.json` via
//! `store::write_capped` (and reads via `store::read_regular` with `O_NOFOLLOW`), and
//! `claim_for_dispatch` persists `Executing` before returning a lock-free `DispatchPermit`.
use crate::outbox::{EXPIRE_MS, SPEND_MS, UNDO_MS};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const EFFECTS_VERSION: u64 = 1;
pub const EFFECTS_FILE: &str = "outbox-effects.json";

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
                EffectState::Executing { .. } => {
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
        if now_ms > store.last_wall_ms {
            store.last_wall_ms = now_ms;
        }
        if changed {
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
        });
        self.last_wall_ms = now_ms;
        self.save_or_rollback(prev_records, prev_wall)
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
        let EffectState::UndoWindow { undo_until, .. } = self.records[idx].state else {
            return Err("effect is not in its undo window".into());
        };
        if now_ms >= undo_until {
            return Err("effect undo window has closed".into());
        }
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
            return Err("resource is blocked by an unreconciled unknown effect".into());
        }
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        self.records[idx].state = EffectState::Executing { started_at: now_ms };
        self.last_wall_ms = now_ms;
        // Persist Executing before returning DispatchPermit; never dispatch if disk write fails.
        self.save_or_rollback(prev_records, prev_wall)?;
        let rec = &self.records[idx];
        Ok(DispatchPermit {
            id: rec.id.clone(),
            resource: rec.resource.clone(),
            op: rec.op.clone(),
            args_hash: rec.args_hash.clone(),
            binding_hash: rec.binding_hash.clone(),
            epoch: rec.epoch,
            started_at: now_ms,
        })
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
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        if now_ms < self.last_wall_ms {
            self.expire_live_on_clock_back(now_ms);
        } else {
            self.last_wall_ms = now_ms;
        }
        let idx = self.index_of(id)?;
        if !matches!(self.records[idx].state, EffectState::Unknown { .. })
            || self.records[idx].reconciled
        {
            self.records = prev_records;
            self.last_wall_ms = prev_wall;
            return Err("effect is not an unreconciled unknown record".into());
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

    pub fn records(&self) -> &[EffectRecord] {
        &self.records
    }

    pub fn resource_blocked(&self, resource: &str) -> bool {
        self.records.iter().any(|r| {
            r.resource == resource
                && matches!(r.state, EffectState::Unknown { .. })
                && !r.reconciled
        })
    }

    pub fn last_wall_ms(&self) -> u64 {
        self.last_wall_ms
    }

    fn finish_executing(&mut self, id: &str, now_ms: u64, next: EffectState) -> Result<(), String> {
        let prev_records = self.records.clone();
        let prev_wall = self.last_wall_ms;
        if now_ms < self.last_wall_ms {
            self.expire_live_on_clock_back(now_ms);
        } else {
            self.last_wall_ms = now_ms;
        }
        let idx = self.index_of(id)?;
        if !matches!(self.records[idx].state, EffectState::Executing { .. }) {
            self.records = prev_records;
            self.last_wall_ms = prev_wall;
            return Err("effect is not executing".into());
        }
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

    fn save(&self) -> Result<(), String> {
        let disk = Disk {
            version: EFFECTS_VERSION,
            last_wall_ms: self.last_wall_ms,
            records: self.records.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&disk).map_err(|e| e.to_string())?;
        crate::store::write_capped(&self.path, &bytes, crate::store::READ_MAX)
    }

    fn save_or_rollback(
        &mut self,
        prev_records: Vec<EffectRecord>,
        prev_wall: u64,
    ) -> Result<(), String> {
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
}
