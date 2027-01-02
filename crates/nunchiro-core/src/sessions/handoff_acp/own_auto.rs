//! Launch and live-seat eligibility for the per-project Antigravity own-Auto setting.
use crate::acp::{antigravity_runtime as rt, own_auto};
use crate::api::{
    AgentKind, CanonicalMode, PermissionChoice, Reply, Response, Session, SessionState,
};
use crate::sessions::{Entry, Launch, Sessions, model_mode, refresh, seats, settings};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn cap_ok(cap: PermissionChoice) -> bool {
    crate::caps::rank(crate::caps::resolve(cap, None)).unwrap_or(0)
        >= crate::acp::modes::mode_rank(CanonicalMode::Auto)
}

fn project_ok(
    s: &Sessions,
    project: &Path,
    cwd: &Path,
    linked: Option<&Path>,
    cap: PermissionChoice,
) -> bool {
    cap_ok(cap)
        && own_auto::project_enabled(
            s.settings.features.get(own_auto::FEATURE_KEY),
            project,
            linked,
        )
        && refresh::acp_auto_allow(&s.settings, &s.home, project, linked)
        && !crate::home_lock::in_home(&s.home, cwd)
        && rt::is_approved_managed_entry(&s.home)
}

pub(in crate::sessions) fn launch_ok(
    s: &Sessions,
    launch: &Launch,
    proof: &crate::approval::AgentProof,
    links: &super::start::limit::Links,
    cap: PermissionChoice,
) -> bool {
    let linked = settings::linked_worktree::linked_parent(&s.home, &launch.project);
    let entry = proof.entry();
    let cmd = &entry.command;
    let resolved = crate::acp::found(cmd);
    let parent = links.0.as_deref();
    let lead_parent = parent.is_some_and(|p| {
        let ledger = crate::ledger::Ledger::open(&s.home).load_snapshot();
        seats::is_project_lead(s, p, &launch.project, linked.as_deref(), &ledger)
    });
    let parent_bot = parent.and_then(|id| s.entries.get(id)?.meta.teammate.as_ref());
    if !(launch.own_auto_fresh
        && project_ok(s, &launch.project, &launch.cwd, linked.as_deref(), cap)
        && rt::is_managed_entry(&s.home, entry)
        && resolved
            .as_deref()
            .is_some_and(|p| rt::supports_own_auto(&s.home, cmd, p))
        && !launch
            .permission
            .iter()
            .any(|a| a == crate::agent_permission::START_IN_SKIP)
        && !launch.read_only
        && launch.teammate.is_none()
        && launch.hat.is_none()
        && launch.machine.is_none()
        && launch.inherited_machine_cap.is_none()
        && !launch.home_lock
        && launch.readonly_sandbox.is_none()
        && launch.daily_sandbox.is_none()
        && !launch.runtime.vaulted
        && launch.session_preset_mcp.is_empty()
        && launch.runtime.plan.as_ref().is_none_or(|plan| {
            lead_parent
                && parent_bot.is_some_and(|bot| Some(bot) == launch.grants_bot.as_ref())
                && plan.mounts.is_empty()
                && plan.suppressed.is_empty()
                && plan.codex_paths.is_empty()
                && plan.plugins.is_empty()
        })
        && (lead_parent || launch.runtime.row.is_some() || launch.routing.is_some()))
    {
        return false;
    }
    let Ok(mut env) = crate::acp::worker_env(&s.home, entry, resolved.as_deref()) else {
        return false;
    };
    env.extend(own_auto::push_block_env());
    own_auto::push_remotes_blocked(&launch.cwd, &env)
}

