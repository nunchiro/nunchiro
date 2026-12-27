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
    pub work: Option<super::work::Work>,
    pub words: (super::CardLines, Vec<super::CardText>),
}

/// Counts open non-manual tasks subject to `OPEN_MAX` (excludes non-code board manual items).
pub(super) fn open_non_manual_count(tasks: &[Task]) -> usize {
    tasks
        .iter()
        .filter(|t| t.closed.is_none() && !t.is_board_manual())
        .count()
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
                if open_non_manual_count(&s.tasks) >= OPEN_MAX {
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
                if let Some(home) = self.file.parent() {
                    task.skills = crate::team::skills::active_stamps(home);
                }
                inherit_worktree_evidence(&mut task, &s.tasks, path, now);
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

    /// Trigger 2 (PR open, §3.2): when `session` holds a **writing** seat on an open Work Item (or
    /// works in its worktree without being a read-only seat on it), attaches `Link::Pr` to that
    /// item (deduped, capped at 64, bumping `seq`). Otherwise creates an observed Work Item
    /// (`auto = true`) with `session` as writer and attaches `Link::Pr`.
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
                        && (t
                            .seats
                            .iter()
                            .any(|seat| seat.session == session.id && seat.writes)
                            || (session.cwd != session.project
                                && !t
                                    .seats
                                    .iter()
                                    .any(|seat| seat.session == session.id && !seat.writes)
                                && t.worktrees.iter().any(|w| w == &session.cwd)))
                });
                if let Some(t) = existing {
                    let changed = t.add_link(link.clone())?;
                    if changed {
                        t.updated = now;
                    }
                    return Ok((t.id.clone(), changed));
                }
                if open_non_manual_count(&s.tasks) >= OPEN_MAX {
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
                if let Some(home) = self.file.parent() {
                    task.skills = crate::team::skills::active_stamps(home);
                }
                let wt = (session.cwd != session.project).then(|| session.cwd.clone());
                if let Some(ref w) = wt {
                    inherit_worktree_evidence(&mut task, &s.tasks, w, now);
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

    /// One-way batch migration of open `board.json` manual cards into `ledger.json` manual items
    /// (§3.3, §5.3) in a single `Ledger::change` call. Never overwrites existing ledger tasks and
    /// never copies closed/Done cards. Returns the ids inserted or already present.
    pub fn migrate_manual_items(&self, specs: &[ManualItemSync]) -> Result<Vec<String>, String> {
        if specs.is_empty() {
            return Ok(vec![]);
        }
        self.change(|s| {
            let mut migrated = Vec::with_capacity(specs.len());
            let mut changed = false;
            for spec in specs {
                if spec.closed.is_some() {
                    continue;
                }
                if s.tasks.iter().any(|t| t.id == spec.id) {
                    migrated.push(spec.id.clone());
                    continue;
                }
                let link = (!spec.reference.trim().is_empty())
                    .then(|| parse_ref_link(&spec.reference).ok())
                    .flatten();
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
                task.work = spec.work.clone();
                (task.lines, task.notes) = spec.words.clone();
                s.tasks.push(task);
                migrated.push(spec.id.clone());
                changed = true;
            }
            Ok((migrated, changed))
        })
    }

    /// Applies an explicit board write (`BoardPut`, `BoardMove`, `BoardTaskPut`, `BoardUndo`) to an
    /// existing non-code manual ledger item without touching code items or recreating closed ones.
    pub fn sync_manual_edit(&self, id: &str, edit: impl FnOnce(&mut Task)) -> Result<bool, String> {
        self.change(|s| {
            let Some(existing) = s.tasks.iter_mut().find(|t| t.id == id && !t.is_code_item())
            else {
                return Ok((false, false));
            };
            let before = existing.clone();
            edit(existing);
            let changed = *existing != before;
            Ok((changed, changed))
        })
    }

    /// Takes a deleted unpromoted manual item out of `ledger.json` (code items are kept intact).
    pub fn remove_manual_item(&self, id: &str) -> Result<Option<Task>, String> {
        self.change(|s| {
            let Some(pos) = s.tasks.iter().position(|t| t.id == id && !t.is_code_item()) else {
                return Ok((None, false));
            };
            let gone = s.tasks.remove(pos);
            // Deleting a prerequisite proves nothing about its work. Keep incoming
            // edges in the ledger even when the display card goes away.
            Ok((Some(gone), true))
        })
    }

    /// Hands off an auto-created worktree item's initial creator writer seat to the first worker
    /// child launched by that creator inside the worktree, preserving K4 (one writer per item).
    /// Gated on `orch.items` so rollback (`orch.items = "off"`) is completely clean.
    pub fn handoff_auto_writer(
        &self,
        task_id: &str,
        from_session: &str,
        child: &ObservedSession,
        worktree: &Path,
        now: u64,
    ) -> Result<bool, String> {
        if self.file.parent().is_some_and(|h| !items_enabled(h)) {
            return Ok(false);
        }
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
        brief_delivery: None,
        briefed_by: Some(BriefBy::Core),
        keep_open: false,
        caps: None,
        route: None,
        verdict: if writes { None } else { Some(false) },
    }
}
