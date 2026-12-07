//! ORCH-2 O2-07: `orch.items` feature flag, observed-item triggers (worktree creation and PR open
//! only; never commits per §7 Decision 7), and manual-card <-> manual-item ledger sync (§3.2, §3.3, §5.3).
use super::*;
use crate::api::AgentKind;
use std::path::{Path, PathBuf};

/// `settings.json` `features` key controlling M2 observed items and `Source::Item` board cards.
/// Default is `"on"` (absent reads as enabled); `"off"` restores pre-O2-07 behaviour (§5.1).
pub const ITEMS_FEATURE: &str = "orch.items";

/// True unless the owner explicitly set `features["orch.items"]` to `"off"` (or `false`).
pub fn items_enabled(home: &Path) -> bool {
    let Ok(bytes) = crate::store::read_settings(&home.join("settings.json")) else {
        return true;
    };
    let Some(val) = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("features")?.get(ITEMS_FEATURE).cloned())
    else {
        return true;
    };
    val.as_str() != Some("off") && val.as_bool() != Some(false)
}

/// Snapshot of a session needed when an observed trigger (worktree creation or PR open) creates or
/// updates a Work Item outside the session registry lock.
#[derive(Debug, Clone)]
pub struct ObservedSession {
    pub id: String,
    pub label: String,
    pub project: PathBuf,
    pub cwd: PathBuf,
    pub kind: AgentKind,
}

/// Specification for migrating or syncing a `board.json` manual card into a manual Work Item (§5.3).
#[derive(Debug, Clone)]
pub struct ManualItemSync {
    pub id: String,
    pub place: PathBuf,
    pub title: String,
    pub column: String,
    pub after: Vec<String>,
    pub reference: String,
    pub receipt: Option<ItemReceipt>,
    pub created: u64,
    pub updated: u64,
    pub closed: Option<Closed>,
}

impl Ledger {
    /// Trigger 1 (Worktree creation, §3.2): finds the open item owning `path` or creates an observed
    /// Work Item (`auto = true`) and records `writer` cleanly when provided.
    #[allow(clippy::too_many_arguments)]
    pub fn observe_worktree(
        &self,
        place: &Path,
        lead: Option<&str>,
        path: &Path,
        name: &str,
        writer: Option<&ObservedSession>,
        writes: bool,
        now: u64,
    ) -> Result<Task, String> {
        let title = {
            let clean = line(name, TITLE_MAX);
            if clean.is_empty() {
                "worktree".to_string()
            } else {
                clean
            }
        };
        self.change_then(
            |s| {
                if let Some(t) = s
                    .tasks
                    .iter_mut()
                    .find(|t| t.closed.is_none() && t.worktrees.iter().any(|w| w == path))
                {
                    let mut changed = false;
                    if let Some(w) = writer
                        && !t.seats.iter().any(|seat| seat.session == w.id)
                        && (!writes || !t.seats.iter().any(|seat| seat.writes))
                    {
                        t.seats
                            .push(observed_seat(w, Some(path.to_path_buf()), writes, now));
                        t.updated = now;
                        changed = true;
                    }
                    return Ok((t.id.clone(), changed));
                }
                if s.tasks.iter().filter(|t| t.closed.is_none()).count() >= OPEN_MAX {
                    return Err(format!("the ledger holds at most {OPEN_MAX} open tasks"));
                }
                let id = format!("t{}", s.next);
                let mut task = build_new_task(
                    id.clone(),
                    place,
                    lead,
                    title,
                    vec![],
                    true,
                    None,
                    None,
                    None,
                    vec![],
                    "",
                    now,
                )?;
                task.worktrees.push(path.to_path_buf());
                if let Some(w) = writer {
                    task.seats
                        .push(observed_seat(w, Some(path.to_path_buf()), writes, now));
                }
                s.next += 1;
                s.tasks.push(task);
                Ok((id, true))
            },
            |s, id| task_by_id(s, &id),
        )
    }

    /// Trigger 2 (PR open, §3.2): when `session` or its worktree already belongs to an open Work
    /// Item, attaches `Link::Pr` to that item (deduped, capped at 64, bumping `seq`). Otherwise
    /// creates an observed Work Item (`auto = true`) with `session` as writer and attaches `Link::Pr`.
    pub fn observe_pr_open(
        &self,
        session: &ObservedSession,
        repo: &str,
        number: u32,
        draft: bool,
        now: u64,
    ) -> Result<Task, String> {
        let link = Link::Pr {
            repo: repo.to_string(),
            number,
            seen: if draft { PrSeen::Draft } else { PrSeen::Open },
            seen_at: now,
        };
        self.change_then(
            |s| {
                let existing = s.tasks.iter_mut().find(|t| {
                    t.closed.is_none()
                        && (t.seats.iter().any(|seat| seat.session == session.id)
                            || (session.cwd != session.project
                                && t.worktrees.iter().any(|w| w == &session.cwd)))
                });
                if let Some(t) = existing {
                    let changed = t.add_link(link.clone())?;
                    if changed {
                        t.updated = now;
                    }
                    return Ok((t.id.clone(), changed));
                }
                if s.tasks.iter().filter(|t| t.closed.is_none()).count() >= OPEN_MAX {
                    return Err(format!("the ledger holds at most {OPEN_MAX} open tasks"));
                }
                let id = format!("t{}", s.next);
                let title = line(&format!("PR #{number} ({repo})"), TITLE_MAX);
                let mut task = build_new_task(
                    id.clone(),
                    &session.project,
                    None,
                    title,
                    vec![],
                    true,
                    None,
                    None,
                    None,
                    vec![],
                    "",
                    now,
                )?;
                let wt = (session.cwd != session.project).then(|| session.cwd.clone());
                if let Some(ref w) = wt {
                    task.worktrees.push(w.clone());
                }
                task.seats.push(observed_seat(session, wt, true, now));
                let _ = task.add_link(link.clone())?;
                s.next += 1;
                s.tasks.push(task);
                Ok((id, true))
            },
            |s, id| task_by_id(s, &id),
        )
    }

