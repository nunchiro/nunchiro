//! Where a handoff between agents goes and how it finishes (`handoff_send` is in handoff_acp.rs).
use super::*;
/// The model and effort a hand-off asks its target to start on; neither: the target's last-run ones.
pub(crate) type Pick<'a> = (Option<&'a str>, Option<&'a str>);

/// True when `actual` satisfies every explicit part of a hand-off's recorded `pick`.
pub(super) fn pick_matches(
    (pick_model, pick_effort): &(Option<String>, Option<String>),
    (actual_model, actual_effort): (Option<&str>, Option<&str>),
) -> bool {
    pick_model
        .as_deref()
        .is_none_or(|m| actual_model == Some(m))
        && pick_effort
            .as_deref()
            .is_none_or(|e| actual_effort == Some(e))
}

/// Refuses a model/effort switch when a queued non-ACP hand-off row on `entry` requires another
/// model or effort than the switch's effective target.
pub(super) fn check_switch_against_handoffs(
    entry: &Entry,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    if entry.delivery.handoff_picks.is_empty() {
        return Ok(());
    }
    let target = match entry.meta.kind {
        AgentKind::Claude => {
            let eff = if effort.is_some() || entry.meta.model.as_deref() != model {
                effort
            } else {
                entry.meta.effort.as_deref()
            };
            (model, eff)
        }
        _ => (model, effort),
    };
    let conflict = entry.meta.send_queue.iter().any(|s| {
        matches!(s.status.as_str(), "queued" | "attempting")
            && entry
                .delivery
                .handoff_picks
                .get(&s.id)
                .is_some_and(|pick| !pick_matches(pick, target))
    });
    if conflict {
        return Err(
            "a queued hand-off requires another model or thinking level; wait for it or cancel it first"
                .into(),
        );
    }
    Ok(())
}
/// A hand-off target's name in its errors.
fn who(to: AgentKind, acp_agent: Option<&str>) -> String {
    acp_agent.map_or_else(
        || crate::pressure::kind_name(to).into(),
        crate::acp::label_of,
    )
}
/// The model and effort a new or resumed target starts on: the pick, else the ones `ran` had (an ACP agent's own).
fn start_pick(pick: Pick, acp: bool, ran: Option<&Session>) -> (Option<String>, Option<String>) {
    if pick != (None, None) {
        return (pick.0.map(String::from), pick.1.map(String::from));
    }
    ran.filter(|_| !acp)
        .map_or((None, None), |m| (m.model.clone(), m.effort.clone()))
}
/// A target that runs keeps its model, as a just-started Claude refuses a later switch: each picked part must be what
/// it runs on, or (for an ACP agent) what a start or a model switch that still runs sets it to. With a switch
/// that waits for the turn's end, or one that restarts a terminal seat and moves its rows to the new one, neither what
/// it runs on nor what it will run on is sure, so no pick is taken.
fn running_pick(entry: &Entry, pick: Pick) -> Result<(), String> {
    let meta = &entry.meta;
    let (runs, setting) = match &entry.acp {
        Some(acp) => acp.heading(),
        None => ((meta.model.as_deref(), meta.effort.as_deref()), false),
    };
    let waits = entry.switch.is_some()
        || (entry.delivery.next_switch.as_ref()).is_some_and(|n| n.is_active())
            && !(entry.acp.as_ref()).is_some_and(|acp| acp.switch_in_flight());
    let fits = (pick.0.is_none() || pick.0 == runs.0) && (pick.1.is_none() || pick.1 == runs.1);
    if pick == (None, None) || fits && !waits {
        return Ok(());
    }
    let who = who(meta.kind, meta.acp_agent.as_deref());
    if setting || waits {
        return Err(format!("{who} is still switching, try again in a moment"));
    }
    Err(format!(
        "{who} already runs in this conversation on its own model; change it there, or hand off without picking one"
    ))
}
impl Sessions {
    /// v2-3a: what the handoff header and paths need from a session.
    pub(crate) fn handoff_meta(&mut self, id: &str) -> Result<(AgentKind, PathBuf), String> {
        let meta = &self.entry(id)?.meta;
        Ok((meta.kind, meta.cwd.clone()))
    }
    /// v2-3b: where a handoff from `from` to `to` goes: the conversation's newest session of `to` when it runs (reused,
    /// same id) or can resume (resumed, not duplicated), else a new one in `from`'s folder with the model, effort and
    /// account `to` last ran with. Changes nothing; `handoff_finish` records the conversation once the target exists.
    /// A `pick` (checked by `check_pick`) replaces the model and effort of a new or resumed target; a running
    /// one keeps its own, so a different pick is refused.
    #[cfg(test)]
    pub(crate) fn handoff_target(
        &mut self,
        from: &str,
        to: AgentKind,
        acp_agent: Option<&str>,
        pick: Pick,
    ) -> Result<(String, Result<String, Box<Launch>>), String> {
        let all = crate::ledger::Ledger::open(&self.home).list()?;
        handoff_target_for_item(self, from, to, acp_agent, pick, false, &all)
    }
    /// A hand-off's pick is one `to` offers: Claude's and Codex's models and levels with the owner's own ids
    /// (`check_stored_model`, the model chip's list), an ACP agent's as it last reported them (the shared listing).
    /// Anything else refuses the hand-off, so no unlisted text reaches an agent's command line or its config.
    fn check_pick(&self, to: AgentKind, acp_agent: Option<&str>, pick: Pick) -> Result<(), String> {
        let who = who(to, acp_agent);
        let Some(name) = acp_agent.filter(|_| to == AgentKind::Acp) else {
            return self
                .check_stored_model(to, pick.0, pick.1)
                .map_err(|e| format!("hand off to {who}: {e}"));
        };
        let (models, efforts) = crate::acp::reported(self.home(), name);
        for (value, listed, what) in [
            (pick.0, models, "model"),
            (pick.1, efforts, "thinking level"),
        ] {
            if value.is_some_and(|v| !listed.iter().any(|m| m.value == v)) {
                return Err(format!("hand off to {who}: it does not offer that {what}"));
            }
        }
        Ok(())
    }
    /// A hand-off's text to an ACP agent waits as a row of its own, tied to its pick and any strict
    /// permission ceiling, before anything the agent sent is read: a pick or permission mode that fails,
    /// however fast, then stops this row (`Acp::judge`).
    fn queue_handoff(
        &mut self,
        id: &str,
        text: String,
        (model, effort): Pick,
        strict_ceiling: Option<crate::api::CanonicalMode>,
    ) -> Result<crate::delivery::Send, String> {
        let send = self.begin_send("user", id, text, vec![], true, "queued")?;
        if let Some(acp) = self.entry(id)?.acp.as_mut() {
            let part = |p: Option<&str>| p.map(String::from);
            acp.hold_handoff(send.id.clone(), part(model), part(effort), strict_ceiling);
        }
        Ok(send)
    }
    /// The written marks of `from` go to `target` directly before the text, which tells what `from` read. What refuses
    /// the text comes first, in the order of `send_inner`: a target that gets no text gets no mark.
    fn mark_handoff(&mut self, from: &str, target: &str) -> Result<(), String> {
        let terminal = self.entry(target)?.acp.is_none();
        if terminal {
            self.refresh()?;
            self.observe()?;
        }
        if !self.entry(target)?.agent_live() || self.close_hold.handoff_stopping.contains(target) {
            return Err("agent is not running".into());
        }
        if terminal {
            super::send::all_read(self, target)?;
        }
        if crate::delivery::blocked(&self.queue.items_of(target)) {
            return Err("agent_blocked".into());
        }
        super::memory::keep_outside(self, from, target)
    }
    /// v2-3b: both sessions join the conversation, then `text` goes to `target` as one user message through the
    /// delivery path (queued until the agent is at its prompt). An ACP target takes it only on `pick` and
    /// `strict_ceiling` (`queue_handoff`), a terminal that `ran` already only within that ceiling (`next_row`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handoff_finish(
        &mut self,
        from: &str,
        target: &str,
        conversation: &str,
        text: String,
        pick: Pick,
        strict_ceiling: Option<crate::api::CanonicalMode>,
        ran: bool,
    ) -> Response {
        for id in [from, target] {
            if let Some(entry) = self.entries.get_mut(id) {
                entry.meta.conversation = Some(conversation.into());
            }
        }
        let seat = self.entry(from)?.meta.role_skills.clone();
        role_skills::follow(self, seat, target);
        self.save()?;
        self.mark_handoff(from, target)?;
        let send = if self.entry(target)?.acp.is_some() {
            self.queue_handoff(target, text, pick, strict_ceiling)?
        } else {
            // It always waits as a row first, with its limits: the delivery compares them directly before it writes.
            crate::delivery::check_text(self.entry(target)?.meta.kind, &text)?;
            let send = self.begin_send("user", target, text, vec![], true, "queued")?;
            if pick != (None, None)
                && let Some(entry) = self.entries.get_mut(target)
                && entry.meta.send_queue.iter().any(|s| s.id == send.id)
            {
                entry.delivery.handoff_picks.insert(
                    send.id.clone(),
                    (pick.0.map(String::from), pick.1.map(String::from)),
                );
            }
            if let Some(most) = strict_ceiling.filter(|_| ran) {
                let row = (crate::caps::canonical::to_choice(most), false);
                self.send_meta.handoffs.insert(send.id.clone(), row);
            }
            send
        };
        // The other agent has the work now: the old one keeps no app.
        super::hands_steer::release(&mut self.queue, from);
        super::hands_steer::steered(self, target, crate::hands::steer::Steer::OwnerPrompt);
        let meta = self.entry(target)?.meta.clone();
        Ok(Reply::Switched {
            session: self.snapshot_session(&meta),
            send,
        })
    }
}

