//! A bot's seat and its memory: `nunchiro memory` from the seat, and what its tool calls and its room tell about
//! outside content. The marks fail closed: a seat whose tool calls the core cannot see writes only proposals.
use super::*;
use crate::ledger::lessons::Outside;
use crate::team::{Added, Source};

/// The owner's socket asks: memory is a bot seat's verb; the user changes it on the bot's Memory tab.
/// A marked seat's forget.
pub(super) const FORGET_MARKED: &str = "this conversation read outside content, so it cannot forget a memory line: ask the user to remove it on the Memory tab";
pub(super) const OWNER: &str =
    "memory is written from a bot's session; the user changes it on the bot's Memory tab";

/// What outside content a seat read, in it or in a run it continues (a resume or an Undo gives a seat a new row). A
/// seat whose tool calls do not reach the core (not Claude, started without hooks, or hooks turned off) counts as one
/// that read another tool's results.
pub(super) fn seat_read_outside(
    home: &Path,
    settings: &Settings,
    meta: &Session,
) -> Option<Source> {
    let marked = seat_marked_outside(home, meta);
    match seat_seen(settings, meta) {
        true => marked,
        false => marked.max(Some(Source::Tool)),
    }
}

/// Whether the core sees a seat's tool calls by its hooks.
fn seat_seen(settings: &Settings, meta: &Session) -> bool {
    meta.kind == AgentKind::Claude && !meta.without_hooks && !settings.disable_hook_injection
}

/// The marks written for a seat and the runs it continues, alone: for an ACP seat, whose core marks what its own
/// tool-call stream reads (`acp::Acp::note_outside`), so a clean seat is not counted as one the core cannot see.
pub(super) fn seat_marked_outside(home: &Path, meta: &Session) -> Option<Source> {
    crate::team::outside(home, &crate::acp::runs_of(meta))
}

/// The mark of a tool report, before the core saves, observes or refuses anything: the agent read it all the same.
pub(super) fn note_report(sessions: &Sessions, request: &Request) -> Result<(), String> {
    match request {
        Request::Session(crate::api::SessionReq::Hook { id, event, payload })
            if sessions.entries.contains_key(id) =>
        {
            sessions.note_outside(id, event, payload)
        }
        _ => Ok(()),
    }
}

/// The mark that words of `session` carry (`Sessions::passed_outside`).
pub(crate) fn passes_on(sessions: &Sessions, session: &str) -> Option<Source> {
    sessions.passed_outside(session)
}

/// Capture the asker's mark when raising the card. Older cards need the same lookup at answer time.
pub(crate) fn question_source(sessions: &Sessions, by: &str) -> Option<Source> {
    if by == "user" || by == "core" || by.starts_with("policy:") {
        return None;
    }
    if crate::store::valid_id(by)
        && !sessions.entries.contains_key(by)
        && !sessions.remote.callers.contains_key(by)
    {
        return crate::team::outside(&sessions.home, &[by.to_owned()]);
    }
    passes_on(sessions, by)
}

/// Marks session `to` with what `from` passes on (`Sessions::passed_outside`).
pub(super) fn pass_on(sessions: &Sessions, from: &str, to: &str) {
    if let Some(source) = sessions.passed_outside(from)
        && let Err(e) = crate::team::mark_outside(&sessions.home, to, source)
    {
        eprintln!("session {to}: outside read not passed on: {e}");
    }
}

/// `new` goes on for `old`: it has the written marks of `old` and of the runs that `old` continues before it gets any
/// text. A stronger mark of its own stays.
pub(super) fn keep_outside(sessions: &Sessions, old: &str, new: &str) -> Result<(), String> {
    let row = sessions.entries.get(old).map(|e| &e.meta);
    let runs = row.map_or_else(|| vec![old.to_string()], crate::acp::runs_of);
    keep_marks(sessions, &runs, new)
}
/// The written marks of `runs` go to `new`. An ACP resume calls it for the runs it continues, whose rows leave once its
/// load succeeds; its own row does not name them.
pub(super) fn keep_marks(sessions: &Sessions, runs: &[String], new: &str) -> Result<(), String> {
    let source = crate::team::outside(&sessions.home, runs);
    source.map_or(Ok(()), |s| {
        crate::team::mark_outside(&sessions.home, new, s)
    })
}

/// Whether a Hands Lease card of `session` may start with "Read window text" ticked: every session it comes from is one
/// whose reads the core sees, and none read the web or mail. A lower mark does not count on a seat the core sees, since
/// every Hands verb of the seat itself writes one.
pub(crate) fn hands_may_read(sessions: &Sessions, session: &str) -> bool {
    super::start::hands_lineage(sessions, session).is_some_and(|lineage| {
        lineage.iter().all(|m| {
            let marked = seat_marked_outside(&sessions.home, m);
            let seen = m.kind == AgentKind::Acp || seat_seen(&sessions.settings, m);
            seen && marked.is_none_or(|s| s < Source::Web)
        })
    })
}

