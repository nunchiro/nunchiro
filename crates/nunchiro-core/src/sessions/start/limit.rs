//! The highest mode that a start may have: the lowest mode of its lead and of each run above that one. A lead that was
//! resumed or replaced is found by the ids of its earlier runs.
use super::{Launch, Sessions, StartSession, mode_word};
use crate::api::{
    AgentKind, Lineage,
    PermissionChoice::{self, Ask, FullAccess},
    Session,
};
use crate::caps::{canonical, meet, rank};
use crate::home_lock::Mode;
use std::{collections::BTreeSet, fs};

/// Under the lock, before a start counts or runs: a run that limits it may have been lowered while it was prepared. A
/// launch that states no mode counts as Full access.
pub(in crate::sessions) fn check_starter(
    sessions: &Sessions,
    launch: &Launch,
) -> Result<(), String> {
    let cap = launch.limit.limit(sessions, &launch.start);
    let mode = match launch.start.kind {
        AgentKind::Acp => Some(launch.acp_ceiling()),
        _ => launch.stated_mode(),
    };
    if rank(mode.unwrap_or(FullAccess)) <= rank(cap)
        && names_above(launch.start.kind, &launch.start.args, cap).is_none()
    {
        return Ok(());
    }
    Err(format!(
        "the mode that limits this start went down to {} while it was prepared; try again",
        mode_word(cap)
    ))
}

/// The lowest mode of run `id` and of each run above it. Every row that stands for a run counts, so a replacement
/// that failed or closed never raises the limit. A run without a row and a mode that is not known count as Ask.
pub(in crate::sessions) fn limit_of(sessions: &Sessions, id: &str) -> PermissionChoice {
    let (mut cap, mut seen, mut todo) = (FullAccess, BTreeSet::new(), vec![id]);
    let closing = sessions.close_hold.closing.as_ref().map(|c| &c.entry.meta);
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let stands = |m: &&Session| {
            m.id == id
                || m.owned_from
                    .iter()
                    .chain(&m.lineage.replaced)
                    .any(|r| r == id)
        };
        let rows = sessions.entries.values().map(|e| &e.meta).chain(closing);
        let mut found = false;
        for meta in rows.filter(stands) {
            found = true;
            if meta.kind != AgentKind::Shell {
                cap = meet(cap, mode_now(sessions, meta));
            }
            todo.extend(lead_of(meta));
        }
        // A session on another Mac never has a row here.
        if !found && crate::machines::caller_lead_id(id).is_none() {
            return Ask;
        }
    }
    cap
}

/// The mode a run is in, Ask when it is not known. An ACP agent can change its own mode: the lower of the stored one
/// and the one its mode list shows counts (Auto while the core answers its questions, whatever it reports).
fn mode_now(sessions: &Sessions, meta: &Session) -> PermissionChoice {
    let stored = sessions.own_mode(&meta.id).unwrap_or(Ask);
    if sessions
        .entries
        .get(&meta.id)
        .is_none_or(|e| e.acp.is_none())
    {
        return stored;
    }
    let shown = sessions.snapshot_session(meta).canonical_mode;
    meet(stored, shown.map_or(Ask, canonical::to_choice))
}

/// What holds the mode of a start down.
pub(crate) struct Held {
    /// The session on this Mac that starts this one, or the lead it is started for. None when no session of this Mac
    /// starts it.
    pub(crate) starter: Option<String>,
    /// The session that asked for this start: the parent of the row from its first save.
    pub(in crate::sessions) caller: Option<String>,
    /// The session whose place this start takes.
    pub(in crate::sessions) follows: Option<String>,
    /// `follows` runs on beside this start: who names it is not held to this start.
    pub(in crate::sessions) beside: bool,
    /// Lowered in the lock that starts it, after what an ACP lead reported was read.
    pub(in crate::sessions) lowered: bool,
    /// The highest mode of this start. It only goes down.
    pub(in crate::sessions) cap: PermissionChoice,
}
impl Held {
    pub(in crate::sessions) fn in_place_of(old: Option<&str>) -> Self {
        Self {
            starter: None,
            caller: None,
            follows: old.map(String::from),
            beside: false,
            lowered: false,
            cap: FullAccess,
        }
    }
    /// A start by the user or the core: a resume is under the leads of the runs it continues.
    pub(in crate::sessions) fn of(sessions: &Sessions, start: &StartSession) -> Self {
        let held = Self::in_place_of(None);
        let cap = held.limit(sessions, start);
        Self { cap, ..held }
    }
    /// The runs whose place this start takes: the one it replaces, and those of a conversation that the user or the
    /// core resumes. An agent's resume takes only the conversation.
    fn continued(&self, sessions: &Sessions, start: &StartSession) -> Vec<String> {
        let project = fs::canonicalize(&start.project).unwrap_or_else(|_| start.project.clone());
        let resumed = match self.caller {
            Some(_) => vec![],
            None => sessions.prior_runs(start, &project),
        };
        self.follows.iter().cloned().chain(resumed).collect()
    }
    /// The highest mode `start` may have now: under the session that starts it, and under the lead that each run it
    /// continues has now.
    fn limit(&self, sessions: &Sessions, start: &StartSession) -> PermissionChoice {
        if start.kind == AgentKind::Shell {
            return FullAccess;
        }
        let above = |id: String| match sessions.entry_meta(&id) {
            Some(meta) => lead_of(meta).map_or(FullAccess, |lead| limit_of(sessions, lead)),
            None if self.starter.is_some() => FullAccess, // its lead is known without the old row
            None => Ask,
        };
        let old = self.continued(sessions, start).into_iter().map(above);
        let starter = self.starter.iter().map(|id| limit_of(sessions, id));
        starter.chain(old).fold(FullAccess, meet)
    }
}