pub(super) fn handoff_target_for_item(
    sessions: &mut Sessions,
    from: &str,
    to: AgentKind,
    acp_agent: Option<&str>,
    pick: Pick,
    same_cwd_only: bool,
    all: &[crate::ledger::Task],
) -> Result<(String, Result<String, Box<Launch>>), String> {
    // The modes that the hand-off compares are the ones that the screens show now.
    sessions.refresh()?;
    sessions.observe()?;
    let meta = sessions.entry(from)?.meta.clone();
    // A Home-locked seat is not handed off to an unlocked target that would receive its transcript.
    if meta.home_lock {
        return Err("the chief of staff's seat is not handed off in v1".into());
    }
    // V2-4b: a hand-off to an ACP agent names its `agents.toml` entry (the start checks it is approved); no other
    // target takes a name. Handing from one ACP agent to another is a switch.
    match (to, acp_agent) {
        (AgentKind::Acp, Some(name)) if !name.is_empty() => {}
        (AgentKind::Acp, _) => return Err("hand off to an ACP agent by name".into()),
        (_, Some(_)) => return Err("only a hand-off to an ACP agent names an agent".into()),
        _ => {}
    }
    let same = to == meta.kind && (to != AgentKind::Acp || acp_agent == meta.acp_agent.as_deref());
    if same || to == AgentKind::Shell || meta.kind == AgentKind::Shell {
        return Err("hand off to another agent: Claude, Codex or an ACP agent".into());
    }
    if same_cwd_only && !meta.cwd.is_dir() {
        return Err("not a folder".into());
    }
    sessions.check_pick(to, acp_agent, pick)?;
    // An ACP session takes its agent's name only: no account, and a model and effort only when picked.
    let (args, acp) = match acp_agent {
        Some(name) => (vec![name.to_string()], true),
        None => (vec![], false),
    };
    let conversation = match meta.conversation.clone() {
        Some(c) => c,
        None => store::new_id()?,
    };
    let newest = |e: &&Entry| {
        let a = sessions.queue.attention(&e.meta.id);
        (a.last_activity, a.completion_seq)
    };
    let earlier = sessions
        .entries
        .values()
        .filter(|e| {
            e.meta.kind == to
                && e.meta.conversation.as_ref() == Some(&conversation)
                && (!acp || e.meta.acp_agent.as_deref() == acp_agent)
                && (!same_cwd_only || e.meta.cwd == meta.cwd)
        })
        .max_by_key(newest);
    if let Some(e) = earlier {
        if e.meta.state == SessionState::Running && (e.pty.is_some() || e.acp.is_some()) {
            running_pick(e, pick)?;
            return Ok((conversation, Ok(e.meta.id.clone())));
        }
        // A Claude conversation exists on disk only after its first finished turn (`--resume` fails before).
        if let Some(resume) = e.meta.agent_session_id.clone().filter(|_| {
            to != AgentKind::Claude || sessions.queue.attention(&e.meta.id).completion_seq > 0
        }) {
            let (model, effort) = start_pick(pick, acp, Some(&e.meta));
            let start = StartSession {
                kind: to,
                project: e.meta.project.clone(),
                worktree: false,
                label: e.meta.label.clone(),
                args,
                model,
                effort,
                resume: Some(resume),
                account: None, // a resume keeps the account it ran on,
                permission_mode: None,
            };
            let mut launch = handoff_launch_from_meta(
                sessions,
                start,
                &meta,
                e.meta.reach.is_none_or(|r| r.hands),
                all,
                true,
            )?;
            launch.goes_on_from(sessions, &e.meta.id, false);
            return Ok((conversation, Err(Box::new(launch))));
        }
    }
    let last = sessions
        .entries
        .values()
        .filter(|e| e.meta.kind == to)
        .max_by_key(newest)
        .map(|e| e.meta.clone());
    let (model, effort) = start_pick(pick, acp, last.as_ref());
    let start = StartSession {
        kind: to,
        project: meta.project.clone(),
        worktree: false,
        label: meta.label.clone(),
        args,
        model,
        effort,
        resume: None,
        account: last.and_then(|m| m.account).filter(|_| !acp),
        permission_mode: None,
    };
    let mut launch = handoff_launch_from_meta(sessions, start, &meta, true, all, true)?;
    // The same folder or worktree as the session handed off from.
    launch.resume_cwd = Some(meta.cwd.clone()).filter(|c| c.is_dir());
    Ok((conversation, Err(Box::new(launch))))
}

pub(super) fn source_is_read_only(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    id: &str,
) -> bool {
    sessions.launched_read_only(id)
        || sessions
            .entries
            .get(id)
            .is_some_and(|e| e.readonly_sandbox.is_some())
        || all
            .iter()
            .any(|t| t.closed.is_none() && t.seats.iter().any(|s| s.session == id && !s.writes))
}

pub(super) fn level_rank(level: crate::team::Level) -> u8 {
    match level {
        crate::team::Level::Light => 0,
        crate::team::Level::Standard => 1,
        crate::team::Level::Deep => 2,
    }
}

pub(super) fn clamped_level(
    source: Option<crate::team::Level>,
    target: Option<crate::team::Level>,
) -> Option<crate::team::Level> {
    match (source, target) {
        (Some(s), Some(t)) => Some(if level_rank(s) <= level_rank(t) { s } else { t }),
        (Some(s), None) => Some(s),
        (None, t) => t,
    }
}

fn clamp_permission_choice(slot: PermissionChoice, next: PermissionChoice) -> PermissionChoice {
    crate::caps::meet(slot, next)
}

