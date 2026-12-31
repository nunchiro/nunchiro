//! Creating and rolling back the ledger task for a converted road idea under `LedgerLock`.
use crate::ledger::{
    LedgerLock, OPEN_MAX, Task, build_new_task, card, open_non_manual_count, task_by_id, task_text,
};
use std::path::Path;

/// The note of an idea as notes of a task: at most 200 characters of up to four bytes, but a task note holds fewer
/// bytes, and the idea goes away. So a long one becomes more than one note and nothing is cut.
fn note_parts(raw: &str) -> Vec<String> {
    let text = card::clean(raw, 4 * raw.len().max(card::NOTE_BYTES));
    // Measured as every later save measures it, where a quote mark counts twice.
    let mut parts = vec![String::new()];
    let mut left = card::NOTE_BYTES;
    for c in text.chars() {
        let size = card::json_bytes(c.encode_utf8(&mut [0; 4]));
        if size > left {
            parts.push(String::new());
            left = card::NOTE_BYTES;
        }
        left -= size;
        parts.last_mut().unwrap().push(c);
    }
    parts.retain(|p| !p.is_empty());
    parts
}

pub(super) fn idea_request_id(idea_id: &str) -> String {
    format!("{}{idea_id}", super::IDEA_REQ_PREFIX)
}

impl LedgerLock<'_> {
    /// Idempotently creates (or reuses by its marked idea key) a ledger task for a converted road
    /// idea, moving any non-empty idea note into `task.notes` and rewriting any `parent` referencing
    /// `idea_id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make_from_idea(
        &mut self,
        place: &Path,
        lead: Option<&str>,
        idea_id: &str,
        title: &str,
        note: Option<&str>,
        checkout_base: Option<String>,
        now: u64,
    ) -> Result<(Task, bool), String> {
        let req_id = idea_request_id(idea_id);
        let (title, accept) = task_text(title, &[])?;
        let notes = note.map(note_parts).unwrap_or_default();
        let ledger = self.ledger;
        self.commit(
            |s| {
                if title.is_empty() {
                    return Err("a task needs its outcome in one line".into());
                }
                if let Some(pos) = s.tasks.iter().rposition(|t| {
                    t.place == place
                        && t.closed.is_none()
                        && t.request_id.as_deref() == Some(&req_id)
                }) {
                    let (id, changed) =
                        sync_idea_task(&mut s.tasks, pos, place, idea_id, title, notes, now);
                    // Refuse the whole commit before either file changes, even if only the last piece would overflow.
                    if s.tasks[pos].notes.iter().filter(|n| !n.is_answer()).count()
                        > card::NOTES_MAX
                    {
                        return Err(
                            "the idea would exceed the task's limit of ordinary notes".into()
                        );
                    }
                    return Ok(((id, false), changed));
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
                    accept,
                    false,
                    None,
                    Some(&req_id),
                    None,
                    vec![],
                    "the user",
                    now,
                )?;
                task.checkout_base = checkout_base;
                ledger.stamp_skills(&mut task);
                task.notes
                    .extend(notes.into_iter().map(|text| owner_note(text, now)));
                for child in s.tasks.iter_mut() {
                    if child.place == place && child.parent.as_deref() == Some(idea_id) {
                        child.parent = Some(id.clone());
                        child.updated = now;
                    }
                }
                s.next += 1;
                s.tasks.push(task);
                Ok(((id, true), true))
            },
            |s, (id, created)| Ok((task_by_id(s, &id)?, created)),
        )
    }

    /// Best-effort rollback of a freshly created idea task when the follow-up `road.json` save
    /// fails before replacing the file.
    pub(crate) fn rollback_idea_task(&mut self, id: &str, idea_id: &str) -> Result<(), String> {
        self.commit(
            |s| {
                let Some(pos) = s.tasks.iter().position(|t| t.id == id) else {
                    return Ok(((), false));
                };
                let t = &s.tasks[pos];
                if !t.seats.is_empty()
                    || !t.worktrees.is_empty()
                    || t.seq != 0
                    || s.tasks.iter().any(|o| o.after.iter().any(|a| a == id))
                {
                    return Ok(((), false));
                }
                let place = t.place.clone();
                for child in s.tasks.iter_mut() {
                    if child.place == place && child.parent.as_deref() == Some(id) {
                        child.parent = Some(idea_id.into());
                    }
                }
                s.tasks.remove(pos);
                Ok(((), true))
            },
            |_, ()| Ok(()),
        )
    }
}

fn owner_note(text: String, at: u64) -> card::CardText {
    card::CardText {
        text,
        by: "user".into(),
        name: "user".into(),
        role: "owner".into(),
        at,
        outside: None,
    }
}

fn untouched_idea_task(t: &Task) -> bool {
    let resynced = t.idea_sync_seq == Some(t.seq);
    (resynced || (t.updated == t.created && t.seq == 0))
        && !t.ever_code
        && t.accept.is_empty()
        && t.seats.is_empty()
        && t.worktrees.is_empty()
        && t.after.is_empty()
        && t.links.is_empty()
        && t.history.is_empty()
        && t.staffing.is_empty()
        && t.lines == card::CardLines::default()
        && t.review.is_none()
        && t.signal.is_none()
        && t.wait.is_none()
        && t.ask.is_none()
        && t.receipt.is_none()
        && t.merge.is_none()
        && t.result.is_none()
        && t.column.is_none()
        && t.pin.is_none()
        && t.notes.len() <= 3
        && t.notes
            .iter()
            .all(|n| (resynced || n.at == t.created) && n.by == "user" && n.role == "owner")
}

fn sync_idea_task(
    tasks: &mut [Task],
    pos: usize,
    place: &Path,
    idea_id: &str,
    title: String,
    notes: Vec<String>,
    now: u64,
) -> (String, bool) {
    let id = tasks[pos].id.clone();
    let mut changed = false;
    if untouched_idea_task(&tasks[pos]) {
        let existing = &mut tasks[pos];
        if existing.title != title {
            existing.title = title;
            changed = true;
        }
        if existing.notes.iter().map(|n| &n.text).ne(&notes) {
            existing.notes = notes.into_iter().map(|t| owner_note(t, now)).collect();
            changed = true;
        }
        if changed {
            existing.updated = now;
            existing.bump_seq();
            existing.idea_sync_seq = Some(existing.seq);
        }
    } else {
        // Somebody worked on this task: its words stay, and what the idea says differently is added, because the idea goes.
        let existing = &mut tasks[pos];
        let mut known: Vec<String> = existing.notes.iter().map(|n| n.text.clone()).collect();
        let newer = (title != existing.title).then(|| note_parts(&title));
        for text in newer.into_iter().flatten().chain(notes) {
            // Each note that is there stands for one piece only: a long note can hold the same piece twice.
            if let Some(i) = known.iter().position(|k| *k == text) {
                known.swap_remove(i);
            } else {
                existing.notes.push(owner_note(text, now));
                existing.updated = now;
                changed = true;
            }
        }
    }
    for child in tasks.iter_mut() {
        if child.place == place && child.parent.as_deref() == Some(idea_id) {
            child.parent = Some(id.clone());
            child.updated = now;
            changed = true;
        }
    }
    (id, changed)
}
