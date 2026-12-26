//! The skills of a role (`library/role_skills.rs`) at the sessions: the window's request for them, and their text in
//! front of the first message of each session that has a seat in the role.
use super::{Entry, Sessions, launch_plan::Registry};
use crate::{
    api::{Reply, Response, Session},
    delivery::{PASTE_ROOM, SEND_LIMIT, Send},
    library::role_skills::{
        self, Loaded, RolePin, RoleSeat, RoleSeen, RoleSkillReq, RoleSkillRow, RoleSkills,
    },
};
use std::{collections::BTreeSet, path::PathBuf, sync::atomic::Ordering};

/// A row as it goes into the agent. Only `headed` makes one and `write_send` takes nothing else, so no way to
/// write a message can leave out the text of the role.
pub(super) struct Headed(Send);
impl std::ops::Deref for Headed {
    type Target = Send;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Headed {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Session `id` took a seat in `role`. The core's own words for a seat (`builder`, `reader`, `reviewer`) say less than
/// a role in the session's name, so that one goes first there, and they replace no role the session has. It gets the
/// skills the role has now, once. With a bot's hat it has the skills of that bot only.
pub(super) fn carry(sessions: &mut Sessions, id: &str, role: &str) -> Result<(), String> {
    let roles = crate::roles::Roles::open(&sessions.home).list()?;
    let find = |name: &str| {
        let name = name.trim().to_lowercase();
        roles.iter().find(|r| r.name.to_lowercase() == name)
    };
    let Some(entry) = sessions.entries.get_mut(id).filter(|e| !hat(e)) else {
        return Ok(());
    };
    let plain = ["builder", "reader", "reviewer"].contains(&role);
    let label = entry.meta.label.split_once('·').filter(|_| plain);
    // Not a role that the seat itself did not get, because it writes and the session does not, or the other way round.
    let named = label.and_then(|n| find(n.0));
    let named = named.filter(|r| r.writes == (role == "builder"));
    let keep = plain && named.is_none();
    let Some(role) = named.or_else(|| find(role)) else {
        return Ok(());
    };
    let had = entry.meta.role_skills.as_ref().map(|s| &s.role);
    if had.map_or(role.skills.is_empty(), |had| keep || same(had, &role.name)) {
        return Ok(());
    }
    entry.meta.role_skills = (!role.skills.is_empty()).then(|| RoleSeat {
        role: role.name.clone(),
        skills: role.skills.clone(),
        due: true,
    });
    sessions.unsaved.store(true, Ordering::SeqCst);
    Ok(())
}
/// The same for a child that runs already: `assign` asks again.
pub(super) fn carry_child(sessions: &mut Sessions, id: &str, role: &str) {
    if let Err(e) = carry(sessions, id, role) {
        eprintln!("session {id}: no skills of its role yet: {e}");
    }
}

/// Session `id` goes on with the work of one that had `seat` (another account or agent, a restart). A resumed
/// conversation has the seat already; a new one gets the same skills, as they were chosen then, once more.
pub(super) fn follow(sessions: &mut Sessions, seat: Option<RoleSeat>, id: &str) {
    let entry = sessions.entries.get_mut(id).filter(|e| !hat(e));
    let seat = seat.filter(|seat| !seat.skills.is_empty());
    let (Some(seat), Some(entry)) = (seat, entry) else {
        return;
    };
    let own = entry.meta.role_skills.as_ref();
    if own.is_none_or(|own| !same(&own.role, &seat.role) || own.skills != seat.skills) {
        entry.meta.role_skills = Some(RoleSeat { due: true, ..seat });
        sessions.unsaved.store(true, Ordering::SeqCst);
    }
}

/// The agent of `id` told of a conversation, before the record takes its id. A new one of the same seat (`/clear`,
/// `/new`) has not read the text, so it goes in once more. A resume or a compaction goes on with the old one, and the
/// first id that an agent tells is no change.
pub(super) fn cleared(sessions: &mut Sessions, id: &str, new: bool, hook: &serde_json::Value) {
    let source = hook["source"].as_str();
    if let Some(entry) = sessions.entries.get_mut(id)
        && new
        && !matches!(source, Some("resume" | "compact"))
        && (source == Some("clear") || entry.meta.agent_session_id.is_some())
        && let Some(seat) = &mut entry.meta.role_skills
    {
        seat.due = !seat.skills.is_empty();
    }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
fn hat(entry: &Entry) -> bool {
    (entry.meta.skill_seat.as_ref()).is_some_and(|seat| seat.hat.is_some())
}
fn seat<'a>(sessions: &'a Sessions, id: &str) -> Option<&'a RoleSeat> {
    sessions.entries.get(id)?.meta.role_skills.as_ref()
}
/// Whether this message goes in with the text of the role. It looks at the session's record only: a session without
/// role skills reads no file for this. A command goes as it is and leaves the text due.
pub(super) fn due(sessions: &Sessions, id: &str, submit: bool, text: &str) -> bool {
    submit
        && !text.trim().is_empty()
        && !command(text)
        && seat(sessions, id).is_some_and(|seat| seat.due)
}
/// `!…`, or `/name`: a second `/` in the first word makes it a path, and `![` starts a picture.
fn command(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or_default();
    word.starts_with('!') && !word.starts_with("![")
        || word.starts_with('/') && !word[1..].contains('/')
}
/// Why the queued row `send` cannot go in with the text of the role; nothing once the text went in with another.
pub(super) fn hold<'a>(sessions: &'a Sessions, id: &str, send: &str) -> Option<&'a String> {
    seat(sessions, id).filter(|seat| seat.due)?;
    sessions.send_meta.role_holds.get(send)
}