pub(super) fn machine_access_to_choice(access: crate::machines::MachineAccess) -> PermissionChoice {
    match access {
        crate::machines::MachineAccess::ApprovalRequired => PermissionChoice::Ask,
        crate::machines::MachineAccess::AutoAcceptEdits => PermissionChoice::AcceptEdits,
        crate::machines::MachineAccess::Auto => PermissionChoice::Auto,
        crate::machines::MachineAccess::FullAccess => PermissionChoice::FullAccess,
    }
}

fn entry_stated_permission_choice(entry: &Entry) -> Option<PermissionChoice> {
    if let Some(mode) = entry
        .meta
        .ran_mode
        .as_deref()
        .or(entry.meta.permission_mode.as_deref())
        .filter(|mode| *mode != "own")
    {
        return Some(crate::caps::ran_choice(Some(mode)));
    }
    let perms = &entry.permission;
    if perms.is_empty() {
        return None;
    }
    if perms.iter().any(|a| {
        a == crate::agent_permission::START_IN_SKIP || a == crate::agent_permission::CODEX_BYPASS
    }) {
        return Some(PermissionChoice::FullAccess);
    }
    if perms.windows(2).any(|w| {
        matches!(
            w[0].as_str(),
            "--permission-mode" | "-s" | "--sandbox" | "-a" | "--ask-for-approval"
        ) && matches!(
            w[1].as_str(),
            "default" | "plan" | "read-only" | "on-request"
        )
    }) {
        return Some(PermissionChoice::Ask);
    }
    if perms
        .windows(2)
        .any(|w| w[0] == "--permission-mode" && w[1] == "acceptEdits")
    {
        return Some(PermissionChoice::AcceptEdits);
    }
    if perms
        .windows(2)
        .any(|w| w[0] == "--permission-mode" && w[1] == "auto")
        || perms.iter().any(|a| a == "--full-auto")
    {
        return Some(PermissionChoice::Auto);
    }
    None
}

/// The mode in which `entry` runs now: what Claude's footer shows or an ACP agent reports. Codex shows none, so there the
/// words of its start count; Ask only when the core wrote them. A start for another model or account keeps those words and
/// names no `ran_mode`. None when nobody can tell: also when a setting of the user decides (`EntryDelivery::user_mode`).
fn real_mode(entry: &Entry) -> Option<PermissionChoice> {
    let meta = &entry.meta;
    if meta.kind != AgentKind::Codex {
        return entry.observer.mode;
    }
    let asks = |word: &String| word == "-a" || word.starts_with("approvals_reviewer=");
    let by_core = meta.ran_mode.is_some() || entry.permission.iter().any(asks);
    let stated = (meta.start_mode).filter(|mode| by_core || *mode != PermissionChoice::Ask);
    (entry.delivery.user_mode.or(stated)).filter(|mode| *mode != PermissionChoice::Own)
}

/// The state of a new run, with the mode that words of the `user`, typed or approved, can give Codex beside those of the
/// core: Full access for a bypass in any form, Own for a profile or a setting, which nobody can tell. None when they ask
/// for no more: the words of an Ask and a read-only sandbox, which the core writes too.
pub(super) fn codex_delivery(row: &Session, user: &[String]) -> EntryDelivery {
    let user = super::launch::before_prompt(row.kind, user);
    let bypass = crate::caps::names_bypass(user).map(|_| PermissionChoice::FullAccess);
    let most = row.start_mode.unwrap_or(PermissionChoice::Ask);
    let other = super::start::limit::names_above(row.kind, user, most);
    let mode = bypass.or(other.map(|_| PermissionChoice::Own));
    EntryDelivery {
        user_mode: mode.filter(|_| row.kind == AgentKind::Codex),
        ..Default::default()
    }
}

/// The one question of each hand-off to a session that runs: may it do more now than `most`? One whose mode nobody can
/// tell counts as Full access. Its role, its parent and its project do not count: they do not hold what it does itself.
pub(super) fn may_more(entry: &Entry, most: PermissionChoice) -> bool {
    let mode = real_mode(entry).unwrap_or(PermissionChoice::FullAccess);
    crate::caps::rank(mode) > crate::caps::rank(most)
}

/// The session `id` may do more now than the hand-off `send` that waits for it allows. With only the Enter missing, the row
/// goes back into the queue and waits there (`next_row`): with an Enter pending the window could not lower the mode.
pub(super) fn rose(sessions: &Sessions, id: &str, send: &str) -> bool {
    let most = sessions.send_meta.handoffs.get(send);
    most.zip(sessions.entries.get(id))
        .is_some_and(|((most, _), entry)| may_more(entry, *most))
}

/// The most that a running session may do to get the work of `from`: Ask when nobody can tell the mode of `from`. A new
/// session starts by `source_permission_ceiling`.
fn giver_ceiling(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
) -> Result<PermissionChoice, String> {
    // A bypass of the user lifts a giver only when all words of its start name Full access: Codex may not take it.
    let full = |e: &Entry| e.meta.start_mode == Some(PermissionChoice::FullAccess);
    let entry = (sessions.entries.get(from)).filter(|e| e.delivery.user_mode.is_none() || full(e));
    let mode = entry.and_then(real_mode);
    let cap = source_permission_ceiling(sessions, all, from)?;
    Ok(clamp_permission_choice(
        cap,
        mode.unwrap_or(PermissionChoice::Ask),
    ))
}

/// The most a new session may take from its giver. An unknown mode permits at most Auto.
pub(super) fn source_permission_ceiling(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    id: &str,
) -> Result<PermissionChoice, String> {
    start_ceiling(sessions, all, id, None)
}

/// Lowers `cap` to the modes that the words of this start name.
fn limit_of_words(
    entry: &Entry,
    stated: Option<PermissionChoice>,
    mut cap: PermissionChoice,
) -> PermissionChoice {
    if let Some(choice) = stated {
        cap = clamp_permission_choice(cap, choice);
    }
    // Codex shows no mode: `start_mode` is what the words of this start name, also after a new start of the core.
    if entry.meta.kind == AgentKind::Codex
        && let Some(start) = (entry.meta.start_mode).filter(|mode| *mode != PermissionChoice::Own)
    {
        cap = clamp_permission_choice(cap, start);
    }
    if let (None, Some(args)) = (entry.observer.mode, &entry.launch) {
        // Only a named footer establishes dontAsk. Keep the typed limits beside it.
        let mut words = super::launch::before_prompt(entry.meta.kind, args).to_vec();
        if entry.meta.kind == AgentKind::Claude {
            crate::caps::strip_bypass(&mut words, PermissionChoice::Auto);
        }
        if let Some(typed) = crate::caps::stated_mode(entry.meta.kind, &[&words]) {
            cap = clamp_permission_choice(cap, typed);
        }
    }
    cap
}

