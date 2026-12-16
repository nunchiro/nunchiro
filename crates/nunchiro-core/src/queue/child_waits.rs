//! Per-snapshot `attention.waiting_for_children` flag: true when a session is at rest while at least
//! one descendant is actively working, queued, starting, compacting, or waiting on a person.
use crate::api::{AgentKind, ChildCounts, Session};
use crate::queue::Kind;
use crate::queue::child_counts::{MAX_DEPTH, classify_child, is_agent_live};
use crate::team::turnover::Turnover;
use std::collections::BTreeMap;

/// (a) Own row at rest: live non-Shell agent with no own active work, ask, failure, limit, or hold.
fn own_at_rest(s: &Session) -> bool {
    is_agent_live(s)
        && s.kind != AgentKind::Shell
        && !s.starting
        && !s
            .pending
            .iter()
            .any(|d| !matches!(d.kind, Kind::Stale | Kind::Background))
        && !s.attention.waiting
        && s.limit.is_none()
        && !matches!(s.turnover, Some(Turnover::Failed { .. }))
        && !s.attention.failed
        && s.problem.is_none()
        && !s.attention.input_blocked
        && !s.attention.stuck
        && !s.attention.stale
        && !s.attention.working
        && !s.attention.compacting
}

/// (b) Whether a child session row itself counts as an active descendant.
fn active_descendant(s: &Session) -> bool {
    if s.kind == AgentKind::Shell {
        return false;
    }
    let Some(counts) = classify_child(s) else {
        return false;
    };
    if counts.needs_you > 0 {
        return true;
    }
    if counts.running > 0 {
        return s.attention.working
            || s.attention.compacting
            || s.starting
            || s.send_queue
                .iter()
                .any(|row| row.status == "queued" || row.status == "attempting");
    }
    false
}

fn mark_chain(start: usize, include_self: bool, parent_idx: &[Option<usize>], active: &mut [bool]) {
    let mut cur = if include_self {
        Some(start)
    } else {
        parent_idx[start]
    };
    let mut visited = [usize::MAX; MAX_DEPTH + 1];
    let mut visited_len = 0;
    if !include_self {
        visited[0] = start;
        visited_len = 1;
    }
    let mut steps = 0;
    while let Some(idx) = cur {
        if steps >= MAX_DEPTH || visited[..visited_len].contains(&idx) {
            break;
        }
        visited[visited_len] = idx;
        visited_len += 1;
        steps += 1;
        active[idx] = true;
        cur = parent_idx[idx];
    }
}

/// Sets `attention.waiting_for_children` on every row, true or false. A yes/no and never a number:
/// the number is `Session::children`.
pub(super) fn mark(
    sessions: &mut [Session],
    parent_idx: &[Option<usize>],
    local_subagents: Option<&BTreeMap<String, u32>>,
    residuals: &[ChildCounts],
) {
    let mut has_active = vec![false; sessions.len()];
    for (i, s) in sessions.iter().enumerate() {
        if parent_idx[i].is_some() && active_descendant(s) {
            mark_chain(i, false, parent_idx, &mut has_active);
        }
        if let Some(subs_map) = local_subagents
            && s.machine.is_none()
            && is_agent_live(s)
            && subs_map.get(&s.id).copied().unwrap_or(0) > 0
        {
            mark_chain(i, true, parent_idx, &mut has_active);
        }
        if residuals[i].running > 0 || residuals[i].needs_you > 0 {
            mark_chain(i, true, parent_idx, &mut has_active);
        }
    }
    for (i, s) in sessions.iter_mut().enumerate() {
        s.attention.waiting_for_children = has_active[i] && own_at_rest(s);
    }
}

#[cfg(test)]
#[path = "child_waits_tests.rs"]
mod tests;