    /// Migrates or syncs a `board.json` manual card into a manual Work Item with the same `id`
    /// (§3.3, §5.3). Never overwrites a code item's derived state or fields.
    pub fn sync_manual_item(&self, spec: &ManualItemSync) -> Result<bool, String> {
        self.change(|s| {
            let link = (!spec.reference.trim().is_empty())
                .then(|| parse_ref_link(&spec.reference).ok())
                .flatten();
            if let Some(existing) = s.tasks.iter_mut().find(|t| t.id == spec.id) {
                if existing.is_code_item() {
                    return Ok((false, false));
                }
                let before = existing.clone();
                let title = line(&spec.title, TITLE_MAX);
                if !title.is_empty() {
                    existing.title = title;
                }
                existing.column = Some(spec.column.clone());
                existing.after = spec.after.clone();
                existing.receipt = spec.receipt.clone();
                existing.closed = spec.closed.clone();
                if let Some(ref l) = link {
                    let _ = existing.add_link(l.clone());
                }
                existing.updated = spec.updated.max(existing.updated);
                let changed = *existing != before;
                return Ok((changed, changed));
            }
            if s.tasks.iter().filter(|t| t.closed.is_none()).count() >= OPEN_MAX {
                return Ok((false, false));
            }
            let title = {
                let clean = line(&spec.title, TITLE_MAX);
                if clean.is_empty() {
                    spec.id.clone()
                } else {
                    clean
                }
            };
            let mut task = build_new_task(
                spec.id.clone(),
                &spec.place,
                None,
                title,
                vec![],
                false,
                None,
                None,
                link,
                spec.after.clone(),
                "",
                spec.created,
            )?;
            task.updated = spec.updated;
            task.column = Some(spec.column.clone());
            task.receipt = spec.receipt.clone();
            task.closed = spec.closed.clone();
            s.tasks.push(task);
            Ok((true, true))
        })
    }

    /// Removes a deleted unpromoted manual item from `ledger.json` (code items are kept intact).
    pub fn remove_manual_item(&self, id: &str) -> Result<bool, String> {
        self.change(|s| {
            let Some(pos) = s.tasks.iter().position(|t| t.id == id && !t.is_code_item()) else {
                return Ok((false, false));
            };
            s.tasks.remove(pos);
            for t in &mut s.tasks {
                t.after.retain(|a| a != id);
            }
            Ok((true, true))
        })
    }

    /// Hands off an auto-created worktree item's initial creator writer seat to the first worker
    /// child launched by that creator inside the worktree, preserving K4 (one writer per item).
    pub fn handoff_auto_writer(
        &self,
        task_id: &str,
        from_session: &str,
        child: &ObservedSession,
        worktree: &Path,
        now: u64,
    ) -> Result<bool, String> {
        self.change(|s| {
            let Some(t) = s
                .tasks
                .iter_mut()
                .find(|t| t.id == task_id && t.closed.is_none())
            else {
                return Ok((false, false));
            };
            if !(t.auto
                && t.seats.len() == 1
                && t.seats[0].session == from_session
                && t.seats[0].writes)
            {
                return Ok((false, false));
            }
            t.seats[0] = observed_seat(child, Some(worktree.to_path_buf()), true, now);
            t.updated = now.max(t.updated);
            Ok((true, true))
        })
    }

    /// Clears `pin` on code items whose derived status moved past `pin.over` (§3.3).
    pub fn clear_stale_pins(&self, stale_ids: &[String], now: u64) -> Result<bool, String> {
        if stale_ids.is_empty() {
            return Ok(false);
        }
        self.change(|s| {
            let mut changed = false;
            for t in &mut s.tasks {
                if stale_ids.iter().any(|id| id == &t.id) && t.pin.is_some() {
                    t.pin = None;
                    t.updated = now.max(t.updated);
                    changed = true;
                }
            }
            Ok((changed, changed))
        })
    }
}

fn observed_seat(
    session: &ObservedSession,
    worktree: Option<PathBuf>,
    writes: bool,
    now: u64,
) -> Seat {
    let name = if session.label.trim().is_empty() {
        session.id.clone()
    } else {
        session.label.clone()
    };
    Seat {
        session: session.id.clone(),
        name,
        role: if writes { "writer" } else { "reader" }.into(),
        writes,
        briefed: false,
        worktree,
        at: now,
        bot: None,
        family: None,
        kind: Some(session.kind),
        follows: None,
        briefed_by: Some(BriefBy::Core),
        keep_open: false,
    }
}