fn start_ceiling(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    id: &str,
    user_target: Option<AgentKind>,
) -> Result<PermissionChoice, String> {
    let entry = sessions.entries.get(id).ok_or("session not found")?;
    let stated = entry_stated_permission_choice(entry);
    let full = entry.meta.start_mode == Some(PermissionChoice::FullAccess);
    let leads = || {
        let ledger = crate::ledger::Ledger::open(&sessions.home).load_snapshot();
        let linked = entry.linked.as_deref();
        super::seats::is_project_lead(sessions, id, &entry.meta.project, linked, &ledger)
    };
    let mode = if entry.meta.kind == AgentKind::Claude
        && entry.meta.start_mode == Some(PermissionChoice::Ask)
        && entry.observer.mode.is_none()
    {
        // Both a named dontAsk and an unreadable footer leave Ask in the row.
        Some(super::start::limit::unnamed(sessions, id, false))
    } else if entry.delivery.user_mode.is_some() && !full
        || entry.meta.kind == AgentKind::Codex && entry.meta.ran_mode.as_deref() == Some("own")
    {
        None
    } else if !entry.agent_live() {
        let (next, start) = (entry.meta.next_mode, entry.meta.start_mode);
        // With a mode of its own in the row, `start_mode` is the one it was in; `next_mode` can be the higher choice.
        // Project answers can also leave a continuation choice on an ACP row with no stored mode.
        let held = start.filter(|mode| {
            entry.meta.ran_mode.is_some()
                || (entry.meta.kind == AgentKind::Acp
                    && *mode == PermissionChoice::Ask
                    && next == Some(PermissionChoice::Auto)
                    && super::memory::seat_marked_outside(&sessions.home, &entry.meta).is_some())
        });
        next.into_iter()
            .chain(held)
            .reduce(clamp_permission_choice)
            .or(start)
            .or(stated)
    } else if user_target == Some(AgentKind::Codex)
        && entry.meta.kind == AgentKind::Claude
        && full
        && entry.observer.mode.is_none()
        && !entry.observer.dont_ask
        && super::settings::allow_full_access(&sessions.settings, &sessions.home)
        && leads()
    {
        Some(PermissionChoice::FullAccess)
    } else if entry.meta.kind == AgentKind::Codex && entry.meta.start_mode.is_none() {
        stated
    } else {
        real_mode(entry)
    };
    let mut cap = crate::caps::resolve(
        mode.unwrap_or(PermissionChoice::Auto),
        Some(PermissionChoice::Auto),
    );
    if let Some(access) = entry.meta.machine_access {
        cap = clamp_permission_choice(cap, machine_access_to_choice(access));
    }
    if source_is_read_only(sessions, all, id) {
        cap = clamp_permission_choice(cap, PermissionChoice::Ask);
    }
    if entry.bypass_disabled {
        cap = clamp_permission_choice(cap, PermissionChoice::Auto);
    }
    cap = limit_of_words(entry, stated, cap);
    if let Some(strict) = entry
        .acp
        .as_ref()
        .and_then(crate::acp::Acp::strict_mode_ceiling)
    {
        cap = clamp_permission_choice(cap, crate::caps::canonical::to_choice(strict));
    }
    let open_seat = all.iter().find_map(|t| {
        t.closed
            .is_none()
            .then(|| t.seats.iter().find(|s| s.session == id).map(|s| (t, s)))
            .flatten()
    });
    if open_seat.is_some()
        || entry.meta.parent.is_some()
        || entry.meta.no_mcp
        || entry.meta.schedule.is_some()
    {
        let place_path = open_seat
            .map(|(t, _)| t.place.as_path())
            .unwrap_or(entry.meta.project.as_path());
        let place = crate::ledger::Ledger::open(&sessions.home).try_place(place_path)?;
        let above = super::start::limit::under_of(sessions, &entry.meta);
        let parent_choice = above.map(|line| super::start::limit::limit_of(sessions, &line));
        let seat_cap = crate::caps::session_ceiling(&place.seats, false, parent_choice);
        cap = clamp_permission_choice(cap, seat_cap);
        if let Some((_, seat)) = open_seat {
            if !seat.writes {
                cap = clamp_permission_choice(cap, PermissionChoice::Ask);
            } else {
                cap = clamp_permission_choice(cap, crate::caps::of_seat(seat, &place).permission);
            }
        }
    }
    Ok(cap)
}

pub(super) fn apply_handoff_clamped_permission(
    sessions: &Sessions,
    launch: &mut Launch,
    source_ro: bool,
    ceiling: PermissionChoice,
) {
    let stored = sessions
        .settings
        .features
        .get(crate::agent_permission::FEATURE_KEY);
    // A fresh start reads Own during preparation. An explicit mode here would replace it.
    // A resumed session keeps its previous mode instead.
    if !source_ro
        && launch.start.resume.is_none()
        && let Some(agent) = crate::agent_permission::agent_key(launch.start.kind)
        && crate::agent_permission::stored_choice(stored, agent) == PermissionChoice::Own
    {
        launch.limit.cap = crate::caps::meet(launch.limit.cap, ceiling);
        return;
    }
    match launch.start.kind {
        AgentKind::Claude => {
            let effective = if source_ro {
                PermissionChoice::Ask
            } else {
                let target_stored = crate::agent_permission::stored_choice(stored, "claude");
                if target_stored == PermissionChoice::Own {
                    ceiling
                } else {
                    crate::caps::meet(target_stored, ceiling)
                }
            };
            let limits = crate::agent_permission::ClaudeLimits {
                bypass_disabled: true,
                ..Default::default()
            };
            launch.permission = crate::agent_permission::launch_args(
                AgentKind::Claude,
                effective,
                &launch.start.args,
                false,
                limits,
            );
            launch.ran_mode =
                crate::agent_permission::claude_start_mode(&launch.permission).map(String::from);
            launch.bypass_disabled = true;
        }
        AgentKind::Codex => {
            if source_ro {
                launch.permission = vec![
                    "-a".into(),
                    "on-request".into(),
                    "-s".into(),
                    "read-only".into(),
                ];
                launch.ran_mode = Some("ask".into());
            } else {
                let target_stored = crate::agent_permission::stored_choice(stored, "codex");
                let effective = if target_stored == PermissionChoice::Own {
                    ceiling
                } else {
                    crate::caps::meet(target_stored, ceiling)
                };
                launch.permission = crate::agent_permission::launch_args(
                    AgentKind::Codex,
                    effective,
                    &launch.start.args,
                    false,
                    Default::default(),
                );
                launch.ran_mode =
                    crate::agent_permission::codex_mode(effective, &launch.start.args)
                        .map(String::from);
            }
        }
        AgentKind::Acp => {
            if let Some(acp_name) = launch.start.args.first().map(String::as_str) {
                let effective = if source_ro {
                    PermissionChoice::Ask
                } else {
                    let target_stored =
                        crate::agent_permission::starting_acp_choice(stored, acp_name);
                    if target_stored == PermissionChoice::Own {
                        ceiling
                    } else {
                        crate::caps::meet(target_stored, ceiling)
                    }
                };
                let supports_skip =
                    crate::acp::supports_skip_permissions_for_name(&sessions.home, acp_name);
                launch.permission =
                    crate::agent_permission::acp_launch_args(effective, &[], supports_skip);
                launch.ran_mode =
                    crate::agent_permission::acp_mode_name(effective).map(String::from);
                launch.strict_acp_mode_ceiling = crate::caps::canonical::from_choice(effective)
                    .filter(|m| !matches!(m, crate::api::CanonicalMode::FullAccess));
            }
        }
        AgentKind::Shell => {}
    }
}