pub(in crate::sessions) fn seat_ok(
    s: &Sessions,
    meta: &Session,
    linked: Option<&Path>,
    ledger: &crate::ledger::LedgerSnapshot,
    cap: PermissionChoice,
    acp: &crate::acp::Acp,
) -> bool {
    let base = seats::base_place(s, linked.unwrap_or(&meta.project));
    let lead_parent = meta
        .parent
        .as_deref()
        .is_some_and(|p| seats::is_project_lead(s, p, &meta.project, linked, ledger));
    // A row inherited from a Lead bot alone does not establish a task assignment.
    let task_seat = (meta.skill_seat.is_some() && meta.grants_bot.is_none())
        || ledger
            .of_seat(&meta.id)
            .is_some_and(|t| seats::base_place(s, &t.place) == base);
    project_ok(s, &meta.project, &meta.cwd, linked, cap)
        && meta.acp_agent.as_deref() == Some("antigravity")
        && acp.own_auto_prepared()
        && meta.resumed_from.is_empty()
        && meta.owned_from.is_empty()
        && !acp.entry_has_fixed_mode()
        && !acp.spawned_with_skip()
        && !meta.read_only
        && !s.launched_read_only(&meta.id)
        && !ledger.seats_read_only(std::slice::from_ref(&meta.id))
        && meta.teammate.is_none()
        && meta
            .skill_seat
            .as_ref()
            .and_then(|seat| seat.hat.as_deref())
            .is_none()
        && !meta.side_chat
        && meta.schedule.is_none()
        && meta.machine.is_none()
        && meta.machine_access.is_none()
        && !meta.home_lock
        && !acp.skills_mounted
        && (lead_parent || task_seat)
        && !ledger.coordinates(&meta.id)
}

pub(in crate::sessions) fn arm(
    s: &mut Sessions,
    entry: &mut Entry,
    launched: bool,
    cap: PermissionChoice,
    start_cap: PermissionChoice,
) {
    // Read now: older records are only for the agents that run already, and give a new one no Auto.
    let ledger = std::sync::Arc::new(crate::ledger::Ledger::open(&s.home).load_snapshot());
    if !ledger.unreadable() {
        // For the first pass over this agent, which can be the one that cannot read.
        s.grants.ledger = Some(ledger.clone());
    }
    if !launched {
        return;
    }
    let cap = crate::caps::meet(cap, start_cap);
    let ok = entry.acp.as_ref().is_some_and(|acp| {
        acp.own_auto_prepared()
            && seat_ok(s, &entry.meta, entry.linked.as_deref(), &ledger, cap, acp)
    });
    if let Some(acp) = entry.acp.as_mut() {
        acp.arm_own_auto(ok);
    }
}

#[cfg(test)]
impl Sessions {
    /// `older`: the records read before stay known; else none were read.
    pub(crate) fn own_auto_after_arm(&mut self, id: &str, older: bool) -> bool {
        self.grants.ledger = self.grants.ledger.take().filter(|_| older);
        let mut entry = self.entries.remove(id).unwrap();
        arm(
            self,
            &mut entry,
            true,
            PermissionChoice::Auto,
            PermissionChoice::Auto,
        );
        let armed = entry.acp.as_ref().unwrap().own_auto_armed();
        self.entries.insert(id.into(), entry);
        armed
    }
}

pub(in crate::sessions) fn apply_live_acp_mode(
    s: &mut Sessions,
    id: &str,
    meta: &Session,
    canonical: CanonicalMode,
    ceiling: PermissionChoice,
) -> Response {
    let (sent_rpc, stop_own_auto, own_auto_frozen) = {
        let entry = s.entries.get_mut(id).ok_or("session not found")?;
        let acp = entry.acp.as_mut().ok_or("agent is not running")?;
        let sent_rpc = acp.start_live_mode_switch(canonical, ceiling)?;
        (sent_rpc, acp.take_own_auto_stop(), acp.own_auto_sent())
    };
    let ran_canon = meta
        .ran_mode
        .as_deref()
        .and_then(|r| crate::caps::canonical::from_native(AgentKind::Acp, r));
    let choice = crate::caps::canonical::to_choice(canonical);
    let previous = meta
        .next_mode
        .or_else(|| ran_canon.map(crate::caps::canonical::to_choice));
    let downgrade = previous.is_some_and(|old| crate::caps::rank(choice) < crate::caps::rank(old));
    let changed = ran_canon != Some(canonical) || meta.next_mode != Some(choice);
    // A downgrade limits this chat immediately, even on Own or when it stops the worker. Never save a pending raise.
    let store = changed && (downgrade || !sent_rpc && !own_auto_frozen && !stop_own_auto);
    if store {
        let entry = s.entries.get_mut(id).ok_or("session not found")?;
        entry.meta.ran_mode = Some(canonical.as_str().into());
        entry.meta.next_mode = Some(choice);
    }
    if stop_own_auto {
        refresh::stop_own_auto_entry(s, id);
    }
    s.changed();
    if store || stop_own_auto {
        s.save()?;
    }
    Ok(Reply::ModeUpdated {
        mode: canonical,
        live: true,
        applies_after_restart: false,
    })
}