/// The parent and the lineage of a row.
pub(in crate::sessions) type Links = (Option<String>, Lineage);

/// The parent and the lineage of the row `launch` makes, for its first save.
pub(in crate::sessions) fn first_links(sessions: &Sessions, launch: &Launch) -> Links {
    let old = launch.limit.continued(sessions, &launch.start);
    let old: Vec<&Session> = old
        .iter()
        .filter_map(|id| sessions.entry_meta(id))
        .collect();
    let caller = launch.limit.caller.as_deref();
    // `resolve_lineage_meta` finds nothing above the user's own Shell tab.
    let own_shell = |id: &&str| {
        sessions.entry_meta(id).is_some() && sessions.resolve_lineage_meta(id).is_none()
    };
    let shell = caller.filter(own_shell).map(String::from);
    let mut lineage = Lineage {
        shell: shell.or_else(|| old.iter().find_map(|m| m.lineage.shell.clone())),
        replaced: vec![],
    };
    let beside = (launch.limit.follows.as_deref()).filter(|_| launch.limit.beside);
    for meta in old.iter().filter(|m| Some(m.id.as_str()) != beside) {
        add_runs(&mut lineage.replaced, meta);
    }
    let parent = caller.map(String::from);
    (
        parent.or_else(|| old.iter().find_map(|m| m.parent.clone())),
        lineage,
    )
}

/// For rows of a version that did not store it: the user's own Shell tab above a session, while its row is here.
pub(in crate::sessions) fn mark_shell_starts(sessions: &mut Sessions) {
    let shells = sessions.entries.values().map(|e| &e.meta);
    let shells = shells.filter(|m| m.kind == AgentKind::Shell && m.parent.is_none());
    let shells: BTreeSet<_> = shells.map(|m| m.id.clone()).collect();
    for super::Entry { meta, .. } in sessions.entries.values_mut() {
        if meta.parent.as_ref().is_some_and(|p| shells.contains(p)) {
            meta.lineage.shell.clone_from(&meta.parent);
        }
    }
}

/// The running session `id` took the place of `old`: who names `old` is held to `id` too.
pub(in crate::sessions) fn stands_for(sessions: &mut Sessions, id: &str, old: &str) {
    let Some(old) = sessions.entry_meta(old).cloned() else {
        return;
    };
    if let Some(entry) = sessions.entries.get_mut(id) {
        add_runs(&mut entry.meta.lineage.replaced, &old);
    }
    if let Err(e) = sessions.save() {
        eprintln!("session {id}: the run it replaced is not saved yet: {e}");
    }
}

/// The run that limits `meta`'s session. The user's own Shell tab and a token have no mode.
pub(in crate::sessions) fn lead_of(meta: &Session) -> Option<&str> {
    let free = [&meta.lineage.shell, &meta.token_origin];
    let free = |id: &&str| free.iter().any(|f| f.as_deref() == Some(*id));
    meta.parent.as_deref().filter(|id| !free(id))
}

fn add_runs(to: &mut Vec<String>, old: &Session) {
    let ids = std::iter::once(&old.id).chain(&old.owned_from);
    for id in ids.chain(&old.lineage.replaced) {
        if to.len() < 64 && !to.contains(id) {
            to.push(id.clone());
        }
    }
}