/// The row `send` as the delivery writes it; nothing when it has to wait, with the reason (`hold`).
pub(super) fn next(sessions: &mut Sessions, id: &str, send: &str) -> Option<Headed> {
    let mut queue = sessions.entries[id].meta.send_queue.iter();
    let row = queue.find(|row| row.id == send)?.clone();
    let row = headed(sessions, id, row);
    row.map_err(|why| {
        sessions.send_meta.role_holds.insert(send.into(), why);
        sessions.changed();
    })
    .ok()
}
/// The sender's own words of a row, without the text that the core put in front of them.
pub(super) fn words<'a>(sessions: &Sessions, send: &'a Send) -> &'a str {
    match sessions.send_meta.role_rows.contains(&send.id) {
        true => role_skills::without_head(&send.content),
        false => &send.content,
    }
}
/// The row with the text of the role in front when that is due: once, also for a row that was tried before
/// (`role_rows`). Nothing is taken off any other row: words that look like the text are the sender's own. An error leaves
/// the row as it is.
pub(super) fn headed(sessions: &mut Sessions, id: &str, mut send: Send) -> Result<Headed, String> {
    let Some(seat) = seat(sessions, id) else {
        // The user took every skill away after this row had the text.
        if sessions.send_meta.role_rows.contains(&send.id) {
            send.content = words(sessions, &send).into();
            sessions.send_meta.role_rows.remove(&send.id);
            to_queue(sessions, id, &send);
        }
        return Ok(Headed(send));
    };
    let words = words(sessions, &send);
    let content = if due(sessions, id, send.submit, words) {
        let mut text = role_skills::head(&sessions.home, &seat.role, &seat.skills)?;
        // A row that starts with this very text (sent again after a restart, or pasted) has it already.
        text.push_str(words.strip_prefix(&text).unwrap_or(words));
        // Its paste marks and Enter count in the terminal's limit too; refused there, the words would be lost.
        if text.len() + PASTE_ROOM > SEND_LIMIT {
            return Err(format!(
                "this message is too long together with the skills of role {}: {} KiB, the limit is {} KiB. Shorten \
                 the message.",
                seat.role,
                text.len().div_ceil(1024),
                SEND_LIMIT / 1024
            ));
        }
        text
    } else {
        words.to_string()
    };
    sessions.send_meta.role_rows.remove(&send.id);
    if content.len() > words.len() {
        sessions.send_meta.role_rows.insert(send.id.clone());
    }
    send.content = content;
    to_queue(sessions, id, &send);
    Ok(Headed(send))
}
/// The queue row carries the whole text: the paste check of its Enter reads it there.
pub(super) fn to_queue(sessions: &mut Sessions, id: &str, send: &Send) {
    let queue = (sessions.entries.get_mut(id)).map(|e| &mut e.meta.send_queue);
    if let Some(row) = queue.and_then(|q| q.iter_mut().find(|row| row.id == send.id)) {
        row.content.clone_from(&send.content);
    }
}

