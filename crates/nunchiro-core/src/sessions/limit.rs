//! The highest mode that a start may have: the lowest mode of its lead and of each run above that one. A lead that was
//! resumed or replaced is found by the ids of its earlier runs.
use super::*;
use crate::api::{
    Lineage,
    PermissionChoice::{Ask, FullAccess},
};
use crate::caps::{canonical, meet, rank};
use std::collections::BTreeSet;

/// Under the lock, before a start counts or runs: a run that limits it may have been lowered while it was prepared. A
/// launch that states no mode counts as Full access.
pub(super) fn check_starter(sessions: &Sessions, launch: &Launch) -> Result<(), String> {
    let cap = sessions.start_limit(launch);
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
        start::mode_word(cap)
    ))
}

impl Sessions {
    /// The lowest mode of run `id` and of each run above it. Every row that stands for a run counts, so a replacement
    /// that failed or closed never raises the limit. A run without a row and a mode that is not known count as Ask.
    pub(super) fn limit_of(&self, id: &str) -> PermissionChoice {
        let (mut cap, mut seen, mut todo) = (FullAccess, BTreeSet::new(), vec![id]);
        let closing = self.close_hold.closing.as_ref().map(|c| &c.entry.meta);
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
            let rows = self.entries.values().map(|e| &e.meta).chain(closing);
            let mut found = false;
            for meta in rows.filter(stands) {
                found = true;
                if meta.kind != AgentKind::Shell {
                    cap = meet(cap, self.mode_now(meta));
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
    fn mode_now(&self, meta: &Session) -> PermissionChoice {
        let stored = self.own_mode(&meta.id).unwrap_or(Ask);
        if self.entries.get(&meta.id).is_none_or(|e| e.acp.is_none()) {
            return stored;
        }
        let shown = self.snapshot_session(meta).canonical_mode;
        meet(stored, shown.map_or(Ask, canonical::to_choice))
    }
    /// The limit of a run by the runs above it.
    pub(super) fn limit_above(&self, meta: &Session) -> PermissionChoice {
        lead_of(meta).map_or(FullAccess, |lead| self.limit_of(lead))
    }
    /// The runs whose place this start takes: the one it replaces, and those of a conversation that the user or the core
    /// resumes. An agent's resume takes only the conversation.
    fn continued(&self, launch: &Launch) -> Vec<String> {
        let start = &launch.start;
        let project = fs::canonicalize(&start.project).unwrap_or_else(|_| start.project.clone());
        let resumed = match launch.caller {
            Some(_) => vec![],
            None => self.prior_runs(start, &project),
        };
        launch.follows.iter().cloned().chain(resumed).collect()
    }
    /// The highest mode `launch` may start in now: under the session that starts it, and under the lead that each run it
    /// continues has now.
    pub(super) fn start_limit(&self, launch: &Launch) -> PermissionChoice {
        if launch.start.kind == AgentKind::Shell {
            return FullAccess;
        }
        let starter = launch.starter.iter().map(|id| self.limit_of(id));
        let old = self
            .continued(launch)
            .into_iter()
            .map(|id| match self.entry_meta(&id) {
                Some(meta) => self.limit_above(meta),
                None if launch.starter.is_some() => FullAccess, // its lead is known without the old row
                None => Ask,
            });
        starter.chain(old).fold(FullAccess, meet)
    }
    /// The parent and the lineage of the row `launch` makes, for its first save.
    pub(super) fn first_links(&self, launch: &Launch) -> (Option<String>, Lineage) {
        let old = self.continued(launch);
        let old: Vec<&Session> = old.iter().filter_map(|id| self.entry_meta(id)).collect();
        let caller = launch.caller.as_deref();
        // `resolve_lineage_meta` finds nothing above the user's own Shell tab.
        let own_shell =
            |id: &&str| self.entry_meta(id).is_some() && self.resolve_lineage_meta(id).is_none();
        let shell = caller.filter(own_shell).map(String::from);
        let mut lineage = Lineage {
            shell: shell.or_else(|| old.iter().find_map(|m| m.lineage.shell.clone())),
            replaced: vec![],
        };
        for meta in &old {
            add_runs(&mut lineage.replaced, meta);
        }
        let parent = caller.map(String::from);
        (
            parent.or_else(|| old.iter().find_map(|m| m.parent.clone())),
            lineage,
        )
    }
    /// For rows of a version that did not store it: the user's own Shell tab above a session, while its row is here.
    pub(super) fn mark_shell_starts(&mut self) {
        let shells = self.entries.values().map(|e| &e.meta);
        let shells = shells.filter(|m| m.kind == AgentKind::Shell && m.parent.is_none());
        let shells: BTreeSet<_> = shells.map(|m| m.id.clone()).collect();
        for Entry { meta, .. } in self.entries.values_mut() {
            if meta.parent.as_ref().is_some_and(|p| shells.contains(p)) {
                meta.lineage.shell.clone_from(&meta.parent);
            }
        }
    }
    /// The running session `id` took the place of `old`: who names `old` is held to `id` too.
    pub(super) fn stands_for(&mut self, id: &str, old: &str) {
        let Some(old) = self.entry_meta(old).cloned() else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(id) {
            add_runs(&mut entry.meta.lineage.replaced, &old);
        }
        if let Err(e) = self.save() {
            eprintln!("session {id}: the run it replaced is not saved yet: {e}");
        }
    }
}

/// The run that limits `meta`'s session. The user's own Shell tab and a token have no mode.
pub(super) fn lead_of(meta: &Session) -> Option<&str> {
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
    pub(super) fn acp_ceiling(&self) -> PermissionChoice {
        let handed = self.strict_acp_mode_ceiling.map(canonical::to_choice);
        handed.map_or(self.cap, |handed| meet(handed, self.cap))
    }
    /// Holds this start to the limit that counts now; `prepare` writes its words at most at it.
    pub(crate) fn hold(&mut self, sessions: &Sessions) {
        self.cap = meet(self.cap, sessions.start_limit(self));
    }
    /// `hold` for a start in the place of `old`.
    pub(crate) fn follow(&mut self, sessions: &Sessions, old: &str) {
        self.follows = Some(old.into());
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
}

/// The first of `args` that would run a start above `cap`.
pub(super) fn names_above(
    kind: AgentKind,
    args: &[String],
    cap: PermissionChoice,
) -> Option<String> {
    if cap == FullAccess {
        return None;
    }
    let mut args = super::launch::before_prompt(kind, args).to_vec();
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
    crate::caps::names_bypass(&args).or_else(|| super::launch::widens_above(kind, cap, &args))
}

/// Takes the mode words out of recorded or staffed arguments that would run a start above `cap`. A read-only sandbox
/// stays: the row is read-only by it.
pub(super) fn strip_above(kind: AgentKind, args: &mut Vec<String>, cap: PermissionChoice) {
    if names_above(kind, args, cap).is_none() {
        return;
    }
    let read_only = kind == AgentKind::Codex && crate::caps::launched_read_only(kind, args);
    let prompt = args.split_off(super::launch::before_prompt(kind, args).len());
    *args = super::launch::without_mode_words(kind, args);
    if read_only {
        args.extend(["-s".into(), "read-only".into()]);
    }
    args.extend(prompt);
}
