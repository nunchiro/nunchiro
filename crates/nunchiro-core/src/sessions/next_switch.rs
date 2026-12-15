//! Mid-turn model/effort switch scheduling and restart `carry_over` (UX-MID-01 Parts D / §5.4).
use super::{Sessions, send, wake::Reached};
use std::collections::BTreeMap;

/// Queued sends and wake provenance taken from an entry right before a resumed restart replaces it.
pub(super) struct Carried {
    rows: Vec<crate::delivery::Send>,
    wake_keys: BTreeMap<String, (String, Reached, u64)>,
}

/// Reads and removes queued sends and matching wake provenance before `start_with_parent` drops `old`.
pub(super) fn take(sessions: &mut Sessions, old: &str) -> Carried {
    let Some(entry) = sessions.entries.get_mut(old) else {
        return Carried {
            rows: Vec::new(),
            wake_keys: BTreeMap::new(),
        };
    };
    let (rows, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut entry.meta.send_queue)
        .into_iter()
        .partition(|s| s.status == "queued");
    entry.meta.send_queue = kept;
    let mut wake_keys = BTreeMap::new();
    for row in &rows {
        if let Some(key) = entry.delivery.wake_keys.remove(&row.id) {
            wake_keys.insert(row.id.clone(), key);
        }
    }
    Carried { rows, wake_keys }
}

/// Transfers queued sends, wake state, parent/child grants, and wake provenance from `old` to `new`
/// after a resumed restart succeeds. Runs under the registry lock before one `save()`.
pub(super) fn carry_over(sessions: &mut Sessions, old: &str, new: &str, carried: Carried) {
    // 1-2. Queued rows (same ids, order, senders) and matching wake_keys.
    if let Some(entry) = sessions.entries.get_mut(new) {
        entry.meta.send_queue.extend(carried.rows);
        entry.delivery.wake_keys.extend(carried.wake_keys);
    }
    // 3. Move wake dedup and breaker turn_seen from old to new.
    if let Some(w) = sessions.wakes.remove(old) {
        sessions.wakes.insert(new.to_string(), w);
    }
    if let Some(seen) = sessions.breaker.turn_seen.remove(old) {
        sessions.breaker.turn_seen.insert(new.to_string(), seen);
    }
    // 4. Re-bind restarted session's own parent grant.
    sessions.grants.parents.remove(old);
    if let Some(parent) = sessions
        .entries
        .get(new)
        .and_then(|e| e.meta.parent.clone())
    {
        sessions.grants.parents.insert(new.to_string(), parent);
    }
    // 5. Re-bind all children (live and ended) whose parent was `old` to `new`.
    let children: Vec<String> = sessions
        .entries
        .iter()
        .filter(|(cid, e)| {
            e.meta.parent.as_deref() == Some(old)
                || sessions.grants.parents.get(*cid).map(String::as_str) == Some(old)
        })
        .map(|(cid, _)| cid.clone())
        .collect();
    for child in &children {
        if let Some(e) = sessions.entries.get_mut(child) {
            e.meta.parent = Some(new.to_string());
        }
        sessions
            .grants
            .parents
            .insert(child.clone(), new.to_string());
    }
    for parent in sessions.grants.parents.values_mut() {
        if parent == old {
            *parent = new.to_string();
        }
    }
    // 6. Rewrite queued parent-wake rows in every other entry that name `old` as sender/child.
    for (eid, entry) in &mut sessions.entries {
        if eid == new {
            continue;
        }
        for row in &mut entry.meta.send_queue {
            if sessions.wake_rows.contains(&row.id) && row.sender == old {
                row.sender = new.to_string();
                if let Some((child_id, _, _)) = entry.delivery.wake_keys.get_mut(&row.id)
                    && child_id == old
                {
                    *child_id = new.to_string();
                }
            }
        }
    }
}

/// Restores `carried` rows onto `old` and logs them as `canceled` when a restart fails after stop.
pub(super) fn restore_canceled(sessions: &mut Sessions, old: &str, carried: Carried) {
    let Some(entry) = sessions.entries.get_mut(old) else {
        return;
    };
    entry.meta.send_queue.extend(carried.rows);
    entry.delivery.wake_keys.extend(carried.wake_keys);
    send::cancel_queue(entry);
}
