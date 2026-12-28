//! The highest mode that a start may have. The runs that take each other's place are one line, and each line can stand
//! under another one. The lowest mode of the line above a start and of each line above that one is its limit.
use super::super::launch::{before_prompt, widens_above, without_mode_words};
use super::super::launch_plan::Runtime;
use super::{Launch, Sessions, StartSession};
use crate::agent_permission::ClaudeLimits;
use crate::api::{
    AgentKind, Lineage,
    PermissionChoice::{self, Ask, Auto, FullAccess},
    Session,
};
use crate::caps::{Reach, WebReach, meet, rank};
use crate::home_lock::Mode;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Every row, with the one that a pending Undo holds.
pub(in crate::sessions) fn rows(sessions: &Sessions) -> impl Iterator<Item = &Session> {
    let closing = sessions.close_hold.closing.as_ref();
    let rows = sessions.entries.values().map(|e| &e.meta);
    rows.chain(closing.map(|c| &c.entry.meta))
}

/// A row of an older version stores no line: its first run names it.
fn line_of(row: &Session) -> &String {
    let first = row.owned_from.last().unwrap_or(&row.id);
    row.lineage.line.as_ref().unwrap_or(first)
}

pub(in crate::sessions) fn under_of(sessions: &Sessions, row: &Session) -> Option<String> {
    match (&row.lineage.line, &row.parent) {
        (None, Some(parent)) => line_above(sessions, parent),
        _ => row.lineage.under.clone(),
    }
}

/// The line that holds what session `id` starts. None for a token, a session on another Mac and the user's own Shell tab:
/// they have no mode here. A session that is not known gives its own id, which counts as Ask.
pub(in crate::sessions) fn line_above(sessions: &Sessions, id: &str) -> Option<String> {
    let mut id = id;
    for _ in 0..16 {
        if id.starts_with(crate::tokens::CALLER) || crate::machines::caller_lead_id(id).is_some() {
            return None;
        }
        let owned = |m: &&Session| m.owned_from.iter().any(|run| run == id);
        let row = sessions.entry_meta(id);
        match row.or_else(|| rows(sessions).find(owned)) {
            Some(row) if row.kind != AgentKind::Shell => return Some(line_of(row).clone()),
            Some(row) if row.lineage.line.is_some() => return row.lineage.under.clone(),
            Some(row) => id = row.parent.as_deref()?,
            None => break,
        }
    }
    Some(id.into())
}

/// The lowest mode of `line` and of each line above it, and those lines. The runs of a line that are live count, else all
/// of them. A line without a run and a mode that is not known count as Ask.
fn above(sessions: &Sessions, line: &str) -> (PermissionChoice, BTreeSet<String>) {
    let (mut cap, mut seen, mut todo) = (FullAccess, BTreeSet::new(), vec![line.to_string()]);
    while let Some(line) = todo.pop() {
        if seen.contains(&line) {
            continue;
        }
        let runs = rows(sessions).filter(|m| m.kind != AgentKind::Shell && *line_of(m) == line);
        let live = |m: &&Session| (sessions.entries.get(&m.id)).is_some_and(|e| e.agent_live());
        let (live, ended): (Vec<_>, Vec<_>) = runs.partition(live);
        let runs = if live.is_empty() { ended } else { live };
        if runs.is_empty() {
            cap = Ask;
        }
        for run in runs {
            cap = meet(cap, sessions.own_mode(&run.id).unwrap_or(Ask));
            todo.extend(under_of(sessions, run));
        }
        seen.insert(line);
    }
    (cap, seen)
}
pub(in crate::sessions) fn limit_of(sessions: &Sessions, line: &str) -> PermissionChoice {
    above(sessions, line).0
}

/// The parent and the lineage of a row.
pub(in crate::sessions) type Links = (Option<String>, Lineage);
/// What a row has from its first save on: a core that stops then must not lose the limit that `Lineage::held` marks.
/// With the epoch of a bot's browser profile: a row with such a profile always has it.
pub(in crate::sessions) type Kin<'a> = (&'a Runtime, Links, Option<Reach>, Option<u64>);

fn links_of(sessions: &Sessions, row: &Session) -> Links {
    let (line, under) = (Some(line_of(row).clone()), under_of(sessions, row));
    let held = held(row);
    (row.parent.clone(), Lineage { line, under, held })
}