pub(super) fn handoff_launch_from_meta(
    sessions: &Sessions,
    mut start: StartSession,
    meta: &Session,
    allow_carried_hands: bool,
    all: &[crate::ledger::Task],
    user: bool,
) -> Result<Launch, String> {
    let source_ro = source_is_read_only(sessions, all, &meta.id);
    if source_ro {
        match start.kind {
            AgentKind::Claude => {
                if !crate::caps::launched_read_only(AgentKind::Claude, &start.args) {
                    let mut args = crate::caps::read_only_args(AgentKind::Claude);
                    args.extend(start.args);
                    start.args = args;
                }
            }
            AgentKind::Codex => {
                if !crate::caps::launched_read_only(AgentKind::Codex, &start.args) {
                    let mut args = vec!["--sandbox".into(), "read-only".into()];
                    args.extend(start.args);
                    start.args = args;
                }
            }
            AgentKind::Acp | AgentKind::Shell => {}
        }
    }
    let ceiling = start_ceiling(sessions, all, &meta.id, user.then_some(start.kind))?;
    let clamped_local =
        source_ro || crate::caps::rank(ceiling) < crate::caps::rank(PermissionChoice::FullAccess);
    let mut launch = sessions
        .launch(start)
        .with_inherited_machine_cap(meta.machine_access);
    if !clamped_local {
        launch = launch.owner_start();
    }
    launch.read_only |= source_ro;
    if clamped_local {
        apply_handoff_clamped_permission(sessions, &mut launch, source_ro, ceiling);
    }
    launch.teammate = meta.teammate.clone();
    if launch.teammate.is_some() {
        launch.grants_bot = launch.teammate.clone();
    }
    launch.origin = meta.token_origin.clone();
    super::start::carry_grants_from_meta(sessions, &mut launch, meta);
    if let Some(own) = &meta.effective_grants {
        super::start::merge_parent_grants(&mut launch.parent_grants, own.clone());
        launch.handoff_skills_cap = Some(own.skills.clone());
    }
    launch.no_mcp |= meta.no_mcp;
    launch.hands_requested = false;
    launch.hands_carried |= meta.reach.is_some_and(|r| r.hands) && allow_carried_hands;
    launch.follow(sessions, &meta.id);
    launch.limit.after = Some(meta.id.clone());
    Ok(launch)
}

/// Returns the open Work Item when `from` is a writer seat on it (live or stopped).
pub(super) fn item_writer_task(
    all: &[crate::ledger::Task],
    from: &str,
) -> Option<crate::ledger::Task> {
    all.iter()
        .find(|t| t.closed.is_none() && t.seats.iter().any(|s| s.session == from && s.writes))
        .cloned()
}

/// Refuses a live item writer hand-off while `from` is mid-turn, switching modes/models,
/// has queued/submitting prompts, or is waiting on any session or owner decision.
pub(super) fn check_handoff_source_idle(sessions: &Sessions, from: &str) -> Result<(), String> {
    if sessions.walk_hold(from) {
        return Err(MODE_BUSY.into());
    }
    let entry = sessions.entries.get(from).ok_or("session not found")?;
    if entry.switch.is_some()
        || entry
            .delivery
            .next_switch
            .as_ref()
            .is_some_and(|n| n.is_active())
    {
        return Err("a model switch is already running for this session".into());
    }
    if entry.delivery.pending_enter.is_some() || !entry.meta.send_queue.is_empty() {
        return Err("a prompt is being submitted; switch when it is idle".into());
    }
    let session_items = sessions.queue.items_of(from);
    let blocked_owner = sessions
        .queue
        .owner_items()
        .iter()
        .any(|i| i.session_id == from && i.actionable)
        || session_items
            .iter()
            .any(|i| i.kind == crate::queue::Kind::Owner && i.actionable);
    if crate::delivery::blocked(&session_items) || blocked_owner {
        return Err("answer the waiting decision first".into());
    }
    if sessions.attention_of(from).working
        || entry.acp.as_ref().is_some_and(crate::acp::Acp::prompting)
    {
        return Err("the agent is working; switch when it is idle".into());
    }
    Ok(())
}

/// Returns true when any explicit ACP CLI flag in `args` would exceed `ceiling` (failing closed on unknown `--mode`).
fn acp_args_exceed_ceiling(args: &[String], ceiling: PermissionChoice) -> bool {
    if crate::caps::rank(ceiling) >= crate::caps::rank(PermissionChoice::FullAccess) {
        return false;
    }
    if crate::caps::names_bypass(args).is_some()
        || crate::agent_permission::names(args, crate::agent_permission::START_IN_SKIP)
        || crate::caps::names_widening(AgentKind::Acp, ceiling, args).is_some()
    {
        return true;
    }
    args.last().is_some_and(|a| {
        a.trim()
            .trim_matches(['"', '\''])
            .eq_ignore_ascii_case("--mode")
    })
}

/// Ensures an ACP hand-off target's effective and fixed `agents.toml` modes do not exceed `from`'s ceiling.
pub(super) fn check_acp_handoff_permission_ceiling(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    launch: &Launch,
) -> Result<(), String> {
    let ceiling = source_permission_ceiling(sessions, all, from)?;
    if crate::caps::rank(ceiling) >= crate::caps::rank(PermissionChoice::FullAccess) {
        return Ok(());
    }
    let deny = || {
        Err("caps_escalation_denied: the fixed permission mode of this agent is above the mode of the source".into())
    };
    if launch.ran_mode.as_deref().is_none_or(|m| {
        crate::caps::rank(crate::caps::ran_choice(Some(m))) > crate::caps::rank(ceiling)
    }) {
        return deny();
    }
    if acp_args_exceed_ceiling(&launch.permission, ceiling) {
        return deny();
    }
    if let Some(acp_name) = launch.start.args.first().map(String::as_str)
        && let Some(entry) = crate::acp::config::load(&sessions.home)?
            .into_iter()
            .find(|e| e.name == acp_name)
        && acp_args_exceed_ceiling(&entry.args, ceiling)
    {
        return deny();
    }
    Ok(())
}

fn grants_exceed(
    target: &crate::api::EffectiveGrants,
    ceiling: &crate::api::EffectiveGrants,
) -> bool {
    (target.home_connectors && !ceiling.home_connectors)
        || (ceiling.native_mcp == crate::api::NativeMcp::Off
            && target.native_mcp != crate::api::NativeMcp::Off)
        || target
            .mcp_servers
            .iter()
            .any(|s| !ceiling.mcp_servers.contains(s))
        || target.skills.iter().any(|s| !ceiling.skills.contains(s))
}

/// Strict canonical permission ceiling derived from `from` (`None` when unclamped `FullAccess`), for a target that `ran`
/// already or a new one.
pub(super) fn source_strict_ceiling(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    ran: bool,
) -> Result<Option<crate::api::CanonicalMode>, String> {
    let cap = match ran {
        true => giver_ceiling(sessions, all, from)?,
        false => source_permission_ceiling(sessions, all, from)?,
    };
    if crate::caps::rank(cap) >= crate::caps::rank(PermissionChoice::FullAccess) {
        return Ok(None);
    }
    Ok(crate::caps::canonical::from_choice(cap)
        .filter(|m| !matches!(m, crate::api::CanonicalMode::FullAccess)))
}

/// Reads the raw/unresolved `native_mcp` setting from `team/<bot>/grants.json` for `launch`
/// so an unenforceable `Off` restriction on an unproved non-Home ACP runtime is never silently
/// flattened to `Inherit` during authority revalidation.
pub(super) fn raw_target_bot_native_mcp(
    home: &Path,
    launch: &Launch,
) -> Result<Option<crate::api::NativeMcp>, String> {
    let Some(bid) = launch.teammate.as_deref().or(launch.grants_bot.as_deref()) else {
        return Ok(None);
    };
    Ok(crate::team::grants::load(home, bid)?.and_then(|g| g.native_mcp))
}

/// Ensures a prepared hand-off launch (PTY or ACP) never widens `from`'s `effective_grants`
/// or exceeds the target's currently resolved policy/grants/skills on disk.
pub(super) fn check_handoff_launch_grants(
    sessions: &Sessions,
    from: &str,
    launch: &Launch,
) -> Result<(), String> {
    let from_meta = &sessions.entries.get(from).ok_or("session not found")?.meta;
    let raw_native_mcp = raw_target_bot_native_mcp(&sessions.home, launch)?;
    if let Some(tg) = &launch.effective_grants {
        if let Some(fg) = &from_meta.effective_grants
            && grants_exceed(tg, fg)
        {
            return Err(
                "caps_escalation_denied: target session grants exceed source grants".into(),
            );
        }
        let (current_target, _) = launch.resolve_launch_grants_with(&sessions.settings, false)?;
        if grants_exceed(tg, &current_target)
            || (raw_native_mcp == Some(crate::api::NativeMcp::Off)
                && tg.native_mcp != crate::api::NativeMcp::Off)
        {
            return Err(
                "caps_escalation_denied: target session grants exceed current target policy".into(),
            );
        }
    }
    Ok(())
}