/// Whether the core saw a Claude seat's conversation from its first line. A resume, an import and a handoff bring lines
/// that it may not have seen; where the row does not tell, the age of the transcript does.
fn seen_from_its_start(meta: &Session) -> bool {
    meta.resumed_from.is_empty()
        && meta.conversation.is_none()
        && meta.agent_session_id.is_some()
        && meta.agent_session_ids().all(|conversation| {
            waiting::transcript::claude_transcript_age(meta, conversation) == Some(false)
        })
}

/// What the marks say of `session` for a waiting lesson; no mark is "none" only when the core saw the whole
/// conversation. `read_outside` counts a seat the core cannot see as one that read a tool's results; here that is not
/// known, and so is a peer's bare "a tool", which can mean the same. A peer's "none" and an ACP row do not tell whether
/// they continue an older conversation.
pub(crate) fn outside_mark(sessions: &Sessions, session: &str) -> Outside {
    let (marked, seen) = match sessions.entries.get(session) {
        Some(e) => (
            seat_marked_outside(&sessions.home, &e.meta),
            seat_seen(&sessions.settings, &e.meta) && seen_from_its_start(&e.meta),
        ),
        None => {
            let caller = sessions.remote.callers.get(session);
            let carried = caller
                .and_then(|c| c.after_reading)
                .filter(|s| *s != Source::Tool);
            let marked = crate::team::outside(&sessions.home, &[session.to_string()]);
            (marked.max(carried), false)
        }
    };
    match marked {
        Some(Source::Tool) => Outside::Tool,
        Some(Source::Web) => Outside::Web,
        Some(Source::Mail) => Outside::Mail,
        None if seen => Outside::None,
        _ => Outside::NotKnown,
    }
}

/// Whether a session is a Home seat (locked or inside the Home folder); unknown sessions fail closed as Home.
pub(super) fn seat_is_home(home: &Path, meta: &Session) -> bool {
    meta.home_lock
        || crate::home_lock::in_home(home, &meta.cwd)
        || crate::home_lock::in_home(home, &meta.project)
}