pub(in crate::sessions) struct TickState {
    pub(in crate::sessions) allow_full: bool,
    pub(in crate::sessions) caps: BTreeMap<String, PermissionChoice>,
    pub(in crate::sessions) ledger: Option<std::sync::Arc<crate::ledger::LedgerSnapshot>>,
    pub(in crate::sessions) eligible: BTreeSet<String>,
    pub(in crate::sessions) stopped: bool,
}

/// The ledger for the agents that run now. While it cannot be read, their rights stay as last read: one failed read
/// (too many open files) would otherwise stop a worker in its own Auto for good.
fn last_read(s: &mut Sessions) -> std::sync::Arc<crate::ledger::LedgerSnapshot> {
    let now = crate::ledger::Ledger::open(&s.home).load_snapshot();
    match &s.grants.ledger {
        Some(last) if now.unreadable() => last.clone(),
        _ if now.unreadable() => now.into(),
        _ => s.grants.ledger.insert(now.into()).clone(),
    }
}

pub(in crate::sessions) fn begin_tick(
    sessions: &mut Sessions,
    acp_settled: &mut Vec<(String, bool)>,
) -> TickState {
    let live = |e: &&Entry| e.meta.state == SessionState::Running && e.acp.is_some();
    if !sessions.entries.values().any(|e| live(&e)) {
        sessions.grants.ledger = None;
        return TickState {
            allow_full: false,
            caps: BTreeMap::new(),
            ledger: None,
            eligible: BTreeSet::new(),
            stopped: false,
        };
    }
    let ledger = last_read(sessions);
    let (allow_full, caps, eligible) = {
        let live_acp: Vec<&Entry> = sessions.entries.values().filter(live).collect();
        let allow_full = settings::allow_full_access(&sessions.settings, &sessions.home);
        let (mut caps, mut eligible) = (BTreeMap::new(), BTreeSet::new());
        for e in live_acp {
            let cap = model_mode::acp_mode_ceiling_with(
                sessions, &ledger, &e.meta.id, &e.meta, allow_full,
            );
            if let Some(acp) = e.acp.as_ref().filter(|a| a.own_auto_armed())
                && seat_ok(sessions, &e.meta, e.linked.as_deref(), &ledger, cap, acp)
            {
                eligible.insert(e.meta.id.clone());
            }
            caps.insert(e.meta.id.clone(), cap);
        }
        (allow_full, caps, eligible)
    };
    let mut stopped = false;
    for entry in sessions.entries.values_mut() {
        if refresh::skip_refresh(&sessions.close_hold, entry) {
            continue;
        }
        let Some(acp) = entry.acp.as_mut().filter(|a| a.own_auto_armed()) else {
            continue;
        };
        let cap = refresh::acp_cap(&caps, &entry.meta.id, acp);
        let auto_rule = refresh::acp_auto_rule_with(
            &sessions.settings,
            &sessions.home,
            &entry.meta,
            entry.linked.as_deref(),
            cap,
            Some(&ledger),
        );
        acp.check_own_auto_right(eligible.contains(&entry.meta.id) && auto_rule);
        if acp.take_own_auto_stop() {
            entry.meta.problem = Some(crate::problems::own_auto_stopped());
            refresh::stop_acp_entry(
                entry,
                &sessions.home,
                &mut sessions.queue,
                acp_settled,
                SessionState::Failed,
            );
            stopped = true;
        }
    }
    TickState {
        allow_full,
        caps,
        ledger: Some(ledger),
        eligible,
        stopped,
    }
}