/// The user chose the skills of `role` again: a session that waits for its first message takes them, or none when the
/// role has no more. One whose text is in the box already keeps what that text says. Every held row is looked at again,
/// whatever its role is called now: the choice may have repaired its copy.
pub(super) fn chosen(sessions: &mut Sessions, role: &str, skills: &RoleSkills) {
    for entry in sessions.entries.values_mut() {
        let meta = &mut entry.meta;
        let rows = &sessions.send_meta.role_rows;
        let in_box = |s: &Send| s.status == "attempting" && rows.contains(&s.id);
        if meta.send_queue.iter().any(in_box) {
            continue;
        }
        let waits = |s: &mut RoleSeat| s.due && same(&s.role, role);
        if let Some(seat) = meta.role_skills.take_if(waits)
            && !skills.is_empty()
        {
            let skills = skills.clone();
            meta.role_skills = Some(RoleSeat { skills, ..seat });
        }
    }
    sessions.send_meta.role_holds.clear();
    sessions.unsaved.store(true, Ordering::SeqCst);
    sessions.changed();
}

#[cfg(test)]
impl Sessions {
    /// The text that the next message of `id` will have in front.
    pub(crate) fn due_text(&self, id: &str) -> Option<String> {
        let seat = seat(self, id).filter(|seat| seat.due)?;
        role_skills::head(&self.home, &seat.role, &seat.skills).ok()
    }
}

/// A message went in: with the text of the role in front, the text is no longer due.
pub(super) fn went(meta: &mut Session, row: &Send) {
    if let Some(seat) = &mut meta.role_skills {
        seat.due &= !row.submit || role_skills::without_head(&row.content) == row.content;
    }
}

/// The requests of this domain, off the registry lock: they read and copy the user's files. The access rows let only the
/// owner's window choose.
pub(crate) fn dispatch(
    registry: &Registry,
    caller: Option<&crate::grants::Caller>,
    request: RoleSkillReq,
) -> Response {
    match request {
        RoleSkillReq::RoleSkillRead { name, file } => {
            read(registry, caller, &name, file.as_deref())
        }
        RoleSkillReq::RoleSkills {
            operation,
            role,
            skills,
            seen,
        } => choose(registry, &operation, &role, skills, &seen),
    }
}

/// Only what the caller's own seat was given.
fn read(
    registry: &Registry,
    caller: Option<&crate::grants::Caller>,
    name: &str,
    file: Option<&str>,
) -> Response {
    let id = &caller
        .ok_or("only a session reads the skills of its role")?
        .id;
    let (home, seat) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        (sessions.home.clone(), seat(&sessions, id).cloned())
    };
    let RoleSeat { role, skills, .. } = seat.ok_or("this session has no skills of a role")?;
    let Some(pin) = skills.pins().find(|pin| pin.name == name) else {
        let names: Vec<_> = skills.pins().map(|pin| pin.name.as_str()).collect();
        return Err(format!(
            "role {role} has no skill \"{name}\"; it has: {}",
            names.join(", ")
        ));
    };
    role_skills::read(&home, &role, pin, file).map(|text| Reply::Text { text })
}

