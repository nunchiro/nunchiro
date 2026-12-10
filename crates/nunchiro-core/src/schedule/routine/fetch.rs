//! Deterministic, non-shell built-in Stage-1 input fetchers over core's local data stores.

use super::sidecar::{CACHE_DIR, SIDECAR_DIR, check_dir_not_symlink, read_regular_nofollow};
use super::{InputSource, KeyedItem};
use crate::queue::{Decision, OwnerAsk};
use crate::schedule::{Entry, Outcome};
use serde_json::json;
use std::path::PathBuf;

/// Trait for deterministic Stage-1 input source adapters.
pub trait SourceFetcher {
    fn fetch(&self, source: InputSource) -> Result<Vec<KeyedItem>, String>;
}

/// Snapshot of core state gathered under a brief registry lock for lock-free Stage-1 fetching.
pub struct CoreSnapshot {
    pub home: PathBuf,
    pub now_ms: u64,
    pub owner_decisions: Vec<Decision>,
    pub schedules: Vec<Entry>,
}

/// Deterministic, non-shell built-in fetcher over core's local data stores.
pub struct CoreFetcher {
    snap: CoreSnapshot,
}

impl CoreFetcher {
    pub fn new(snap: CoreSnapshot) -> Self {
        Self { snap }
    }

    fn fetch_digest(&self) -> Result<Vec<KeyedItem>, String> {
        let mut items = Vec::new();
        let tasks = crate::ledger::Ledger::open(&self.snap.home).list()?;
        for t in tasks.into_iter().filter(|t| t.closed.is_none()) {
            items.push(KeyedItem {
                id: format!("task:{}", t.id),
                source: InputSource::Digest,
                payload: json!({
                    "title": t.title,
                    "place": t.place.to_string_lossy(),
                    "seats": t.seats.len(),
                    "has_review": t.review.is_some(),
                }),
            });
        }
        for d in &self.snap.owner_decisions {
            items.push(KeyedItem {
                id: format!("decision:{}", d.id),
                source: InputSource::Digest,
                payload: json!({
                    "kind": format!("{:?}", d.kind),
                    "text": d.text,
                    "session_id": d.session_id,
                }),
            });
        }
        Ok(items)
    }

    fn fetch_loops(&self) -> Result<Vec<KeyedItem>, String> {
        let today = crate::loops::today(self.snap.now_ms);
        let rows = crate::loops::Loops::open(&self.snap.home).list()?;
        Ok(rows
            .into_iter()
            .filter(|r| r.closed.is_none())
            .map(|r| {
                let is_overdue = crate::loops::overdue(&r, &today);
                KeyedItem {
                    id: format!("loop:{}", r.id),
                    source: InputSource::Loops,
                    payload: json!({
                        "kind": r.kind,
                        "who": r.who,
                        "what": r.what,
                        "due": r.due,
                        "overdue": is_overdue,
                    }),
                }
            })
            .collect())
    }

    fn fetch_outbox(&self) -> Result<Vec<KeyedItem>, String> {
        let mut items = Vec::new();
        for d in &self.snap.owner_decisions {
            if let Some(OwnerAsk::Outward {
                tool,
                hash,
                from,
                source,
                yes_at,
                ..
            }) = &d.owner
            {
                items.push(KeyedItem {
                    id: format!("outbox:{}", d.id),
                    source: InputSource::Outbox,
                    payload: json!({
                        "tool": tool,
                        "hash": hash,
                        "from": from,
                        "source": source,
                        "approved": yes_at.is_some(),
                    }),
                });
            }
        }
        Ok(items)
    }

    fn fetch_schedule_failures(&self) -> Result<Vec<KeyedItem>, String> {
        let mut items = Vec::new();
        for e in &self.snap.schedules {
            let failed = e
                .last
                .as_ref()
                .is_some_and(|l| l.result == Some(Outcome::Failed));
            if failed || e.pause_for_unknown.is_some() {
                items.push(KeyedItem {
                    id: format!("schedule_failure:{}", e.id),
                    source: InputSource::ScheduleFailures,
                    payload: json!({
                        "label": e.run.label,
                        "last_at": e.last.as_ref().map(|l| l.at),
                        "reason": e.last.as_ref().and_then(|l| l.reason.as_deref()),
                        "pause_for_unknown": e.pause_for_unknown.is_some(),
                    }),
                });
            }
        }
        Ok(items)
    }

    fn fetch_prs(&self) -> Result<Vec<KeyedItem>, String> {
        let tasks = crate::ledger::Ledger::open(&self.snap.home).list()?;
        Ok(tasks
            .into_iter()
            .filter(|t| t.closed.is_none() && (t.review.is_some() || t.merge.is_some()))
            .map(|t| KeyedItem {
                id: format!("pr:{}", t.id),
                source: InputSource::Prs,
                payload: json!({
                    "title": t.title,
                    "place": t.place.to_string_lossy(),
                    "reviewed": t.review.is_some(),
                    "merge_ok": t.merge.is_some(),
                }),
            })
            .collect())
    }

    fn fetch_helper_cache(&self, source: InputSource) -> Result<Vec<KeyedItem>, String> {
        let file = source
            .cache_filename()
            .ok_or_else(|| "source has no helper cache".to_string())?;
        let sched_dir = self.snap.home.join(SIDECAR_DIR);
        check_dir_not_symlink(&sched_dir)?;
        let cache_dir = sched_dir.join(CACHE_DIR);
        check_dir_not_symlink(&cache_dir)?;
        let path = cache_dir.join(file);
        let Some(bytes) = read_regular_nofollow(&path)? else {
            return Err(format!("{} cache is unavailable", source.as_str()));
        };
        let mut items: Vec<KeyedItem> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} cache is invalid: {e}", source.as_str()))?;
        for item in &mut items {
            item.source = source;
        }
        Ok(items)
    }
}

impl SourceFetcher for CoreFetcher {
    fn fetch(&self, source: InputSource) -> Result<Vec<KeyedItem>, String> {
        match source {
            InputSource::Digest => self.fetch_digest(),
            InputSource::Loops => self.fetch_loops(),
            InputSource::Outbox => self.fetch_outbox(),
            InputSource::ScheduleFailures => self.fetch_schedule_failures(),
            InputSource::Prs => self.fetch_prs(),
            InputSource::CalendarToday
            | InputSource::CalendarTomorrow
            | InputSource::RemindersDue => self.fetch_helper_cache(source),
        }
    }
}