/// Validates every target start precondition before stopping `from` (and again after `from` exits).
pub(super) fn precheck_handoff_launch(
    sessions: &mut Sessions,
    from: &str,
    task: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    launch: &Launch,
    replacing: Option<&str>,
) -> Result<(), String> {
    if let Some(resume) = &launch.start.resume
        && sessions
            .entries
            .values()
            .any(|entry| entry.meta.side_chat && entry.meta.owns_agent_session_id(resume))
    {
        return Err("Side chat is temporary; open a new side chat".into());
    }
    sessions.start_checks(launch)?;
    super::start::check_home_lock_present(&sessions.home, launch)?;
    sessions.derive_start_reach(launch, Some(from))?;
    check_handoff_launch_grants(sessions, from, launch)?;
    if launch.start.kind == AgentKind::Acp {
        // After the stop a mode that went down lowers the start (`Launch::settled`).
        if replacing.is_some() {
            check_acp_handoff_permission_ceiling(sessions, all, from, launch)?;
        }
        super::handoff_acp::precheck_acp_handoff(sessions, from, launch)?;
    } else {
        super::start::admit_pty(sessions, replacing)?;
    }
    if launch.start.resume.is_some() {
        precheck_handoff_resume(sessions, &launch.start, &launch.project, replacing)?;
    }
    let in_task = (task.clone(), launch.cwd.clone());
    sessions.check_launch_checkout(all, launch, Some(&in_task), None, replacing)?;
    let live_other = |s: &str| replacing != Some(s) && sessions.seat_now(s).live;
    crate::ledger::one_writer(task, &live_other)?;
    crate::ledger::under_limit(all, &task.place, &live_other, &|_| None)?;
    super::memory::keep_outside(sessions, from, &launch.id)
}

fn precheck_handoff_resume(
    sessions: &mut Sessions,
    start: &StartSession,
    project: &Path,
    replacing: Option<&str>,
) -> Result<(), String> {
    let prior = sessions.prior_runs(start, project);
    let ledger = crate::ledger::Ledger::open(&sessions.home);
    let held =
        prior.iter().any(|id| sessions.launched_read_only(id)) || ledger.seats_read_only(&prior)?;
    if held
        && start.kind == AgentKind::Codex
        && !crate::caps::codex_sandbox_stays_read_only(&start.args)
    {
        return Err("read-only session cannot use writable sandbox flags".into());
    }
    let back = crate::caps::read_only_args(start.kind);
    let put_back =
        held && !back.is_empty() && !crate::caps::launched_read_only(start.kind, &start.args);
    let read_only = held || put_back || crate::caps::launched_read_only(start.kind, &start.args);
    let live = |s: &str| replacing != Some(s) && sessions.seat_now(s).live;
    if let Err(e) = ledger.resume_free(&prior, &live, read_only) {
        sessions.writer_refused(project, &e);
        return Err(e);
    }
    Ok(())
}

fn web_within(target: crate::caps::WebReach, source: crate::caps::WebReach) -> bool {
    use crate::caps::WebReach;
    match (target, source) {
        (WebReach::None, _) => true,
        (WebReach::Sealed, WebReach::Sealed | WebReach::Named(_)) => true,
        (WebReach::Named(a), WebReach::Named(b)) => a == b,
        _ => false,
    }
}

/// The mode part of `check_existing_authority`: `existing` may do no more than `from`. Each refusal is a line in the log.
fn check_mode(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    existing: &str,
) -> Result<(), String> {
    let target = sessions.entries.get(existing).ok_or("session not found")?;
    let most = giver_ceiling(sessions, all, from)?;
    if !may_more(target, most) {
        return Ok(());
    }
    let mode = real_mode(target);
    eprintln!(
        "hand-off {from} to {existing}: refused, it runs in {mode:?}, its giver may do {most:?}"
    );
    Err(if mode.is_some() {
        "caps_escalation_denied: target session has broader permissions than the source".into()
    } else {
        "caps_escalation_denied: the permission mode of the target session cannot be read, so it counts as broader than the source".into()
    })
}

fn check_target_acp_native_mcp(sessions: &Sessions, target_entry: &Entry) -> Result<(), String> {
    if target_entry.meta.kind == AgentKind::Acp
        && let Some(bid) = target_entry
            .meta
            .teammate
            .as_deref()
            .or(target_entry.meta.grants_bot.as_deref())
        && crate::team::grants::load(&sessions.home, bid)?.and_then(|g| g.native_mcp)
            == Some(crate::api::NativeMcp::Off)
        && target_entry
            .meta
            .effective_grants
            .as_ref()
            .is_none_or(|g| g.native_mcp != crate::api::NativeMcp::Off)
    {
        return Err(
            "caps_escalation_denied: target session grants exceed current target policy".into(),
        );
    }
    Ok(())
}

/// Authority check for `board next`: reuses manual hand-off's `real_mode` and `check_existing_authority`.
/// When a Lead session released the task, that session must still run and still lead `place`.
pub(super) fn check_next_authority(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    place: &Path,
    rule: &crate::ledger::Place,
    giver: Option<&str>,
    builder: &str,
) -> Result<(), String> {
    let target = sessions.entries.get(builder).ok_or("session not found")?;
    let place_ceil = crate::caps::ceiling(&rule.seats);
    if may_more(target, place_ceil) {
        if real_mode(target).is_none() {
            return Err("caps_escalation_denied: the permission mode of the target session cannot be read, so it counts as broader than allowed".into());
        }
        return Err(format!(
            "caps_escalation_denied: target session has broader permissions than this project allows ({})",
            crate::caps::name(place_ceil)
        ));
    }
    match giver {
        Some(from) => {
            let live = sessions.entries.get(from).is_some_and(Entry::agent_live);
            let caller = crate::grants::Caller {
                id: from.into(),
                project: place.to_path_buf(),
            };
            let leads = live
                && !sessions.is_remote_session(from)
                && sessions.check_depth(from).is_ok()
                && sessions.session_depth(from) < 2
                && sessions
                    .task_caller(Some(&caller), Some(place))
                    .is_ok_and(|w| w.decides && w.place.as_deref() == Some(place));
            if !leads {
                return Err(
                    "the Lead that released this task no longer runs or no longer leads this project; release it again"
                        .into(),
                );
            }
            check_existing_authority(sessions, all, from, builder)
        }
        None => check_target_acp_native_mcp(sessions, target),
    }
}

/// The same for a hand-off to a session that runs. A Codex session that may write does more than a chat in Plan, which
/// counts as Ask in `check_mode`. Its sandbox is fixed at its start, so the hand-off is refused.
pub(super) fn check_running_target(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    existing: &str,
) -> Result<(), String> {
    let plans = |id: &str| {
        let row = sessions.entries.get(id);
        row.and_then(|e| super::start::limit::named_last(sessions, &e.meta))
            == Some(crate::api::CanonicalMode::Plan)
    };
    let codex = (sessions.entries.get(existing)).is_some_and(|e| e.meta.kind == AgentKind::Codex);
    if codex && plans(from) && !plans(existing) && !source_is_read_only(sessions, all, existing) {
        return Err(
            "caps_escalation_denied: target session has broader permissions than the source".into(),
        );
    }
    check_existing_authority(sessions, all, from, existing)
}