/// What a request for the skills of a role is about.
struct Choice {
    role: crate::roles::Role,
    home: PathBuf,
    user_home: PathBuf,
    projects: BTreeSet<PathBuf>,
    set: bool,
}
impl Choice {
    fn of(sessions: &Sessions, role: crate::roles::Role, set: bool) -> Self {
        Self {
            role,
            home: sessions.home.clone(),
            user_home: sessions.settings.user_home.clone(),
            projects: (sessions.editor_roots().into_iter().map(PathBuf::from)).collect(),
            set,
        }
    }
    /// One skill of the user, and its state. What the role has already (`kept`) stays as it was chosen, whatever its
    /// source holds now.
    fn one(&self, pin: &RolePin, kept: Option<Loaded>) -> Result<(Loaded, &str), String> {
        let source = role_skills::source(&self.home, &self.user_home, &self.projects, &pin.name);
        if let Some(skill) = kept {
            let state = match source {
                Ok(now) if now.sha256 == pin.sha256 => "ok",
                Err(_) if role_skills::gone(&self.home, &self.user_home, &pin.name) => "gone",
                _ => "source_changed",
            };
            return Ok((skill, state));
        }
        let entry = source?;
        if !pin.sha256.is_empty() && pin.sha256 != entry.sha256 {
            return Err(role_skills::changed(&pin.name));
        }
        if self.set {
            role_skills::keep(&self.home, &entry)?;
        }
        let skill = Loaded::of(entry).ok_or_else(|| role_skills::changed(&pin.name))?;
        Ok((skill, "ok"))
    }
    /// The texts of one list, and its rows for the window. A broken copy is a row too, until the user sets the list.
    fn load(
        &self,
        pins: &[RolePin],
        always: bool,
    ) -> Result<(Vec<Loaded>, Vec<RoleSkillRow>), String> {
        let (mut texts, mut rows) = (Vec::new(), Vec::new());
        for pin in pins {
            let had = self.role.skills.pins().any(|p| p == pin);
            let kept = had.then(|| Loaded::kept(&self.home, &self.role.name, pin));
            let mut row = blank(pin, always, "broken");
            if let (Some(Err(why)), false) = (&kept, self.set) {
                row.line.clone_from(why);
                rows.push(row);
                continue;
            }
            let (skill, state) = self.one(pin, kept.and_then(Result::ok))?;
            fill(&mut row, &skill, state);
            rows.push(row);
            texts.push(skill);
        }
        Ok((texts, rows))
    }
    /// Every skill of the user as a new pick. One that a role cannot take is a row too, with the reason as its line.
    fn choices(&self) -> Result<Vec<RoleSkillRow>, String> {
        let row = |name| {
            let pin = RolePin {
                name,
                sha256: String::new(),
            };
            let mut row = blank(&pin, false, "refused");
            match self.one(&pin, None) {
                Ok((skill, state)) => fill(&mut row, &skill, state),
                Err(why) => row.line = why,
            }
            row
        };
        let names = role_skills::names(&self.home, &self.user_home)?;
        Ok(names.into_iter().map(row).collect())
    }
    /// The role as another Mac of the user may see it. A broken copy has no size and the line of its original.
    fn seen(&self) -> RoleSeen {
        let own = &self.role.skills;
        let (mut skills, mut texts) = (Vec::new(), [Vec::new(), Vec::new()]);
        for (at, pin) in own.pins().enumerate() {
            let always = at < own.always.len();
            let name = pin.name.clone();
            let kept = Loaded::kept(&self.home, &self.role.name, pin);
            let (state, line, bytes) = match kept.and_then(|skill| self.one(pin, Some(skill))) {
                Ok((skill, state)) => {
                    let shown = (state, skill.entry.description.clone(), skill.text.len());
                    texts[usize::from(!always)].push(skill);
                    shown
                }
                Err(_) => {
                    let now =
                        role_skills::source(&self.home, &self.user_home, &self.projects, &name);
                    ("broken", now.map_or(String::new(), |s| s.description), 0)
                }
            };
            let (state, line) = (state.into(), role_skills::line_outside(line));
            skills.push(role_skills::SkillSeen {
                name,
                always,
                state,
                line,
                bytes,
            });
        }
        let role = self.role.name.clone();
        let head_bytes = role_skills::compose(&role, &texts[0], &texts[1]).len();
        RoleSeen {
            role,
            head_bytes,
            skills,
        }
    }
}