/// Whether the record of `row` limits the next session also without a lead: by its mark, or for the bot it goes on for.
pub(in crate::sessions) fn held(row: &Session) -> bool {
    row.lineage.held || row.teammate.is_none() && row.grants_bot.is_some()
}

/// Whether the browser and the grants of `row` limit the next session. The lead can have ended before `row` started.
pub(in crate::sessions) fn limited(sessions: &Sessions, row: &Session) -> bool {
    row.parent.is_some() || under_of(sessions, row).is_some() || held(row)
}

/// The browser limit that `row` hands on, when a limit stood above its start. The record of another row says only what it
/// got. A row without a record counts as it does for the workers it starts, and gives false: see `Held::reach_now`.
/// `taken`: another session takes the place of this bot.
pub(in crate::sessions) fn kept_reach(
    sessions: &Sessions,
    row: &Session,
    taken: bool,
) -> Option<(Reach, bool)> {
    if !taken && !limited(sessions, row) {
        return None;
    }
    let inferred = || Some((Sessions::inferred_parent_reach(row)?, false));
    row.reach.map(|reach| (reach, true)).or_else(inferred)
}

/// `line` under the lowest of `leads`: a row has room for one. A line never stands under itself: it keeps the one above
/// it then, `own`.
fn place(sessions: &Sessions, line: String, leads: &[String], own: Option<String>) -> Lineage {
    let ups = leads.iter().map(|lead| (lead, above(sessions, lead)));
    let free = ups.filter(|(_, (_, lines))| !lines.contains(&line));
    let lowest = free.min_by_key(|(_, (mode, _))| rank(*mode));
    let own = own.filter(|_| !leads.is_empty());
    let under = lowest.map(|(lead, _)| lead.clone()).or(own);
    let (line, held) = (Some(line), false);
    Lineage { line, under, held }
}

/// Whether `start` resumes the conversation of `row`. Two ACP agents can use the same id.
pub(in crate::sessions) fn continues(start: &StartSession, row: &Session) -> bool {
    let resumed = start.resume.as_deref();
    row.kind == start.kind
        && resumed.is_some_and(|id| row.owns_agent_session_id(id))
        && (row.kind != AgentKind::Acp || row.acp_agent.as_ref() == start.args.first())
}

