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
    pub(crate) fn handoff_target(
        &mut self,
        from: &str,
        to: AgentKind,
        acp_agent: Option<&str>,
        pick: Pick,
    ) -> Result<(String, Result<String, Box<Launch>>), String> {
        let meta = self.entry(from)?.meta.clone();
        // Ticket 1002 lane 1 (Fable review R4): the target would be an unlocked Codex or ACP agent fed the locked seat's
        // transcript.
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
        let same =
            to == meta.kind && (to != AgentKind::Acp || acp_agent == meta.acp_agent.as_deref());
        if same || to == AgentKind::Shell || meta.kind == AgentKind::Shell {
            return Err("hand off to another agent: Claude, Codex or an ACP agent".into());
        }
        self.check_pick(to, acp_agent, pick)?;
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
            let a = self.queue.attention(&e.meta.id);
            (a.last_activity, a.completion_seq)
        };
        let earlier = self
            .entries
            .values()
            .filter(|e| {
                e.meta.kind == to
                    && e.meta.conversation.as_ref() == Some(&conversation)
                    && (!acp || e.meta.acp_agent.as_deref() == acp_agent)
            })
            .max_by_key(newest);
        if let Some(e) = earlier {
            if e.meta.state == SessionState::Running && (e.pty.is_some() || e.acp.is_some()) {
                running_pick(e, pick)?;
                return Ok((conversation, Ok(e.meta.id.clone())));
            }
            // A Claude conversation exists on disk only after its first finished turn (`--resume` fails before).
            if let Some(resume) = e.meta.agent_session_id.clone().filter(|_| {
                to != AgentKind::Claude || self.queue.attention(&e.meta.id).completion_seq > 0
            }) {
                let (model, effort) = start_pick(pick, acp, Some(&e.meta));
                let start = StartSession {
                    kind: to,
                    project: e.meta.project.clone(),
                    worktree: false,
                    label: e.meta.label.clone(),
                    args: args.clone(),
                    model,
                    effort,
                    resume: Some(resume),
                    account: None, // a resume keeps the account it ran on
                };
                let mut launch = self.launch(start).owner_start();
                launch.teammate = meta.teammate.clone();
                super::start::carry_grants_from_meta(self, &mut launch, &meta);
                launch.no_mcp |= meta.no_mcp;
                launch.hands_requested = false;
                launch.hands_carried |=
                    meta.reach.is_some_and(|r| r.hands) && e.meta.reach.is_none_or(|r| r.hands);
                return Ok((conversation, Err(Box::new(launch))));
            }
        }
        let last = self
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
        };
        let mut launch = self.launch(start).owner_start();
        launch.teammate = meta.teammate.clone();
        super::start::carry_grants_from_meta(self, &mut launch, &meta);
        launch.no_mcp |= meta.no_mcp;
        launch.hands_requested = false;
        launch.hands_carried |= meta.reach.is_some_and(|r| r.hands);
        // The same folder or worktree as the session handed off from.
        launch.resume_cwd = Some(meta.cwd.clone()).filter(|c| c.is_dir());
        Ok((conversation, Err(Box::new(launch))))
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
    /// A hand-off's text to an ACP agent waits as a row of its own, tied to its pick, before anything the
    /// agent sent is read: a pick or permission mode that fails, however fast, then stops this row (`Acp::judge`).
    fn queue_handoff(
        &mut self,
        id: &str,
        text: String,
        (model, effort): Pick,
    ) -> Result<crate::delivery::Send, String> {
        if !self.entry(id)?.agent_live() {
            return Err("agent is not running".into());
        }
        if crate::delivery::blocked(&self.queue.items_of(id)) {
            return Err("agent_blocked".into());
        }
        let send = self.begin_send("user", id, text, vec![], true, "queued")?;
        if let Some(acp) = self.entry(id)?.acp.as_mut() {
            let part = |p: Option<&str>| p.map(String::from);
            acp.hold_handoff(send.id.clone(), part(model), part(effort));
        }
        Ok(send)
    }
    /// v2-3b: both sessions join the conversation, then `text` goes to `target` as one user message through the
    /// delivery path (queued until the agent is at its prompt). An ACP target takes it only on `pick` (`queue_handoff`).
    pub(super) fn handoff_finish(
        &mut self,
        from: &str,
        target: &str,
        conversation: &str,
        text: String,
        pick: Pick,
    ) -> Response {
        for id in [from, target] {
            if let Some(entry) = self.entries.get_mut(id) {
                entry.meta.conversation = Some(conversation.into());
            }
        }
        self.save()?;
        let send = if self.entry(target)?.acp.is_some() {
            self.queue_handoff(target, text, pick)?
        } else if let Reply::Delivery { send } = self.send("user", target, text, vec![], true)? {
            if pick != (None, None)
                && let Some(entry) = self.entries.get_mut(target)
                && entry.meta.send_queue.iter().any(|s| s.id == send.id)
            {
                entry.delivery.handoff_picks.insert(
                    send.id.clone(),
                    (pick.0.map(String::from), pick.1.map(String::from)),
                );
            }
            send
        } else {
            return Err("handoff not sent".into());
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