/// Ensures an existing live target session does not hold broader authority than `from`.
pub(super) fn check_existing_authority(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    existing: &str,
) -> Result<(), String> {
    let from_entry = sessions.entries.get(from).ok_or("session not found")?;
    let target_entry = sessions.entries.get(existing).ok_or("session not found")?;
    let from_ro = source_is_read_only(sessions, all, from);
    let target_ro = source_is_read_only(sessions, all, existing);
    if from_ro && !target_ro {
        return Err(
            "caps_escalation_denied: cannot hand off a read-only session to a writable session"
                .into(),
        );
    }
    if from_entry.readonly_sandbox.is_some() && target_entry.readonly_sandbox.is_none() {
        return Err(
            "caps_escalation_denied: target session lacks the source's read-only sandbox".into(),
        );
    }
    if from_entry.meta.no_mcp && !target_entry.meta.no_mcp {
        return Err(
            "caps_escalation_denied: target session has broader MCP access than the source".into(),
        );
    }
    check_mode(sessions, all, from, existing)?;
    check_target_acp_native_mcp(sessions, target_entry)?;
    if let Some(fg) = &from_entry.meta.effective_grants {
        match &target_entry.meta.effective_grants {
            None => {
                if fg.native_mcp == crate::api::NativeMcp::Off || !fg.home_connectors {
                    return Err(
                        "caps_escalation_denied: target session grants exceed source grants".into(),
                    );
                }
            }
            Some(tg) => {
                if (tg.home_connectors && !fg.home_connectors)
                    || (fg.native_mcp == crate::api::NativeMcp::Off
                        && tg.native_mcp != crate::api::NativeMcp::Off)
                    || tg.mcp_servers.iter().any(|s| !fg.mcp_servers.contains(s))
                {
                    return Err(
                        "caps_escalation_denied: target session grants exceed source grants".into(),
                    );
                }
            }
        }
    }
    if let Some(fr) = from_entry.meta.reach {
        let tr = target_entry.meta.reach.unwrap_or(crate::caps::Reach {
            private: !target_entry.meta.no_mcp,
            web: crate::caps::WebReach::None,
            hands: false,
        });
        if (tr.private && !fr.private) || (tr.hands && !fr.hands) || !web_within(tr.web, fr.web) {
            return Err("caps_escalation_denied: target session reach exceeds source reach".into());
        }
    }
    if let (Some(fl), Some(tl)) = (from_entry.meta.level, target_entry.meta.level)
        && level_rank(tl) > level_rank(fl)
    {
        return Err("caps_escalation_denied: target session level exceeds source level".into());
    }
    Ok(())
}