impl Launch {
    /// What an ACP agent is held to from its start: a hand-off's ceiling and the limit of its lead.
    pub(in crate::sessions) fn acp_ceiling(&self) -> PermissionChoice {
        let handed = self.strict_acp_mode_ceiling.map(canonical::to_choice);
        handed.map_or(self.limit.cap, |handed| meet(handed, self.limit.cap))
    }
    /// Holds this start to the limit that counts now; `prepare` writes its words at most at it.
    pub(crate) fn hold(&mut self, sessions: &Sessions) {
        self.limit.cap = meet(self.limit.cap, self.limit.limit(sessions, &self.start));
    }
    /// `hold` for a start in the place of `old`.
    pub(crate) fn follow(&mut self, sessions: &Sessions, old: &str) {
        self.limit.follows = Some(old.into());
        self.hold(sessions);
    }
    /// `hold` for a prepared start, under the lock that starts it: its words are written again, so a run that was lowered
    /// meanwhile lowers it and does not refuse it. The session it replaces may have stopped already.
    pub(crate) fn lower_now(&mut self, sessions: &Sessions) {
        self.hold(sessions);
        let config = self.config.as_ref().map(|(_, folder)| folder.as_path());
        let limits = match self.start.kind {
            AgentKind::Claude => crate::agent_permission::claude_limits(config, &self.cwd),
            _ => Default::default(),
        };
        self.lower_to_starter(limits);
    }
    /// `lower_now` before anything is stopped: what cannot be lowered is refused.
    pub(in crate::sessions) fn lower_or_refuse(
        &mut self,
        sessions: &Sessions,
    ) -> Result<(), String> {
        self.lower_now(sessions);
        check_starter(sessions, self)
    }
    /// `follow` and `lower_now` for a prepared start in the place of `old`, when there is one. Gives `old` back. The
    /// session before it may have ended already, so the start is lowered and not refused.
    pub(crate) fn in_place_of<'a>(
        &mut self,
        sessions: &mut Sessions,
        old: Option<&'a str>,
    ) -> Result<Option<&'a str>, String> {
        sessions.refresh()?;
        if let Some(old) = old {
            self.follow(sessions, old);
        }
        self.lower_now(sessions);
        self.limit.lowered = true;
        Ok(old)
    }
    /// `in_place_of` for a start beside `old`, which runs on.
    pub(crate) fn beside(&mut self, sessions: &mut Sessions, old: &str) -> Result<(), String> {
        self.limit.beside = true;
        self.in_place_of(sessions, Some(old)).map(drop)
    }
}

/// The mode of a Home seat under the limit `cap`.
pub(in crate::sessions) fn home_mode(mode: Mode, cap: PermissionChoice) -> Mode {
    match cap {
        FullAccess => mode,
        PermissionChoice::AcceptEdits | PermissionChoice::Auto => mode.min(Mode::AcceptEdits),
        _ => Mode::Ask,
    }
}

/// A staffed start, in the lock that makes it a launch: `lead` may have been lowered since its mode words were written.
/// Words above the limit are taken out, so that the start is lowered and not refused.
pub(crate) fn settle_staffed(
    sessions: &mut Sessions,
    start: &mut StartSession,
    lead: Option<&str>,
) {
    #[cfg(test)]
    if let Some(hook) = crate::sessions::BEFORE_STAFFED_START.take() {
        hook(sessions);
    }
    let cap = lead.map_or(FullAccess, |id| limit_of(sessions, id));
    strip_above(start.kind, &mut start.args, cap);
}

/// The first of `args` that would run a start above `cap`.
pub(in crate::sessions) fn names_above(
    kind: AgentKind,
    args: &[String],
    cap: PermissionChoice,
) -> Option<String> {
    if cap == FullAccess {
        return None;
    }
    let mut args = super::super::launch::before_prompt(kind, args).to_vec();
    // `names_widening` refuses Codex's approval and sandbox flags in any value, also in the core's own words for Ask
    // and an `on-request` that no writable sandbox stands beside.
    if kind == AgentKind::Codex {
        let ask = crate::agent_permission::internal_codex_mode(&[]);
        if let Some(at) = args.windows(ask.len()).position(|words| words == ask) {
            args.drain(at..at + ask.len());
        }
        let asks = ["-a=on-request", "--ask-for-approval=on-request"];
        for n in [1, 2] {
            let at = args
                .windows(n)
                .position(|w| asks.contains(&w.join("=").as_str()));
            if let Some(at) = at.filter(|_| crate::caps::codex_sandbox_stays_read_only(&args)) {
                args.drain(at..at + n);
            }
        }
    }
    crate::caps::names_bypass(&args)
        .or_else(|| super::super::launch::widens_above(kind, cap, &args))
}

/// Takes the mode words out of recorded or staffed arguments that would run a start above `cap`. A read-only sandbox
/// stays: the row is read-only by it.
pub(in crate::sessions) fn strip_above(
    kind: AgentKind,
    args: &mut Vec<String>,
    cap: PermissionChoice,
) {
    if names_above(kind, args, cap).is_none() {
        return;
    }
    let read_only = kind == AgentKind::Codex && crate::caps::launched_read_only(kind, args);
    let prompt = args.split_off(super::super::launch::before_prompt(kind, args).len());
    *args = super::super::launch::without_mode_words(kind, args);
    if read_only {
        args.extend(["-s".into(), "read-only".into()]);
    }
    args.extend(prompt);
}