/// What holds the mode of a start down. Until the start a lead is only added: no step takes one away.
#[derive(Clone)]
pub(crate) struct Held {
    /// The lines of all leads: who asks for this start, its parent, those of its old runs. On a tie the first counts.
    pub(in crate::sessions) leads: Vec<String>,
    /// The parent of this start. None: the one of the run that this start continues.
    pub(in crate::sessions) named: Option<Option<String>>,
    /// The session whose place this start takes.
    pub(in crate::sessions) follows: Option<String>,
    /// This start gets a line of its own: `follows` runs on beside it, or has no lead.
    pub(crate) beside: bool,
    /// `follows` is the last seat of a teammate that opens anew: its lead does not count.
    pub(in crate::sessions) anew: bool,
    /// The runs that this start continues, with their links: a row can go while the start is prepared.
    old: BTreeMap<String, Links>,
    /// The highest mode of this start: the leads as last read, and the limit of a hand-off. It only goes down.
    pub(in crate::sessions) cap: PermissionChoice,
    /// The browser limit of the session that the user starts again.
    pub(in crate::sessions) reach: Option<(Reach, bool)>,
    /// This start takes the place of a bot without being it: `Lineage::held`.
    held: bool,
    /// This start goes on for a read-only Codex session: `Launch::words` writes its sandbox, which no caller states.
    pub(in crate::sessions) read_only: bool,
    /// What `Launch::words` needs from files, read by `prepare` off the registry lock: Claude's limits, the agent's own
    /// mode, and whether Codex's own sandbox is read-only. None until then, and for a restart: the strictest count.
    pub(in crate::sessions) own: Option<(ClaudeLimits, PermissionChoice, bool)>,
}
impl Held {
    pub(in crate::sessions) fn in_place_of(old: Option<&str>) -> Self {
        Self {
            leads: vec![],
            named: None,
            follows: old.map(String::from),
            beside: false,
            anew: false,
            old: BTreeMap::new(),
            cap: FullAccess,
            reach: None,
            held: false,
            read_only: false,
            own: None,
        }
    }
    /// `reach`, under the lock that starts. One without a record counts only with reach on, which can change until then.
    pub(in crate::sessions) fn reach_now(&self, sessions: &Sessions) -> Option<Reach> {
        let on = sessions.reach_enabled();
        (self.reach).and_then(|(reach, recorded)| (recorded || on).then_some(reach))
    }
    /// `id` leads this start too, also when it is not the parent.
    pub(crate) fn lead(&mut self, sessions: &Sessions, id: Option<&str>) {
        let line = id.and_then(|id| line_above(sessions, id));
        self.leads.splice(0..0, line);
    }
    /// Reads the limit that counts now. A resume by the user or the core is under the leads of the runs it continues.
    /// A conversation id of Claude or Codex is unique, so its folder does not count.
    pub(super) fn read(&mut self, sessions: &Sessions, start: &StartSession, project: &Path) {
        let resumed = rows(sessions).filter(|m| {
            let here = m.kind != AgentKind::Acp || m.project == project;
            self.named.is_none() && here && continues(start, m)
        });
        let ids = self.follows.iter().chain(resumed.map(|m| &m.id));
        let ids: Vec<_> = ids.chain(self.old.keys()).cloned().collect();
        for id in ids {
            if let Some(row) = sessions.entry_meta(&id) {
                let links = links_of(sessions, row);
                let counts = !self.anew || self.follows.as_ref() != Some(&id);
                self.leads.extend(links.1.under.clone().filter(|_| counts));
                self.old.insert(id, links);
            }
        }
        // The run it follows is not known, and nobody else says who is above it.
        if self.leads.is_empty() && self.named.is_none() {
            let lost = |id: &&String| !self.old.contains_key(*id);
            self.leads.extend(self.follows.iter().filter(lost).cloned());
        }
        // A line can have become one with another since it was found.
        let lines = self.leads.iter().filter_map(|id| line_above(sessions, id));
        let mut seen = BTreeSet::new();
        self.leads = lines.filter(|line| seen.insert(line.clone())).collect();
        if start.kind != AgentKind::Shell {
            let limits = self.leads.iter().map(|line| limit_of(sessions, line));
            self.cap = limits.fold(self.cap, meet);
        }
    }
    /// The links of the row `id` that this start makes.
    fn links(&self, sessions: &Sessions, id: &str) -> Links {
        let source = self.follows.as_ref();
        let mut runs = (self.old.iter()).filter(|(run, _)| !self.beside || Some(*run) != source);
        let line = runs.next().and_then(|(_, links)| links.1.line.clone());
        let source = source.and_then(|id| self.old.get(id)).into_iter();
        let mut own = source.chain(self.old.values());
        let own = own.find(|links| links.0.is_some());
        let (parent, own) = own.cloned().unwrap_or_default();
        let parent = self.named.clone().unwrap_or(parent);
        let line = line.unwrap_or_else(|| id.into());
        let mut lineage = place(sessions, line, &self.leads, own.under);
        lineage.held = self.held || self.old.values().any(|links| links.1.held);
        (parent, lineage)
    }
}

/// Rows of an older version get the line and the one above it, while the rows that show them are here. A row without a
/// parent stays as it is: `line_of` reads its line, and no line is above it.
pub(in crate::sessions) fn settle_links(sessions: &mut Sessions) {
    let links: Vec<_> = (rows(sessions).map(|m| links_of(sessions, m).1)).collect();
    for (row, lineage) in rows_mut(sessions)
        .zip(links)
        .filter(|(row, _)| row.parent.is_some())
    {
        row.lineage = lineage;
    }
}
fn rows_mut(sessions: &mut Sessions) -> impl Iterator<Item = &mut Session> {
    let closing = sessions.close_hold.closing.as_mut();
    let rows = sessions.entries.values_mut().map(|e| &mut e.meta);
    rows.chain(closing.map(|c| &mut c.entry.meta))
}

/// The running session `to` takes the role of `from`: their lines are one from now, with everything that stands under
/// them.
pub(in crate::sessions) fn take_line(sessions: &mut Sessions, to: &str, from: &str) {
    let lineage = |id| Some(links_of(sessions, sessions.entry_meta(id)?).1);
    let (Some(old), Some(mut new)) = (lineage(from), lineage(to)) else {
        return;
    };
    let line = new.line.clone().unwrap_or_default();
    let above = above(sessions, &line).1;
    if old.line.as_ref().is_some_and(|line| above.contains(line)) {
        new.under = old.under;
    }
    for row in rows_mut(sessions) {
        let line = Some(line_of(row));
        if line == old.line.as_ref() || line == new.line.as_ref() {
            let held = row.lineage.held;
            row.lineage = Lineage {
                held,
                ..new.clone()
            };
        } else if row.lineage.under == old.line {
            row.lineage.under.clone_from(&new.line);
        }
    }
    if let Err(e) = sessions.save() {
        eprintln!("session {to}: the run it replaced is not saved yet: {e}");
    }
}