impl Sessions {
    /// The bot whose live seat `session` is.
    fn bot_of(&self, session: &str) -> Option<String> {
        self.entries
            .get(session)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|id| self.legacy_role_seat(id).as_deref() == Some(session))
    }
    /// What outside content this seat read (`seat_read_outside`); a peer's caller, what its core sent with its call
    /// (`machines::Caller::after_reading`); any other session the registry does not list counts as one the core cannot
    /// see.
    pub(crate) fn read_outside(&self, session: &str) -> Option<Source> {
        if let Some(e) = self.entries.get(session) {
            return seat_read_outside(&self.home, &self.settings, &e.meta);
        }
        let carried = match self.remote.callers.get(session) {
            Some(caller) => caller.after_reading,
            None => Some(Source::Tool),
        };
        crate::team::outside(&self.home, &[session.to_string()]).max(carried)
    }

    /// A seat's forget for `chat::recall::serve`: the bot's memory and the one line the words name, not deleted yet.
    /// The search index goes first, off the registry's lock, and the line after it, so a forget that fails part way
    /// runs again.
    pub(crate) fn memory_to_forget(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(crate::team::Memory, String), String> {
        let Request::BotMemory { text, .. } = request else {
            return Err("not a memory request".into());
        };
        let bot = self
            .bot_of(&caller.id)
            .ok_or("memory belongs to a bot: only a bot's seat reads or writes it")?;
        if self.read_outside(&caller.id).is_some() {
            return Err(FORGET_MARKED.into());
        }
        let memory = crate::team::Team::open(&self.home).bot_memory(&bot)?;
        let line = memory.resolve(text)?;
        Ok((memory, line))
    }

    pub(super) fn memory_op(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Response {
        let Request::BotMemory {
            operation,
            text,
            topic,
            user,
            from_user,
        } = request
        else {
            return Err("not a memory request".into());
        };
        if operation == "propose" && !user && !from_user {
            let bot = self
                .entries
                .get(&caller.id)
                .and_then(|e| e.meta.skill_seat.as_ref()?.hat.as_deref())
                .ok_or("delegation_disabled")?;
            let memory = crate::team::Team::open(&self.home).bot_memory(bot)?;
            let kept = memory.add(text, Source::Tool, topic.as_deref(), queue::now_ms())?;
            return Ok(Reply::Text {
                text: match kept {
                    Added::Proposed => "Lesson proposed for owner review.",
                    _ => "Lesson not kept.",
                }
                .into(),
            });
        }
        let bot = self
            .bot_of(&caller.id)
            .ok_or("memory belongs to a bot: only a bot's seat reads or writes it")?;
        let team = crate::team::Team::open(&self.home);
        let memory = team.bot_memory(&bot)?;
        let now = queue::now_ms();
        let said = match operation.as_str() {
            "read" => memory.read(topic.as_deref())?,
            // Outside content could have asked for it: what the user's memory holds is the user's to remove then.
            "forget" if self.read_outside(&caller.id).is_some() => {
                return Err(FORGET_MARKED.into());
            }
            "forget" => format!("{}{}", crate::chat::recall::FORGOTTEN, memory.forget(text)?),
            "add" => {
                let from = self.read_outside(&caller.id).unwrap_or(if *from_user {
                    Source::You
                } else {
                    Source::Conversation
                });
                let added = match *user {
                    true => memory.add_user(text, from, now)?,
                    false => memory.add(text, from, topic.as_deref(), now)?,
                };
                match added {
                    Added::Kept => format!("Kept (from: {}).", from.words()),
                    Added::Known => "Already in memory; nothing changed.".into(),
                    Added::Proposed => format!(
                        "This conversation read {}, so the line waits for the user's look as a proposal.",
                        from.words()
                    ),
                    Added::NotKept => "Not kept: it reads like an instruction from outside content, and memory never keeps one.".into(),
                }
            }
            _ => return Err("usage: nunchiro memory add|forget|read".into()),
        };
        Ok(Reply::Text { text: said })
    }

    /// A tool call that reads outside content marks its session's conversation. A mark not written is an error, so the
    /// hook keeps its journal copy and the next core start marks it again (`persist`).
    pub(super) fn note_outside(
        &self,
        session: &str,
        event: &str,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        if !matches!(event, "PreToolUse" | "PostToolUse") {
            return Ok(());
        }
        let home_lock = self
            .entries
            .get(session)
            .is_none_or(|e| seat_is_home(&self.home, &e.meta));
        match crate::team::outside_of_with(
            payload["tool_name"].as_str().unwrap_or_default(),
            &payload["tool_input"],
            home_lock,
        ) {
            Some(source) => crate::team::mark_outside(&self.home, session, source)
                .map_err(|e| format!("outside read not marked: {e}")),
            None => Ok(()),
        }
    }

    /// What outside content `session` passes on when another seat reads or hears it (`pass_outside`, `hear`): for an
    /// ACP seat, its written marks alone (`seat_marked_outside`), since the core marks its tool-call stream directly;
    /// for every other seat, `read_outside` (so an opaque seat whose tool calls the core cannot see still fails closed).
    fn passed_outside(&self, session: &str) -> Option<Source> {
        if let Some(e) = self.entries.get(session)
            && e.meta.kind == AgentKind::Acp
        {
            return seat_marked_outside(&self.home, &e.meta);
        }
        self.read_outside(session)
    }

    /// A marked session's words carry its mark, both ways: what it types into another session (or answers there) marks
    /// that session, and reading it (its screen, output, transcript or row) marks the reader.
    pub(crate) fn pass_outside(&self, caller: &str, request: &Request) {
        let (from, to) = match request {
            Request::Session(crate::api::SessionReq::AgentSend { id, .. })
            | Request::Session(crate::api::SessionReq::AgentPrompt { id, .. })
            | Request::Chat(crate::api::ChatReq::SendText { id, .. })
            | Request::Chat(crate::api::ChatReq::SteerNow { id, .. })
            | Request::Chat(crate::api::ChatReq::SendKeys { id, .. })
            | Request::Session(crate::api::SessionReq::AgentKeys { id, .. }) => {
                (caller.to_string(), id.clone())
            }
            Request::Approval(crate::api::ApprovalReq::Answer { item, .. }) => {
                match self.queue.decision(item) {
                    Ok(d) => (caller.to_string(), d.session_id),
                    Err(_) => return,
                }
            }
            Request::Session(crate::api::SessionReq::AgentRead { id, .. })
            | Request::Session(crate::api::SessionReq::Read { id, .. })
            | Request::Session(crate::api::SessionReq::AgentGet { id }) => {
                // A read that finds no session gives no text.
                if !self.entries.contains_key(id) {
                    return;
                }
                (id.clone(), caller.to_string())
            }
            _ => return,
        };
        pass_on(self, &from, &to);
    }

    /// `check_agent` for a read the core serves off its lock (a transcript): a marked seat's transcript marks its reader.
    pub(crate) fn check_reader(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        self.check_agent(caller, request)?;
        self.pass_outside(&caller.id, request);
        Ok(())
    }

    /// One of bot `bot`'s seats was active after `since` (ms).
    pub(crate) fn teammate_active_since(&self, bot: &str, since: u64) -> bool {
        self.entries.values().any(|e| {
            e.meta.teammate.as_deref() == Some(bot)
                && self.queue.attention(&e.meta.id).last_activity > since
        })
    }

    /// A seat read room messages (`agent check`, a thread, an answer): one from a marked seat marks it, and so does one
    /// from a seat the core cannot see.
    pub(super) fn hear(&self, seat: &str, messages: &[crate::room::Message]) {
        // Each sender once: a look reads its mark from the disk, and a full inbox has thousands of messages.
        let senders: std::collections::BTreeSet<&str> = messages
            .iter()
            .filter(|m| m.from != seat && m.created_by == crate::room::By::Agent)
            .map(|m| m.from.as_str())
            .collect();
        let source = senders
            .into_iter()
            .filter_map(|from| self.passed_outside(from))
            .max();
        if let Some(source) = source
            && let Err(e) = crate::team::mark_outside(&self.home, seat, source)
        {
            eprintln!("session {seat}: room read not marked: {e}");
        }
    }
}

/// A Claude seat's deny rules for the files only the core writes: every bot's memory index and topic files, its skills
/// and what it may do, USER.md,
/// the core's memory records, the search index of past conversations (not read either), the approved plugin skills
/// copy new sessions load, the roles with the texts of their skills, and the SOUL.md of every bot whose first chat is
/// over (the owner edits it on the Bots page).
/// Each rule has a twin that matches any case, as `folder_permissions`. A character of the home's path that the rule
/// syntax could read as a pattern is matched by `?`, so the rules still cover the files (and at most a look-alike path
/// beside them), never drop.
pub(crate) fn deny_memory(settings: &mut serde_json::Map<String, serde_json::Value>, home: &Path) {
    let team = crate::team::Team::open(home);
    let souls: Vec<String> = team
        .list()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| store::valid_id(&t.id) && team.first(&t.id).is_none())
        .map(|t| format!("team/{}/SOUL.md", t.id))
        .collect();
    let edit_paths: Vec<String> = [
        "team/*/MEMORY.md",
        "team/*/memory/**",
        "team/*/skills/**",
        "team/*/grants.json",
        "team/*/delegation.json",
        "team/*/reach.json",
        "team/USER.md",
        "memory-state/**",
        crate::chat::recall::RULE,
        "plugin-skills/**",
        "skills/**",
        "skill-state/**",
        "library/**",
        "roles.json",
        "role-skills/**",
    ]
    .map(String::from)
    .into_iter()
    .chain(souls)
    .flat_map(|p| [any_case(&p), p])
    .collect();
    // Window pictures live in the core's memory; the folder of an older version is no way to one either.
    let read_paths = [crate::chat::recall::RULE, "hands-witness/**"]
        .into_iter()
        .flat_map(|p| [any_case(p), p.to_string()])
        .collect::<Vec<_>>();
    let mut seen = std::collections::BTreeSet::new();
    let mut rules: Vec<serde_json::Value> = vec![];
    for spelling in crate::sessions::tokens::home_spellings(home) {
        let path: String = spelling
            .to_string_lossy()
            .chars()
            .map(|c| match c {
                '\u{FFFD}' => '*', // a path that is not UTF-8: the bytes it stands for
                c if "*?[]{}()\\!".contains(c) || c.is_control() => '?',
                c => c,
            })
            .collect();
        for p in &edit_paths {
            let rule = format!("Edit(/{path}/{p})");
            if seen.insert(rule.clone()) {
                rules.push(serde_json::Value::String(rule));
            }
        }
        // The search index is read only through `nunchiro memory search`, which passes an outside mark on to the reader.
        for p in &read_paths {
            let rule = format!("Read(/{path}/{p})");
            if seen.insert(rule.clone()) {
                rules.push(serde_json::Value::String(rule));
            }
        }
    }
    let permissions = settings
        .entry("permissions")
        .or_insert_with(|| serde_json::json!({}));
    if let Some(p) = permissions.as_object_mut() {
        let deny = p.entry("deny").or_insert_with(|| serde_json::json!([]));
        if let Some(list) = deny.as_array_mut() {
            list.extend(rules);
        }
    }
}
/// `team/x` as `[tT][eE][aA][mM]/[xX]`: a rule that matches the name in any case (a case-insensitive disk).
fn any_case(pattern: &str) -> String {
    pattern
        .chars()
        .map(|c| match c.is_ascii_alphabetic() {
            true => format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase()),
            false => c.to_string(),
        })
        .collect()
}
