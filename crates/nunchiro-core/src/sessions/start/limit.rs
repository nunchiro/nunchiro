//! The highest mode that a start may have. The runs that take each other's place are one line, and each line can stand
//! under another one. The lowest mode of the line above a start and of each line above that one is its limit.
use super::super::launch::{before_prompt, continues_word, widens_above, without_mode_words};
use super::super::launch_plan::Runtime;
use super::{Launch, Sessions, StartSession};
use crate::agent_permission::{ALLOW_SKIP, ClaudeLimits, START_IN_SKIP};
use crate::api::{
    AgentKind, CanonicalMode, Lineage,
    PermissionChoice::{self, Ask, Auto, FullAccess},
    Session, SessionState, StartMode,
};
use crate::caps::{Reach, WebReach, meet, rank, start_choice::start_choice};
use crate::home_lock::Mode;
use crate::team::LeadPress;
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

/// Whether `start` has a mode or words of its own. The name of an ACP agent is none.
pub(super) fn typed(start: &StartSession) -> bool {
    let name = usize::from(start.kind == AgentKind::Acp);
    start.permission_mode.is_some() || start.args.len() > name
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
    /// The session that ran while this start was prepared, and whose work it goes on with: `settled` reads its mode again.
    pub(crate) after: Option<String>,
    /// The runs that this start continues, with their links: a row can go while the start is prepared.
    old: BTreeMap<String, Links>,
    /// The highest mode of this start: the leads as last read, and the limit of a hand-off. It only goes down.
    pub(in crate::sessions) cap: PermissionChoice,
    /// The mode of the session that this start goes on for, when it ended or the user starts it again (`start_mode`).
    ran: Option<PermissionChoice>,
    /// That session was in Plan, which `ran` counts as Ask.
    ran_plan: bool,
    /// Restart closes this running tab before the window asks for its replacement.
    restarting: Option<String>,
    /// That session does not say its mode, so `ran` is `lost_mode`.
    guessed: bool,
    /// Gemini can start in Full access if the previous run and the current limits still allow it.
    pub(in crate::sessions) restore_full: bool,
    /// A running session starts again for another model (`restart_resumed`): it keeps its mode.
    switches: bool,
    /// The start has words that the core did not add itself, typed or approved. Nothing reads them, so `start_mode` does
    /// not count. Words of the core can be typed too, so it is never told from the text.
    pub(in crate::sessions) typed: bool,
    /// The browser limit of the session that the user starts again.
    pub(in crate::sessions) reach: Option<(Reach, bool)>,
    /// This start takes the place of a bot without being it: `Lineage::held`.
    held: bool,
    /// This start goes on for a read-only Codex session: `Launch::words` writes its sandbox, which no caller states.
    pub(in crate::sessions) read_only: bool,
    /// What `Launch::words` needs from files, read by `prepare` off the registry lock: Claude's limits, the agent's own
    /// mode, and whether Codex's own sandbox is read-only. None until then, and for a restart: the strictest count.
    pub(in crate::sessions) own: Option<(ClaudeLimits, PermissionChoice, bool)>,
    /// The user starts a Lead: the mode of the one before it is no limit (`Launch::starts_lead`).
    pub(in crate::sessions) starts_lead: bool,
    /// Claude's own mode where it does less than Ask (`caps::below_ask`), read with `own`.
    pub(in crate::sessions) below: Option<&'static str>,
}
impl Held {
    pub(in crate::sessions) fn in_place_of(old: Option<&str>) -> Self {
        Self {
            leads: vec![],
            named: None,
            follows: old.map(String::from),
            beside: false,
            anew: false,
            after: old.map(String::from),
            old: BTreeMap::new(),
            cap: FullAccess,
            ran: None,
            ran_plan: false,
            restarting: None,
            guessed: false,
            restore_full: false,
            switches: old.is_some(),
            typed: false,
            reach: None,
            held: false,
            read_only: false,
            own: None,
            starts_lead: false,
            below: None,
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
        crate::digest::faults::record(
            &sessions.home,
            crate::digest::faults::Place::Sessions,
            format_args!("session {to}: the run it replaced is not saved yet: {e}"),
        );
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

/// The mode of the conversation `id`: the lowest of its live runs, else that of its last one. Runs whose order is not
/// known count together. A run that left the conversation counts at most as Auto. So does a closed run over a link
/// or a Gemini chat opened from History. An ACP id counts as in `acp_prior`: two agents or projects can share one.
/// The second value: whether each of these sessions says its mode.
fn ran_in(sessions: &Sessions, launch: &Launch, id: &str, far: bool) -> (PermissionChoice, bool) {
    let (start, acp) = (&launch.start, launch.start.kind == AgentKind::Acp);
    let stays = |m: &Session| m.agent_session_id.as_deref() == Some(id);
    let runs = rows(sessions).filter(|m| {
        let own = m.acp_agent.as_ref() == start.args.first() && m.project == launch.project;
        m.kind == start.kind && m.owns_agent_session_id(id) && (!acp || own && stays(m))
    });
    let lost = lost_mode(start);
    let live =
        |m: &&Session| stays(m) && (sessions.entries.get(&m.id)).is_some_and(|e| e.agent_live());
    let (live, mut runs): (Vec<_>, Vec<_>) = runs.partition(live);
    if !live.is_empty() {
        runs = live;
    } else if runs.iter().all(|m| m.started_at.is_some()) {
        let last = runs.iter().map(|m| m.started_at).max().flatten();
        runs.retain(|m| m.started_at == last);
    }
    let mode = |m: &&Session| {
        let restart = launch.limit.restarting.as_ref() == Some(&m.id);
        let gemini = acp && lost == Auto;
        let history = m.state == SessionState::Closed && (far || gemini && !restart);
        let known = stays(m) && !history;
        let mode = sessions.last_mode(&m.id).unwrap_or(lost);
        if known { mode } else { meet(mode, Auto) }
    };
    let told = !runs.is_empty() && runs.iter().all(|m| sessions.last_mode(&m.id).is_some());
    (runs.iter().map(mode).reduce(meet).unwrap_or(lost), told)
}

/// The last mode of the Lead whose conversation `start` continues. None when it is not known.
fn lead_was_in(sessions: &Sessions, start: &StartSession) -> Option<CanonicalMode> {
    let project = std::fs::canonicalize(&start.project).ok()?;
    let runs = rows(sessions).filter(|m| continues(start, m) && m.project == project);
    named_last(sessions, runs.max_by_key(|m| m.started_at)?)
}

/// The last mode of `row`. Plan counts as Ask, so only the recorded name tells it.
pub(in crate::sessions) fn named_last(sessions: &Sessions, row: &Session) -> Option<CanonicalMode> {
    use crate::caps::canonical::{from_choice, from_native, to_choice};
    let last = sessions.last_mode(&row.id)?;
    let ran = (row.ran_mode.as_deref()).and_then(|name| from_native(row.kind, name));
    ran.filter(|mode| to_choice(*mode) == last)
        .or(from_choice(last))
}

/// What counts for each start that goes on for a session whose mode is not known: Auto, for an ACP agent only when it
/// starts in Auto by default, else Ask.
fn lost_mode(start: &StartSession) -> PermissionChoice {
    let agent = start.args.first().map_or("", String::as_str);
    match start.kind {
        AgentKind::Acp if crate::agent_permission::default_acp(agent) != Auto => Ask,
        _ => Auto,
    }
}

/// A closed Gemini chat can have no conversation id, so `ran_in` may never see it.
fn after_close(row: Option<&Session>, mode: PermissionChoice) -> PermissionChoice {
    let agent = row
        .filter(|m| m.state == SessionState::Closed && m.kind == AgentKind::Acp)
        .and_then(|m| m.acp_agent.as_deref());
    if agent.is_some_and(|name| crate::agent_permission::default_acp(name) == Auto) {
        meet(mode, Auto)
    } else {
        mode
    }
}

/// The most for a start that goes on for `old`, when the footer of `old` shows no mode that the core has, or the row of
/// `old` has no mode at all: Auto, and not above the mode that it named last. `dontAsk` counts as Ask, but the next Lead
/// of Claude `keeps` it. Full access is no limit.
pub(in crate::sessions) fn unnamed(
    sessions: &Sessions,
    old: &str,
    keeps: bool,
) -> PermissionChoice {
    let closing = sessions.close_hold.closing.as_ref().map(|c| &c.entry);
    let closing = closing.filter(|e| e.meta.id == old);
    let entry = sessions.entries.get(old).or(closing);
    let no_name = |m: &Session| (m.start_mode).map_or(m.ran_mode.is_none(), |mode| mode == Ask);
    match entry.filter(|e| e.meta.kind == AgentKind::Claude && no_name(&e.meta)) {
        Some(e) if e.observer.dont_ask && !keeps => Ask,
        Some(e) if e.observer.dont_ask => FullAccess,
        Some(e) => {
            let last = e.meta.ran_mode.as_deref();
            last.map_or(Auto, |mode| meet(Auto, crate::caps::ran_choice(Some(mode))))
        }
        None => FullAccess,
    }
}

/// How a start runs, decided in the lock that starts it.
pub(in crate::sessions) struct Words {
    pub(in crate::sessions) args: Vec<String>,
    pub(in crate::sessions) permission: Vec<String>,
    pub(in crate::sessions) approved_args: Vec<String>,
    pub(in crate::sessions) ran_mode: Option<String>,
    pub(in crate::sessions) home_mode: Option<Mode>,
    /// The highest mode in which an ACP agent begins that goes on for an earlier session (`start_mode`). Its words name
    /// none: `spawn_acp` holds the running agent to it.
    pub(in crate::sessions) begins: Option<PermissionChoice>,
    pub(in crate::sessions) previous: Option<PermissionChoice>,
}

impl Launch {
    /// `hold` for a start in the place of `old`.
    pub(crate) fn follow(&mut self, sessions: &Sessions, old: &str) -> &mut Self {
        self.limit.follows = Some(old.into());
        self.hold(sessions);
        self
    }
    /// This start goes on for `old`, which does not run now. `typed`: it repeats words that `old` was started with.
    pub(in crate::sessions) fn goes_on_from(
        &mut self,
        sessions: &Sessions,
        old: &str,
        typed: bool,
    ) {
        self.limit.typed = typed;
        let mode = sessions.last_mode(old);
        self.limit.guessed = mode.is_none();
        let ran = mode.unwrap_or(lost_mode(&self.start));
        self.limit.ran = Some(after_close(sessions.entry_meta(old), ran));
    }
    /// The user starts `old` again: at most in its mode, and a new conversation is under the lead of `old` too. The mode of
    /// a session that had `ended` without a lead limits the start only (`start_mode`). An id that does not fit this start
    /// gives no lead, only Ask. A shell has no mode, but the agents that start in it are under its lead.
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
        self.limit.restarting = row_that_fits
            .filter(|m| !ended && m.kind == AgentKind::Acp)
            .map(|m| m.id.clone());
        self.limit.held = row_that_fits.is_some_and(|m| taken || held(m));
        self.limit.reach = row_that_fits.and_then(|m| kept_reach(sessions, m, taken));
        if let Some((reach, _)) = self.limit.reach.as_mut().filter(|_| profile) {
            reach.web = WebReach::None;
        }
        let shell = start.kind == AgentKind::Shell;
        // What held `old` back, but none of its grants or roles. The runs that a resume continues (`Sessions::launch`) are
        // without a row that waits for an Undo.
        if let Some(row) = row.filter(|_| fits) {
            self.keep_limits(sessions, row);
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
        let mode = match led || self.machine.is_some() {
            true => sessions.own_mode(old),
            false => sessions.last_mode(old),
        };
        self.limit.guessed = mode.is_none();
        let ran = match mode.filter(|_| fits) {
            _ if shell => FullAccess,
            Some(mode) if ended => after_close(row, mode),
            Some(mode) => mode,
            None if fits => lost_mode(&self.start),
            None => Ask,
        };
        self.limit.ran = Some(ran);
        let named = row.filter(|_| fits).and_then(|m| named_last(sessions, m));
        self.limit.ran_plan = named == Some(CanonicalMode::Plan);
        if fits && !led && (shell || ended) {
            return;
        }
        self.limit.cap = meet(self.limit.cap, ran);
        // A resume is under the leads of its runs already, and `follows` would say that the role of a Lead moves.
        if fits && self.start.resume.is_none() {
            self.follow(sessions, old);
        }
    }
    /// What holds `row` back beside its mode, its leads and its grants.
    fn keep_limits(&mut self, sessions: &Sessions, row: &Session) {
        // No shell starts in the vault: the mark would refuse the restart. Its agents get it from the lead above it.
        let shell = self.start.kind == AgentKind::Shell;
        if !shell && super::lineage_vaulted(sessions, &row.id) {
            self.restrict_to_vault();
        }
        self.no_mcp |= row.no_mcp;
        let read_only = super::super::claude_modes::restart_is_read_only(sessions, &row.id);
        if !shell {
            let unread = read_only.as_ref().err().cloned();
            self.runtime.unread = unread.or(self.runtime.unread.take());
        }
        self.read_only |= row.read_only || read_only.unwrap_or(!shell);
        // No other mode of Codex keeps a read-only sandbox.
        if self.read_only && row.kind == AgentKind::Codex {
            (self.limit.read_only, self.limit.cap) = (true, Ask);
        }
        let limits = [self.inherited_machine_cap, row.machine_access];
        self.inherited_machine_cap = limits.into_iter().flatten().min();
    }
    /// The user's press starts a Lead (`LeadPress`): in the mode picked for this start, else in Full access. Neither the
    /// setting nor the mode of `old`, the Lead before it, is a limit; what else holds `old` back is. A Lead that goes on
    /// in its conversation keeps its own last mode, and a picked one only lowers that.
    pub(crate) fn starts_lead(
        mut self,
        sessions: &Sessions,
        old: Option<&str>,
        LeadPress(picked): LeadPress,
    ) -> Self {
        if let Some(row) = old.and_then(|id| sessions.entry_meta(id)) {
            self.keep_limits(sessions, row);
        }
        let (kind, settings) = (self.start.kind, &self.settings);
        let home = self.home_lock || crate::home_lock::in_home(&self.home, &self.start.project);
        // These have a mode of their own, and refuse a picked one that does not fit.
        let own = home || self.read_only || self.no_mcp && kind == AgentKind::Codex;
        if own {
            self.start.permission_mode = picked.map(|picked| StartMode::Picked { picked });
            return self;
        }
        let allow = super::super::settings::allow_full_access(settings, &self.home);
        let most = self
            .capped()
            .map(super::super::handoff::machine_access_to_choice);
        let first = start_choice(kind, FullAccess, allow, None, most).first;
        // The words of the Lead before it can name its mode.
        let prompt = self
            .start
            .args
            .split_off(before_prompt(kind, &self.start.args).len());
        self.start.args = [without_mode_words(kind, &self.start.args), prompt].concat();
        let last = lead_was_in(sessions, &self.start);
        let mode = picked.or(first).into_iter().chain(last);
        let mode = mode.reduce(crate::caps::canonical::stricter);
        self.start.permission_mode = mode.map(|picked| StartMode::Picked { picked });
        self.limit.starts_lead = true;
        self
    }
    /// The user continues a conversation in its tab. That of a Lead that ended starts as a Lead again; a closed one gave
    /// the role up.
    pub(crate) fn lead_again(self, sessions: &Sessions) -> Self {
        let project = std::fs::canonicalize(&self.start.project);
        let ledger = crate::ledger::Ledger::open(&self.home).snapshot();
        let (Ok(project), Ok(ledger)) = (project, ledger) else {
            return self; // nobody knows whether it was a Lead
        };
        let leads = super::super::seats::is_project_lead;
        let runs = sessions.prior_runs(&self.start, &project);
        let again = runs.iter().any(|id| {
            let (row, linked) = (&sessions.entries[id].meta, &sessions.entries[id].linked);
            let here = row.state != SessionState::Closed && !row.side_chat;
            here && leads(sessions, id, &project, linked.as_deref(), &ledger)
        });
        let picked = self.start.permission_mode.map(StartMode::mode);
        match again {
            true => self.starts_lead(sessions, None, LeadPress(picked)),
            false => self,
        }
    }
    /// The user's pick for this start takes the place of the mode in the saved command. A mode that the window keeps, and a
    /// start that can go on in an earlier conversation, stay under that mode; one that is not readable counts as Manual.
    pub(in crate::sessions) fn picks_over_saved_mode(&mut self) {
        let (picked, kept) = match &mut self.start.permission_mode {
            Some(StartMode::Picked { picked }) => (picked, false),
            Some(StartMode::Kept(mode)) => (mode, true), // also a pick over a link
            None => return,
        };
        let (kind, args, lead) = (self.start.kind, &self.start.args, self.limit.starts_lead);
        let saved = std::mem::take(&mut self.approved_args);
        self.approved_args = without_mode_words(kind, &saved);
        let goes_on = kept
            || self.machine.is_some()
            || self.start.resume.is_some() && !lead
            || args.iter().chain(&saved).any(|w| continues_word(kind, w));
        if goes_on && self.approved_args.len() < saved.len() {
            let plan = ["plan", "--permission-mode=plan"];
            let plan = saved.iter().any(|w| plan.contains(&w.as_str()))
                || crate::codex_sandbox::stated(&saved) == Some(true);
            let mode = crate::caps::stated_mode(kind, &[&saved]).unwrap_or(Ask);
            let mode = match plan {
                true => Some(CanonicalMode::Plan),
                false => crate::caps::canonical::from_choice(mode),
            };
            *picked = mode.map_or(*picked, |mode| {
                crate::caps::canonical::stricter(*picked, mode)
            });
        }
    }
    /// The start was prepared without the lock, and the user can have switched "Allow Full access" off since.
    pub(in crate::sessions) fn full_access_still_on(&self, now: &Sessions) -> Result<(), String> {
        let words = [&self.permission, &self.approved_args, &self.start.args];
        let full = words.iter().any(|w| crate::caps::names_bypass(w).is_some());
        match full && !super::super::settings::allow_full_access(&now.settings, &now.home) {
            true => Err(crate::caps::ALLOW_FULL_ACCESS_REFUSAL.into()),
            false => Ok(()),
        }
    }
    /// `starts_lead` for the seat of a bot, whose last seat this start follows.
    pub(crate) fn on_press(self, sessions: &Sessions, press: Option<LeadPress>) -> Self {
        let old = self.limit.follows.clone();
        match press {
            Some(press) => self.starts_lead(sessions, old.as_deref(), press),
            None => self,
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
    /// The highest mode in which a start that goes on for an earlier session may begin: the mode of that session, and at
    /// most the setting for new ones. Over a link also the Access of the link. A mode that is not known counts as a low
    /// one, never as a high one. The user can raise the session afterwards, up to `cap`. A start with words or an
    /// environment that the user gave has no such limit: what they do to the mode is not known here. Nor has Codex, and a
    /// start of Claude in which the core names no mode (`settled`). A mode that the start names for a resume only lowers it,
    /// for every agent and with any words.
    /// Keep the previous mode for the chat before applying today's limits.
    fn start_mode(&self, sessions: &Sessions) -> (PermissionChoice, Option<PermissionChoice>) {
        let (start, held, far) = (&self.start, &self.limit, self.machine.is_some());
        // A Home seat has a setting of its own (`home_mode`), so on this Mac its old mode does not count.
        let home = self.home_mode.is_some();
        // A linked ACP resume still has to respect the old choice with explicit start options.
        let linked_acp = far && start.kind == AgentKind::Acp && start.resume.is_some();
        let wish = start.permission_mode.filter(|_| start.resume.is_some());
        let typed = (held.typed || !self.env.is_empty()) && !linked_acp && wish.is_none();
        let ruled = matches!(start.kind, AgentKind::Claude | AgentKind::Acp) || wish.is_some();
        if !ruled || typed || held.switches || home && !far {
            return (FullAccess, None);
        }
        // Only a start of the user has `owner` or `owner_terminal`.
        let user = self.owner || self.owner_terminal;
        if held.ran.is_none() && !(user && start.resume.is_some() || wish.is_some()) {
            return (FullAccess, None);
        }
        let old = start.resume.as_ref();
        let old = old.map(|id| ran_in(sessions, self, id, far));
        let link = self
            .machine
            .map(super::super::handoff::machine_access_to_choice);
        let setting = (!home && !held.starts_lead).then(|| self.setting(sessions));
        let previous = old.map(|(mode, _)| mode);
        let previous = previous.into_iter().chain(held.ran).reduce(meet);
        let wish = wish.map(|wish| crate::caps::canonical::to_choice(wish.mode()));
        // The wish of a Lead is at most its last mode already, and an unknown one is no limit.
        let before = previous.filter(|_| !held.starts_lead);
        let limits = [before, link, setting, wish].into_iter().flatten();
        // The chat names an earlier mode only when it is known: nothing is lower than Ask.
        let told = old.is_none_or(|(_, told)| told) && !held.guessed;
        let named = previous.map(|mode| if told { mode } else { Ask });
        (limits.fold(FullAccess, meet), named)
    }
    /// The setting for new sessions of this agent as it is stored now. The agent's own configuration is no limit: where
    /// it counts, the agent reads it itself.
    fn setting(&self, sessions: &Sessions) -> PermissionChoice {
        let stored = (sessions.settings.features).get(crate::agent_permission::FEATURE_KEY);
        let stored = match crate::agent_permission::agent_key(self.start.kind) {
            Some(agent) => crate::agent_permission::stored_choice(stored, agent),
            None => {
                let agent = self.start.args.first().map_or("", String::as_str);
                crate::agent_permission::stored_acp_choice(stored, agent)
            }
        };
        crate::caps::resolve(stored, Some(FullAccess))
    }
    /// The mode that the footer of the session before this start names now, when Claude would begin above it. Only where
    /// that is certain: the words name one mode, and no word of the user is about the mode or all of them are. Else the
    /// start stays as it was prepared.
    fn now_lower(&self, sessions: &Sessions, words: &Words) -> Option<PermissionChoice> {
        let after = self.limit.after.as_deref();
        let old = sessions.entry_meta(after.filter(|_| !self.limit.starts_lead)?)?;
        let ((limits, ..), kind) = (self.limit.own?, self.start.kind);
        if old.kind != AgentKind::Claude || kind != old.kind || old.start_mode.is_some() {
            return None;
        }
        let stated = |words: &[String]| crate::caps::stated_mode(kind, &[words]);
        let given = [&words.approved_args[..], &words.args].concat();
        let mode = match without_mode_words(kind, &given).len() {
            // `--` as the value of an option: Claude and `stated_mode` may read the rest in two ways.
            0 if !given.iter().any(|word| word == "--") => {
                stated(&[&words.permission[..], &given].concat())?
            }
            others if others == given.len() => stated(&words.permission)?,
            _ => return None,
        };
        // Claude does not begin in a mode that its settings turn off.
        let off =
            mode == Auto && limits.auto_disabled || mode == FullAccess && limits.bypass_disabled;
        let ran = sessions.own_mode(&old.id)?;
        (!off && rank(mode) > rank(ran)).then_some(ran)
    }
    /// Whether Plan is the lowest mode known for this start: that of the session that hands it the work, or with `ruled`
    /// (`start_mode`) of the one that it goes on for. Plan counts as Ask, so no limit tells it.
    fn goes_on_in_plan(&self, sessions: &Sessions, ruled: bool) -> bool {
        let (start, held) = (&self.start, &self.limit);
        let giver = held.after.as_deref().and_then(|id| sessions.entry_meta(id));
        let giver = giver.filter(|m| !held.starts_lead && !continues(start, m));
        // As in `ran_in`: a run that left the conversation does not count, nor does an ACP run of another project.
        // A word such as `--continue` names no id: the agent takes the last conversation of the folder.
        let mut words = self.approved_args.iter().chain(&start.args);
        let by_word = start.resume.is_none()
            && start.permission_mode.is_some()
            && words.any(|word| continues_word(start.kind, word));
        let old = rows(sessions).filter(|m| {
            let here = m.kind != AgentKind::Acp || m.project == self.project;
            let last = by_word && m.kind == start.kind && m.cwd == self.cwd;
            last || ruled && here && continues(start, m) && m.agent_session_id == start.resume
        });
        let old = old.max_by_key(|m| m.started_at);
        let plan = |m| named_last(sessions, m) == Some(CanonicalMode::Plan);
        !self.home_lock && (ruled && held.ran_plan || giver.into_iter().chain(old).any(plan))
    }
    /// The words of this start in Plan.
    fn in_plan(&self, args: &[String], previous: Option<PermissionChoice>) -> Words {
        let (kind, mut to) = (self.start.kind, self.words(args, Ask));
        for word in &mut to.permission {
            match (kind, word.as_str()) {
                (AgentKind::Claude, "manual") => *word = "plan".into(),
                (AgentKind::Codex, "workspace-write") => *word = "read-only".into(),
                _ => {}
            }
        }
        let name = crate::caps::canonical::to_native(kind, CanonicalMode::Plan);
        (to.ran_mode, to.begins, to.previous) = (name.map(String::from), Some(Ask), previous);
        to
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
        let allow = super::super::settings::allow_full_access;
        let on = allow(&sessions.settings, &sessions.home);
        held.restore_full &= on;
        // Switched off while this start was prepared: the agent's own settings can name Full access without a word here.
        if !on && allow(&self.settings, &self.home) {
            held.cap = meet(held.cap, Auto);
        }
        let keeps = held.beside && self.start.kind == AgentKind::Claude;
        let after = held.after.as_deref().filter(|_| !held.starts_lead);
        let most = after.map_or(FullAccess, |old| unnamed(sessions, old, keeps));
        held.cap = meet(held.cap, most);
        let links = held.links(sessions, &self.id);
        let mut words = self.words(args, held.cap);
        let named = |words: &Words| {
            let stated = [&words.permission[..], &words.approved_args, &words.args];
            crate::caps::stated_mode(self.start.kind, &stated)
        };
        let mode = named(&words);
        // The next session of a Lead. A restart that names no mode goes on with the words of the session before it.
        let above = |ran| mode.map_or(held.own.is_some(), |mode| rank(mode) > rank(ran));
        let led = sessions.grants.led.as_ref();
        let ran = led
            .filter(|_| !held.starts_lead)
            .map(|old| sessions.own_mode(old).unwrap_or(Ask));
        let ran = ran.filter(|ran| above(*ran));
        if let Some(ran) = ran.or_else(|| self.now_lower(sessions, &words)) {
            held.cap = meet(held.cap, ran);
            words = self.words(args, held.cap);
        }
        // Nothing names a mode, and the word for Ask would take the place of an own mode that does less.
        let given = [&self.permission[..], &self.approved_args, args];
        let free =
            most != FullAccess && crate::caps::stated_mode(self.start.kind, &given).is_none();
        let asks = words.permission.get(1).is_some_and(|word| word == "manual");
        if let Some(own) = held.below.filter(|_| free && asks) {
            words.permission[1] = own.into();
        }
        // The start is complete, and so is the limit that stays. From here on only the mode in which it begins goes down,
        // and what does not lower it is not taken. Not below a lead: its limits are the ones of the lead, and a lead on
        // another Mac has no line here. Where the core names no mode, Claude goes on in the one in which the conversation
        // ended, and a word of the core would replace it.
        let far_lead = links.0.as_deref().and_then(crate::machines::caller_lead_id);
        // A mode named for a resume is never above the old one, also below a lead.
        let wish = self.start.resume.is_some() && self.start.permission_mode.is_some();
        let below = (!held.leads.is_empty() || far_lead.is_some()) && !wish;
        let (most, previous) = self.start_mode(sessions);
        // Claude takes Plan from these words already, or goes on in it where the core names no mode.
        let plan = ["--permission-mode", "plan"];
        let stays = self.start.kind == AgentKind::Claude
            && (named(&words).is_none() || words.permission.windows(2).any(|w| w == plan));
        if !stays && self.goes_on_in_plan(sessions, previous.is_some()) {
            return (self.in_plan(args, previous), held.cap, links);
        }
        if self.start.kind == AgentKind::Acp
            && (!below || self.machine.is_some())
            && previous.is_some()
        {
            if most != FullAccess {
                words = self.words(args, meet(held.cap, most));
                words.begins = Some(most);
            } else if previous == Some(FullAccess) && held.cap == FullAccess && held.restore_full {
                words.permission.push(START_IN_SKIP.into());
                words.ran_mode =
                    crate::agent_permission::acp_mode_name(FullAccess).map(String::from);
            }
            words.previous = previous;
            return (words, held.cap, links);
        }
        let lower = |to: &Words| Some(rank(named(to)?) < rank(named(&words)?));
        let mut to = self.words(args, most);
        if below || lower(&to) != Some(true) {
            return (words, held.cap, links);
        }
        if self.start.kind != AgentKind::Claude {
            return (to, held.cap, links);
        }
        // The row names the mode in which the session begins, also where Claude's settings turn Auto off.
        to.ran_mode = crate::agent_permission::claude_start_mode(&to.permission).map(String::from);
        // Full access stays in the cycle of Claude where the core put it there.
        let skips = |word: &String| word == ALLOW_SKIP || word == START_IN_SKIP;
        let cycles = held.cap == FullAccess && self.permission.iter().any(skips);
        if cycles && !self.home_lock {
            to.permission.push(ALLOW_SKIP.into());
        }
        (to, held.cap, links)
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