pub(super) fn precheck_handoff_existing(
    sessions: &Sessions,
    from: &str,
    task: &crate::ledger::Task,
    all: &[crate::ledger::Task],
    existing: &str,
    replacing: Option<&str>,
) -> Result<(), String> {
    let target_entry = sessions
        .entries
        .get(existing)
        .filter(|e| e.agent_live())
        .ok_or("agent is not running")?;
    if crate::delivery::blocked(&sessions.queue.items_of(existing)) {
        return Err("agent_blocked".into());
    }
    // Never hand off a writer seat to a read-only target or a non-writing (e.g., reviewer) seat on an item.
    if source_is_read_only(sessions, all, existing)
        || task
            .seats
            .iter()
            .any(|s| s.session == existing && !s.writes)
    {
        return Err(
            "caps_escalation_denied: cannot hand off a writer seat to a read-only or reviewer session"
                .into(),
        );
    }
    check_running_target(sessions, all, from, existing)?;
    // K4 checkout exclusivity for the existing target (using cached keys; never spawns git under lock).
    if !target_entry.meta.home_lock
        && !crate::home_lock::in_home(&sessions.home, &target_entry.meta.cwd)
    {
        let candidate = target_entry
            .checkout_key
            .clone()
            .unwrap_or_else(|| (target_entry.meta.cwd.clone(), target_entry.meta.cwd.clone()));
        let mut except = vec![existing.to_string()];
        if let Some(old) = replacing {
            except.push(old.to_string());
        }
        let seat_keys = sessions.live_writer_keys(&except);
        let worktree_keys: BTreeMap<PathBuf, crate::ledger::CheckoutKey> = all
            .iter()
            .filter(|t| t.closed.is_none())
            .flat_map(|t| t.worktrees.iter())
            .map(|wt| (wt.clone(), (wt.clone(), wt.clone())))
            .collect();
        let live_for_checkout =
            |s: &str| s != existing && replacing != Some(s) && sessions.seat_now(s).live;
        crate::ledger::check_checkout_conflict(
            all,
            &candidate,
            &live_for_checkout,
            &worktree_keys,
            &seat_keys,
        )?;
    }
    let live_other = |s: &str| s != existing && replacing != Some(s) && sessions.seat_now(s).live;
    crate::ledger::one_writer(task, &live_other)?;
    crate::ledger::under_limit(all, &task.place, &live_other, &|_| None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadOnlySandboxKey {
    checkout: PathBuf,
    git_dirs: Vec<PathBuf>,
    cargo_target_dir: Option<PathBuf>,
    agent_config_dirs: Vec<PathBuf>,
    core_sock: Option<PathBuf>,
    nunchiro_home: Option<PathBuf>,
    home_writable: Vec<PathBuf>,
}

impl From<&crate::sandbox::ReadOnlyCheckout> for ReadOnlySandboxKey {
    fn from(s: &crate::sandbox::ReadOnlyCheckout) -> Self {
        Self {
            checkout: s.checkout.clone(),
            git_dirs: s.git_dirs.clone(),
            cargo_target_dir: s.cargo_target_dir.clone(),
            agent_config_dirs: s.agent_config_dirs.clone(),
            core_sock: s.core_sock.clone(),
            nunchiro_home: s.nunchiro_home.clone(),
            home_writable: s.home_writable.clone(),
        }
    }
}

/// Authority snapshot captured from the source session and unplanned launch before `Launch::prepare()`,
/// and re-checked in `same_start` before stopping and before spawning so tightened authority never
/// reuses a stale broader prepared launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HandoffAuthority {
    pub(super) permission_ceiling: PermissionChoice,
    allow_full_access: bool,
    target_stored_permission: PermissionChoice,
    pub(super) clamped_permission: Vec<String>,
    pub(super) clamped_ran_mode: Option<String>,
    pub(super) strict_acp_mode_ceiling: Option<crate::api::CanonicalMode>,
    owner: bool,
    machine: Option<crate::machines::MachineAccess>,
    inherited_machine_cap: Option<crate::machines::MachineAccess>,
    read_only: bool,
    readonly_sandbox: Option<ReadOnlySandboxKey>,
    seatbelt_enabled: bool,
    no_mcp: bool,
    home_lock: bool,
    teammate: Option<String>,
    grants_bot: Option<String>,
    origin: Option<String>,
    parent_grants: Option<crate::api::EffectiveGrants>,
    handoff_skills_cap: Option<Vec<String>>,
    source_effective_grants: Option<crate::api::EffectiveGrants>,
    target_effective_grants: crate::api::EffectiveGrants,
    target_bot_native_mcp: Option<crate::api::NativeMcp>,
    target_bot_reach: Option<crate::caps::Reach>,
    hands_requested: bool,
    hands_carried: bool,
    resume_cwd: Option<PathBuf>,
    source_level: Option<crate::team::Level>,
}

pub(super) struct PlannedLaunch {
    pub(super) launch: Launch,
    pub(super) authority: HandoffAuthority,
}

pub(super) fn handoff_authority(
    sessions: &Sessions,
    all: &[crate::ledger::Task],
    from: &str,
    launch: &Launch,
) -> Result<HandoffAuthority, String> {
    let permission_ceiling = start_ceiling(sessions, all, from, Some(launch.start.kind))?;
    let allow_full_access = super::settings::allow_full_access(&sessions.settings, &sessions.home);
    let stored = sessions
        .settings
        .features
        .get(crate::agent_permission::FEATURE_KEY);
    let target_stored_permission = match launch.start.kind {
        AgentKind::Claude => crate::agent_permission::stored_choice(stored, "claude"),
        AgentKind::Codex => crate::agent_permission::stored_choice(stored, "codex"),
        AgentKind::Acp => launch
            .start
            .args
            .first()
            .map_or(PermissionChoice::Own, |n| {
                crate::agent_permission::starting_acp_choice(stored, n)
            }),
        AgentKind::Shell => PermissionChoice::Own,
    };
    let (target_effective_grants, _) =
        launch.resolve_launch_grants_with(&sessions.settings, false)?;
    let target_bot_native_mcp = raw_target_bot_native_mcp(&sessions.home, launch)?;
    let target_bot_reach = launch
        .teammate
        .as_deref()
        .or(launch.grants_bot.as_deref())
        .map(|bid| crate::team::reach::load(&sessions.home, bid))
        .transpose()?
        .flatten();
    let from_entry = sessions.entries.get(from).ok_or("session not found")?;
    Ok(HandoffAuthority {
        permission_ceiling,
        allow_full_access,
        target_stored_permission,
        clamped_permission: launch.permission.clone(),
        clamped_ran_mode: launch.ran_mode.clone(),
        strict_acp_mode_ceiling: launch.strict_acp_mode_ceiling,
        owner: launch.owner,
        machine: launch.machine,
        inherited_machine_cap: launch.inherited_machine_cap,
        read_only: launch.read_only,
        readonly_sandbox: from_entry
            .readonly_sandbox
            .as_ref()
            .map(ReadOnlySandboxKey::from),
        seatbelt_enabled: crate::sandbox::seatbelt_enabled(&sessions.settings.features),
        no_mcp: launch.no_mcp,
        home_lock: launch.home_lock,
        teammate: launch.teammate.clone(),
        grants_bot: launch.grants_bot.clone(),
        origin: launch.origin.clone(),
        parent_grants: launch.parent_grants.clone(),
        handoff_skills_cap: launch.handoff_skills_cap.clone(),
        source_effective_grants: from_entry.meta.effective_grants.clone(),
        target_effective_grants,
        target_bot_native_mcp,
        target_bot_reach,
        hands_requested: launch.hands_requested,
        hands_carried: launch.hands_carried,
        resume_cwd: launch.resume_cwd.clone(),
        source_level: from_entry.meta.level,
    })
}

/// Ticket 39: whether a prepared hand-off launch starts what is decided now: every field the start uses (a field
/// added to `StartSession` fails to compile here until it is compared) plus the full authority snapshot.
pub(super) fn same_start(
    a: &StartSession,
    a_auth: &HandoffAuthority,
    b: &StartSession,
    b_auth: &HandoffAuthority,
) -> bool {
    let StartSession {
        kind,
        project,
        worktree,
        label,
        args,
        model,
        effort,
        resume,
        account,
        permission_mode,
    } = a;
    (
        kind,
        project,
        worktree,
        label,
        args,
        model,
        effort,
        resume,
        account,
        permission_mode,
    ) == (
        &b.kind,
        &b.project,
        &b.worktree,
        &b.label,
        &b.args,
        &b.model,
        &b.effort,
        &b.resume,
        &b.account,
        &b.permission_mode,
    ) && a_auth == b_auth
}

pub(super) fn parse_handoff_req(
    request: &ChatReq,
) -> Result<(&str, AgentKind, Option<&str>, Pick<'_>, String), String> {
    let ChatReq::HandoffSend {
        from,
        to,
        text,
        acp_agent,
        model,
        effort,
    } = request
    else {
        return Err("not a hand-off".into());
    };
    let (to, acp_agent) = (*to, acp_agent.as_deref());
    let pick = (model.as_deref(), effort.as_deref());
    let text = crate::chat::handoff::outgoing(text);
    if text.trim().is_empty() {
        return Err("nothing to send".into());
    }
    crate::delivery::check_text(to, &text)?;
    Ok((from.as_str(), to, acp_agent, pick, text))
}

/// Preparation clears stale modes on resume. A fresh hand-off still needs the
/// source clamp for the final permission check unless preparation chose a mode.
pub(crate) fn prepare_hand_launch(launch: Launch) -> Result<Launch, String> {
    let clamped_ran_mode = (!launch.owner).then(|| launch.ran_mode.clone()).flatten();
    let mut prepared = launch.prepare()?;
    if prepared.ran_mode.is_none() {
        prepared.ran_mode = clamped_ran_mode;
    }
    Ok(prepared)
}

pub(super) fn prepare_planned_handoff(
    target: Result<String, Box<PlannedLaunch>>,
) -> Result<Option<PlannedLaunch>, String> {
    match target {
        Ok(_) => Ok(None),
        Err(planned) => {
            let PlannedLaunch { launch, authority } = *planned;
            // A new seat for the handoff waits under memory pressure as the window's start (a resume never does).
            let who = crate::pressure::Who::Window;
            crate::pressure::check_start(&launch.start, who, false, "handoff")?;
            let prepared = prepare_hand_launch(launch)?;
            Ok(Some(PlannedLaunch {
                launch: prepared,
                authority,
            }))
        }
    }
}

pub(crate) fn record_handoff_failure(
    ledger: &crate::ledger::Ledger,
    task_id: &str,
    place: &Path,
    from: &str,
    reason: &str,
) {
    let now = queue::now_ms();
    let note = format!("hand-off from {from} stopped prior writer and failed: {reason}");
    if let Err(e) = ledger.change_task_with_wakes(task_id, |t, _| {
        t.history.push(crate::ledger::ItemEvent {
            at: now,
            kind: "handoff_failed".into(),
            note: note.clone(),
        });
        if t.history.len() > 64 {
            let drop_n = t.history.len() - 64;
            t.history.drain(0..drop_n);
        }
        t.updated = now;
        t.bump_seq();
        Ok(true)
    }) {
        crate::digest::faults::record(
            ledger.home(),
            crate::digest::faults::Place::Tasks,
            format_args!("handoff failure event not recorded for task {task_id}: {e}"),
        );
    }
    crate::events::tasks(place);
}

pub(super) fn wait_pid_exited(
    pid: u32,
    started: Option<u64>,
    bound: std::time::Duration,
    #[cfg(test)] on_wait: &mut dyn FnMut(),
) -> bool {
    #[cfg(test)]
    on_wait();
    let until = std::time::Instant::now() + bound;
    while crate::peer::running_since(pid, started) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    !crate::peer::running_since(pid, started)
}

pub(super) fn group_esrch(pgid: i32) -> bool {
    (unsafe { libc::kill(-pgid, 0) } == -1)
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

pub(super) fn wait_group_exited(
    pid: u32,
    bound: std::time::Duration,
    #[cfg(test)] on_wait: &mut dyn FnMut(),
) -> bool {
    #[cfg(test)]
    on_wait();
    let Ok(pgid) = i32::try_from(pid) else {
        return false;
    };
    if pgid <= 0 {
        return false;
    }
    if group_esrch(pgid) {
        return true;
    }
    let until = std::time::Instant::now() + bound;
    while std::time::Instant::now() < until {
        if group_esrch(pgid) || crate::holder::local::group_live(pgid) == Some(false) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    group_esrch(pgid) || crate::holder::local::group_live(pgid) == Some(false)
}