/// What Builder, Reviewer and Scout carry, for the window of the user's other Mac. The caller checks who asks.
pub(crate) fn seen(registry: &Registry) -> Response {
    let sessions = registry.lock();
    let sessions = sessions.map_err(|_| "session registry unavailable")?;
    let roles = crate::roles::Roles::open(&sessions.home).list();
    let ours = ["builder", "reviewer", "scout"];
    let shown = |r: &crate::roles::Role| ours.contains(&r.name.to_lowercase().as_str());
    let choice = |role: crate::roles::Role| {
        let (own, valid) = (&role.skills, crate::library::is_valid_skill_name);
        let good = own.check().is_ok() && own.pins().all(|p| valid(&p.name));
        good.then(|| Choice::of(&sessions, role, false))
    };
    // What is wrong can hold a part of the file, so it stays on this Mac.
    let choices: Option<Vec<Choice>> =
        (roles.ok()).and_then(|all| all.into_iter().filter(shown).map(choice).collect());
    let choices = choices.ok_or("the roles of that Mac cannot be read")?;
    drop(sessions);
    let roles = choices.iter().map(Choice::seen).collect();
    Ok(Reply::RoleSkillsSeen { roles })
}

fn blank(pin: &RolePin, always: bool, state: &str) -> RoleSkillRow {
    RoleSkillRow {
        name: pin.name.clone(),
        sha256: pin.sha256.clone(),
        always,
        state: state.into(),
        line: String::new(),
        bytes: 0,
        tokens: 0,
        files: 0,
    }
}
fn fill(row: &mut RoleSkillRow, skill: &Loaded, state: &str) {
    row.sha256.clone_from(&skill.entry.sha256);
    row.state = state.into();
    row.line.clone_from(&skill.entry.description);
    row.bytes = skill.text.len();
    row.tokens = crate::library::estimate_tokens(&skill.text);
    row.files = skill.entry.file_count();
}

fn choose(
    registry: &Registry,
    operation: &str,
    role: &str,
    skills: Option<RoleSkills>,
    seen: &RoleSkills,
) -> Response {
    let set = match operation {
        "set" => true,
        "preview" | "choices" => false,
        _ => return Err("unknown role skill operation".into()),
    };
    let choice = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let roles = crate::roles::Roles::open(&sessions.home);
        let role = (roles.get(role)).ok_or_else(|| format!("no role named {}", role.trim()))?;
        Choice::of(&sessions, role, set)
    };
    let role = &choice.role;
    if operation == "choices" {
        return Ok(Reply::RoleSkills {
            role: role.name.clone(),
            skills: choice.choices()?,
            head_bytes: 0,
            head_tokens: 0,
            head_limit: role_skills::HEAD_MAX,
        });
    }
    if set && role.coordinates {
        return Err(format!(
            "{} coordinates a place; only a worker or a reviewer carries skills",
            role.name
        ));
    }
    let skills = match skills {
        Some(skills) => skills,
        None if set => return Err("choose the skills to set".into()),
        None => role.skills.clone(),
    };
    skills.check()?;
    let (always, mut rows) = choice.load(&skills.always, true)?;
    let (when_needed, more) = choice.load(&skills.when_needed, false)?;
    let head = role_skills::compose(&role.name, &always, &when_needed);
    if set {
        role_skills::fits(&head)?;
        let pins = |rows: &[RoleSkillRow]| {
            let pin = |r: &RoleSkillRow| RolePin {
                name: r.name.clone(),
                sha256: r.sha256.clone(),
            };
            rows.iter().map(pin).collect()
        };
        let skills = RoleSkills {
            always: pins(&rows),
            when_needed: pins(&more),
        };
        crate::roles::Roles::open(&choice.home).set_skills(&role.name, skills.clone(), seen)?;
        let sessions = registry.lock();
        let mut sessions = sessions.map_err(|_| "session registry unavailable")?;
        chosen(&mut sessions, &role.name, &skills);
    }
    rows.extend(more);
    Ok(Reply::RoleSkills {
        role: role.name.clone(),
        skills: rows,
        head_bytes: head.len(),
        head_tokens: crate::library::estimate_tokens(&head),
        head_limit: role_skills::HEAD_MAX,
    })
}