/// `parent` is the parent of the running session `child` from now.
pub(in crate::sessions) fn set_parent(sessions: &mut Sessions, child: &str, parent: &str) {
    let parents = &mut sessions.grants.parents;
    parents.insert(child.into(), parent.into());
    let row = sessions.entry_meta(child);
    if let Some(row) = row.filter(|m| m.parent.as_deref() != Some(parent)) {
        let own = links_of(sessions, row).1;
        let (line, above) = (own.line.unwrap_or_default(), line_above(sessions, parent));
        let lineage = place(sessions, line, above.as_slice(), own.under);
        if let Some(entry) = sessions.entries.get_mut(child) {
            (entry.meta.parent, entry.meta.lineage) = (Some(parent.into()), lineage);
        }
    }
}

/// How a start runs, decided in the lock that starts it.
pub(in crate::sessions) struct Words {
    pub(in crate::sessions) args: Vec<String>,
    pub(in crate::sessions) permission: Vec<String>,
    pub(in crate::sessions) approved_args: Vec<String>,
    pub(in crate::sessions) ran_mode: Option<String>,
    pub(in crate::sessions) home_mode: Option<Mode>,
}

impl Launch {
    /// `hold` for a start in the place of `old`.
    pub(crate) fn follow(&mut self, sessions: &Sessions, old: &str) -> &mut Self {
        self.limit.follows = Some(old.into());
        self.hold(sessions);
        self
    }
    /// The user starts `old` again: at most in its mode, and a new conversation is under the lead of `old` too. The mode of
    /// a session that had `ended` counts only below a lead. An id that does not fit this start gives no lead, only Ask.
    /// A shell has no mode, but the agents that start in it are under its lead.
    pub(crate) fn again(&mut self, sessions: &Sessions, old: &str, ended: bool) {
        let (start, row) = (&self.start, sessions.entry_meta(old));
        let led = row.is_some_and(|m| m.parent.is_some() || under_of(sessions, m).is_some());
        // A running session that this start replaces (`follow`) is as good as ended: it stops first.
        let stops = self.limit.follows.as_deref() == Some(old);
        let live = !stops && sessions.entries.get(old).is_some_and(|e| e.agent_live());
        let folder = self.folder.as_ref().unwrap_or(&start.project);
        let fits = row.is_some_and(|m| match start.resume {
            _ if live => false,
            Some(_) => continues(start, m) && m.project == start.project,
            None if start.worktree || m.cwd != *folder || m.kind != start.kind => false,
            None if m.kind == AgentKind::Acp => m.acp_agent.as_ref() == start.args.first(),
            None => true,
        });
        // The browser profile of a bot is only for that bot.
        let profile = self.teammate.is_none() && row.is_some_and(|m| m.browser_epoch.is_some());
        let taken = self.teammate.is_none() && row.is_some_and(|m| m.teammate.is_some());
        let row_that_fits = row.filter(|_| fits);
        self.limit.held = row_that_fits.is_some_and(|m| taken || held(m));
        self.limit.reach = row_that_fits.and_then(|m| kept_reach(sessions, m, taken));
        if let Some((reach, _)) = self.limit.reach.as_mut().filter(|_| profile) {
            reach.web = WebReach::None;
        }
        let shell = start.kind == AgentKind::Shell;
        // What held `old` back, but none of its grants or roles. The runs that a resume continues (`Sessions::launch`) are
        // without a row that waits for an Undo.
        if let Some(row) = row.filter(|_| fits) {
            // No shell starts in the vault: the mark would refuse the restart. Its agents get it from the lead above it.
            if !shell && super::lineage_vaulted(sessions, old) {
                self.restrict_to_vault();
            }
            self.no_mcp |= row.no_mcp;
            self.read_only |=
                row.read_only || super::super::claude_modes::restart_is_read_only(sessions, old);
            // No other mode of Codex keeps a read-only sandbox.
            if self.read_only && row.kind == AgentKind::Codex {
                (self.limit.read_only, self.limit.cap) = (true, Ask);
            }
            let limits = [self.inherited_machine_cap, row.machine_access];
            self.inherited_machine_cap = limits.into_iter().flatten().min();
            // The grants of a bot are only for that bot, and nobody else gets more than them in its place.
            let own = || (row.effective_grants.clone()).unwrap_or_else(super::fail_closed_grants);
            let bot = taken.then(own);
            let caps = super::inherited_grants_cap(sessions, row).into_iter();
            for cap in caps.chain(bot) {
                super::merge_parent_grants(&mut self.parent_grants, cap);
            }
        }
        // A new conversation without a lead gets a line of its own: its later mode is no limit for the workers of `old`.
        // Not for a bot that takes its seat again: it is the same bot, so its mode still counts for its workers.
        self.limit.beside |= !led && self.teammate.is_none() && self.start.resume.is_none();
        if fits && !led && (shell || ended) {
            return;
        }
        let ran = match sessions.own_mode(old).filter(|_| fits) {
            _ if shell => FullAccess,
            Some(mode) => mode,
            None if fits && self.start.kind != AgentKind::Acp => Auto,
            None => Ask,
        };
        self.limit.cap = meet(self.limit.cap, ran);
        // A resume is under the leads of its runs already, and `follows` would say that the role of a Lead moves.
        if fits && self.start.resume.is_none() {
            self.follow(sessions, old);
        }
    }
    /// The session whose work a new conversation goes on with. A resumed one has the marks of the runs it continues.
    pub(in crate::sessions) fn goes_on_for(&self) -> Option<&str> {
        let new = self.start.resume.is_none() && !self.limit.anew;
        self.limit.follows.as_deref().filter(|_| new)
    }
    /// Holds this start to the limit that counts now; `prepare` writes its words at most at it.
    pub(crate) fn hold(&mut self, sessions: &Sessions) {
        self.limit.read(sessions, &self.start, &self.project);
    }
    /// The start is for `parent`, or for nobody. The leads from before still count.
    pub(crate) fn name(&mut self, sessions: &Sessions, parent: Option<&str>) {
        let line = |id: Option<&str>| line_above(sessions, id?);
        let asked = line(self.limit.named.as_ref().and_then(|id| id.as_deref()));
        // On a tie the first counts. Who asked for this start is in front, when that session has a line.
        let at = self.limit.leads.len().min(asked.is_some().into());
        self.limit.leads.splice(at..at, line(parent));
        self.limit.named = Some(parent.map(String::from));
    }
    /// The last step before the agent starts: a run that limits this start may have been lowered while it was prepared.
    /// The start is lowered then and not refused: the session before it may have stopped already.
    pub(in crate::sessions) fn settled(
        &self,
        sessions: &Sessions,
        args: &[String],
    ) -> (Words, PermissionChoice, Links) {
        let mut held = self.limit.clone();
        held.read(sessions, &self.start, &self.project);
        let links = held.links(sessions, &self.id);
        let mut words = self.words(args, held.cap);
        let stated = [&words.permission[..], &words.approved_args, &words.args];
        let mode = crate::caps::stated_mode(self.start.kind, &stated);
        // The next session of a Lead. A restart that names no mode goes on with the words of the session before it.
        let above = |ran| mode.map_or(held.own.is_some(), |mode| rank(mode) > rank(ran));
        let led = sessions.grants.led.as_ref();
        let ran = led.map(|old| sessions.own_mode(old).unwrap_or(Ask));
        if let Some(ran) = ran.filter(|ran| above(*ran)) {
            held.cap = meet(held.cap, ran);
            words = self.words(args, held.cap);
        }
        (words, held.cap, links)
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
    let cap = super::lead_mode(sessions, lead).map_or(FullAccess, |(_, mode)| mode);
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
    let mut args = before_prompt(kind, args).to_vec();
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
    crate::caps::names_bypass(&args).or_else(|| widens_above(kind, cap, &args))
}

/// Takes the mode words out of recorded or staffed arguments that would run a start above `cap`. A read-only sandbox
/// stays: the row is read-only by it.
pub(crate) fn strip_above(kind: AgentKind, args: &mut Vec<String>, cap: PermissionChoice) {
    if names_above(kind, args, cap).is_none() {
        return;
    }
    let read_only = kind == AgentKind::Codex && crate::caps::launched_read_only(kind, args);
    let prompt = args.split_off(before_prompt(kind, args).len());
    *args = without_mode_words(kind, args);
    if read_only {
        args.extend(["-s".into(), "read-only".into()]);
    }
    args.extend(prompt);
}
