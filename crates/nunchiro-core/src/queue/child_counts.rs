//! Summary descendant counts (`children` and `by_machine`) computed per snapshot.
use crate::api::{ChildCounts, Session, SessionState};
use crate::chat::kids::{KidState, Kids};
use crate::queue::Kind;
use crate::team::turnover::Turnover;
use std::collections::{BTreeMap, HashMap};

pub(super) const MAX_DEPTH: usize = 16;

/// Whether a session's agent process is currently live (running and not exited into a leftover shell).
pub(crate) fn is_agent_live(s: &Session) -> bool {
    s.state == SessionState::Running && !s.agent_ended
}

/// Counts running provider-native subagents folded from a transcript or ACP `subagent_update`.
pub(crate) fn running_subagents(kids: &Kids) -> u32 {
    kids.kids
        .iter()
        .filter(|k| {
            k.state == KidState::Working || (k.state == KidState::Unknown && k.started_at.is_some())
        })
        .count() as u32
}

/// Classifies one child session into its mutually exclusive summary bucket, or `None` when finished/closed.
pub(crate) fn classify_child(s: &Session) -> Option<ChildCounts> {
    if s.state == SessionState::Closed {
        return None;
    }
    let live = is_agent_live(s);
    let has_ask = s
        .pending
        .iter()
        .any(|d| !matches!(d.kind, Kind::Stale | Kind::Background));
    let turnover_failed = matches!(s.turnover, Some(Turnover::Failed { .. }));
    if has_ask || (live && (s.attention.waiting || s.limit.is_some() || turnover_failed)) {
        return Some(ChildCounts {
            running: 0,
            needs_you: 1,
            failed: 0,
        });
    }
    if s.state == SessionState::Failed
        || s.attention.failed
        || s.problem.is_some()
        || (live && (s.attention.input_blocked || s.attention.stuck))
    {
        return Some(ChildCounts {
            running: 0,
            needs_you: 0,
            failed: 1,
        });
    }
    if live {
        return Some(ChildCounts {
            running: 1,
            needs_you: 0,
            failed: 0,
        });
    }
    None
}

fn add_to_chain(
    start: usize,
    include_self: bool,
    machine: &str,
    delta: ChildCounts,
    parent_idx: &[Option<usize>],
    totals: &mut [ChildCounts],
    per_machine: &mut [BTreeMap<String, ChildCounts>],
) {
    if delta.is_empty() {
        return;
    }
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
        totals[idx].add(delta);
        per_machine[idx]
            .entry(machine.to_string())
            .or_default()
            .add(delta);
        cur = parent_idx[idx];
    }
}

fn resolve_parents(
    sessions: &[Session],
    remote_parents: &BTreeMap<String, String>,
) -> Vec<Option<usize>> {
    let mut id_to_idx: HashMap<&str, usize> = HashMap::with_capacity(sessions.len());
    for (i, s) in sessions.iter().enumerate() {
        id_to_idx.insert(s.id.as_str(), i);
    }
    for (i, s) in sessions.iter().enumerate() {
        for old in &s.resumed_from {
            id_to_idx.entry(old.as_str()).or_insert(i);
        }
    }
    sessions
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let pid = s
                .parent
                .as_deref()
                .or_else(|| remote_parents.get(&s.id).map(String::as_str))?;
            let p = *id_to_idx.get(pid)?;
            (p != i && sessions[p].state != SessionState::Closed).then_some(p)
        })
        .collect()
}

/// Extracts residual provider-native subagent counts already stored in `s.children`
/// (either from the local snapshot pass or from a remote peer snapshot) without double-counting
/// child rows already present in `sessions`.
fn compute_residuals(
    sessions: &[Session],
    parent_idx: &[Option<usize>],
    include_local: bool,
) -> Vec<ChildCounts> {
    let mut direct_child_reported = vec![ChildCounts::default(); sessions.len()];
    for (i, s) in sessions.iter().enumerate() {
        if let Some(p) = parent_idx[i]
            && (sessions[p].machine == s.machine || sessions[p].machine.is_some())
        {
            if let Some(own) = classify_child(s) {
                direct_child_reported[p].add(own);
            }
            if let Some(rep) = s.children {
                direct_child_reported[p].add(rep);
            }
        }
    }
    sessions
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if (include_local || s.machine.is_some())
                && let Some(rep) = s.children
            {
                rep.saturating_sub(direct_child_reported[i])
            } else {
                ChildCounts::default()
            }
        })
        .collect()
}

fn populate_inner(
    sessions: &mut [Session],
    local_label: &str,
    local_subagents: Option<&BTreeMap<String, u32>>,
    remote_parents: &BTreeMap<String, String>,
) {
    let n = sessions.len();
    if n == 0 {
        return;
    }
    let parent_idx = resolve_parents(sessions, remote_parents);
    let residuals = compute_residuals(sessions, &parent_idx, local_subagents.is_none());
    let mut totals = vec![ChildCounts::default(); n];
    let mut per_machine: Vec<BTreeMap<String, ChildCounts>> = vec![BTreeMap::new(); n];
    for (i, s) in sessions.iter().enumerate() {
        let machine = s.machine.as_deref().unwrap_or(local_label);
        if parent_idx[i].is_some()
            && let Some(delta) = classify_child(s)
        {
            add_to_chain(
                i,
                false,
                machine,
                delta,
                &parent_idx,
                &mut totals,
                &mut per_machine,
            );
        }
        if let Some(subs_map) = local_subagents
            && s.machine.is_none()
            && is_agent_live(s)
            && let Some(&subs) = subs_map.get(&s.id)
            && subs > 0
        {
            let delta = ChildCounts {
                running: subs,
                needs_you: 0,
                failed: 0,
            };
            add_to_chain(
                i,
                true,
                machine,
                delta,
                &parent_idx,
                &mut totals,
                &mut per_machine,
            );
        }
        if !residuals[i].is_empty() {
            add_to_chain(
                i,
                true,
                machine,
                residuals[i],
                &parent_idx,
                &mut totals,
                &mut per_machine,
            );
        }
    }
    for (i, s) in sessions.iter_mut().enumerate() {
        if totals[i].is_empty() {
            s.children = None;
            s.by_machine = None;
        } else {
            s.children = Some(totals[i]);
            s.by_machine = Some(std::mem::take(&mut per_machine[i]));
        }
    }
    super::child_waits::mark(sessions, &parent_idx, local_subagents, &residuals);
}

/// Computes `children` and `by_machine` for a snapshot given explicit local subagent counts.
pub(crate) fn populate(
    sessions: &mut [Session],
    local_label: &str,
    local_subagents: &BTreeMap<String, u32>,
    remote_parents: &BTreeMap<String, String>,
) {
    populate_inner(sessions, local_label, Some(local_subagents), remote_parents);
}

/// Recomputes `children` and `by_machine` after remote rows are merged into a local snapshot,
/// preserving both local and remote provider-native subagent residuals without double counting.
pub(crate) fn recompute_after_remote_merge<'a>(
    sessions: &mut [Session],
    local_label: &str,
    remote_parents: impl IntoIterator<Item = (&'a str, &'a str)>,
) {
    let map: BTreeMap<String, String> = remote_parents
        .into_iter()
        .map(|(child, parent)| (child.to_string(), parent.to_string()))
        .collect();
    populate_inner(sessions, local_label, None, &map);
}

#[cfg(test)]
#[path = "child_counts_tests.rs"]
mod tests;
