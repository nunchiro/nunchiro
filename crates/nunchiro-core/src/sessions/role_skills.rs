//! The skills of a role (`library/role_skills.rs`) at the sessions: the window's request for them, and their text in
//! front of the first message of each session that has a seat in the role.
use super::*;
use crate::library::role_skills::{self, Loaded, RolePin, RoleSeat, RoleSkillRow, RoleSkills};

/// A row as it goes into the agent. Only `Sessions::headed` makes one and `write_send` takes nothing else, so no way to
/// write a message can leave out the text of the role.
pub(super) struct Headed(crate::delivery::Send);
impl std::ops::Deref for Headed {
    type Target = crate::delivery::Send;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Headed {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Sessions {
    /// Session `id` took a seat in `role`, or in the role its name says (the core calls each reviewer "reviewer"). It
    /// gets the skills the role has now, once.
    pub(crate) fn carry(&mut self, id: &str, role: &str) -> Result<(), String> {
        let roles = crate::roles::Roles::open(&self.home).list()?;
        let find = |name: &str| {
            let name = name.trim().to_lowercase();
            roles.iter().find(|r| r.name.to_lowercase() == name)
        };
        let Some(entry) = self.entries.get_mut(id) else {
            return Ok(());
        };
        let named = entry.meta.label.split_once('·').and_then(|n| find(n.0));
        let Some(role) = named.or_else(|| find(role)) else {
            return Ok(());
        };
        let had = entry.meta.role_skills.as_ref().map(|s| &s.role);
        if had == Some(&role.name) || had.is_none() && role.skills.is_empty() {
            return Ok(());
        }
        entry.meta.role_skills = (!role.skills.is_empty()).then(|| RoleSeat {
            role: role.name.clone(),
            skills: role.skills.clone(),
            due: true,
        });
        self.unsaved
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Session `id` goes on with the work of one that had `seat` (another account or agent, a restart). A resumed
    /// conversation has the seat already; a new one gets the same skills, as they were chosen then, once more.
    pub(super) fn follow(&mut self, seat: Option<RoleSeat>, id: &str) {
        let (Some(seat), Some(entry)) = (seat, self.entries.get_mut(id)) else {
            return;
        };
        let own = entry.meta.role_skills.as_ref();
        if own.is_none_or(|own| (&own.role, &own.skills) != (&seat.role, &seat.skills)) {
            entry.meta.role_skills = Some(RoleSeat { due: true, ..seat });
            self.unsaved
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Whether this message goes in with the text of the role. It looks at the session's record only: a session without
    /// role skills reads no file for this. A command (`/ ! # &`) goes as it is and leaves the text due.
    pub(super) fn role_due(&self, id: &str, submit: bool, text: &str) -> bool {
        submit
            && !text.trim().is_empty()
            && deliver::joinable(text)
            && self.role_seat(id).is_some_and(|seat| seat.due)
    }
    fn role_seat(&self, id: &str) -> Option<&RoleSeat> {
        self.entries.get(id)?.meta.role_skills.as_ref()
    }
    /// Why the queued row `send` cannot go in with the text of the role; nothing once the text went in with another.
    pub(super) fn role_hold(&self, id: &str, send: &str) -> Option<&String> {
        self.role_seat(id).filter(|seat| seat.due)?;
        self.send_meta.role_holds.get(send)
    }

    /// The row with the text of the role in front when that is due: once, also for a row that was tried before. The queue
    /// row gets it too, because the paste check of its Enter reads it there. An error leaves the row as it is.
    pub(super) fn headed(
        &mut self,
        id: &str,
        mut send: crate::delivery::Send,
    ) -> Result<Headed, String> {
        let Some(seat) = self.role_seat(id) else {
            return Ok(Headed(send));
        };
        let words = role_skills::without_head(&send.content);
        let content = if self.role_due(id, send.submit, words) {
            let text = role_skills::head(&self.home, &seat.role, &seat.skills)? + words;
            // Its paste marks and Enter count in the terminal's limit too; refused there, the words would be lost.
            if text.len() + 16 > crate::delivery::SEND_LIMIT {
                return Err(format!(
                    "this message is too long together with the skills of role {}: {} KiB, the limit is {} KiB. \
                     Shorten the message.",
                    seat.role,
                    text.len().div_ceil(1024),
                    crate::delivery::SEND_LIMIT / 1024
                ));
            }
            text
        } else {
            words.to_string()
        };
        send.content = content;
        let queue = &mut self.entry(id)?.meta.send_queue;
        if let Some(row) = queue.iter_mut().find(|row| row.id == send.id) {
            row.content.clone_from(&send.content);
        }
        Ok(Headed(send))
    }

    /// The user chose the skills of `role` again: a session that waits for its first message takes them, and what was
    /// held goes.
    pub(super) fn role_chosen(&mut self, role: &str, skills: &RoleSkills) {
        for entry in self.entries.values_mut() {
            let seat = entry.meta.role_skills.as_mut();
            let Some(seat) = seat.filter(|s| s.due && s.role == role) else {
                continue;
            };
            seat.skills = skills.clone();
            seat.due = !skills.is_empty();
            for row in &entry.meta.send_queue {
                self.send_meta.role_holds.remove(&row.id);
            }
        }
        self.unsaved
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.changed();
    }

    /// The text that the next message of `id` will have in front.
    #[cfg(test)]
    pub(crate) fn due_text(&self, id: &str) -> Option<String> {
        let seat = self.role_seat(id).filter(|seat| seat.due)?;
        role_skills::head(&self.home, &seat.role, &seat.skills).ok()
    }
}

/// A message went in: with the text of the role in front, the text is no longer due.
pub(super) fn went(meta: &mut Session, content: &str) {
    if let Some(seat) = &mut meta.role_skills {
        seat.due &= role_skills::without_head(content).len() == content.len();
    }
}

/// `Request::RoleSkills`, off the registry lock: it reads and copies the user's files. The access table lets only the
/// owner's window in.
pub(crate) fn serve(registry: &std::sync::Mutex<Sessions>, request: Request) -> Response {
    let Request::RoleSkills {
        operation,
        role,
        skills,
        seen,
    } = request
    else {
        return Err("not a request for the skills of a role".into());
    };
    let (home, user_home, projects): (_, _, std::collections::BTreeSet<PathBuf>) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let projects = (sessions.editor_roots().into_iter().map(PathBuf::from)).collect();
        (
            sessions.home.clone(),
            sessions.settings.user_home.clone(),
            projects,
        )
    };
    let set = match operation.as_str() {
        "set" => true,
        "preview" => false,
        _ => return Err("unknown role skill operation".into()),
    };
    let roles = crate::roles::Roles::open(&home);
    let role = (roles.get(&role)).ok_or_else(|| format!("no role named {}", role.trim()))?;
    if set && role.coordinates {
        return Err(format!(
            "{} coordinates a place; only a worker or a reviewer carries skills",
            role.name
        ));
    }
    let chosen = match skills {
        Some(skills) => skills,
        None if set => return Err("choose the skills to set".into()),
        None => role.skills.clone(),
    };
    chosen.check()?;
    let source = |name: &str| role_skills::source(&home, &user_home, &projects, name);
    let mut rows = Vec::new();
    let mut load = |pins: &[RolePin], always: bool| -> Result<Vec<Loaded>, String> {
        let mut loaded = Vec::new();
        for pin in pins {
            // What the role has already stays as it was chosen, whatever its source holds now.
            let kept = (role.skills.pins().any(|p| p == pin))
                .then(|| Loaded::kept(&home, &role.name, pin));
            let (skill, state) = match kept {
                Some(Ok(skill)) => {
                    let same = source(&pin.name).is_ok_and(|now| now.sha256 == pin.sha256);
                    (skill, if same { "ok" } else { "source_changed" })
                }
                Some(Err(why)) if !set => {
                    rows.push(RoleSkillRow {
                        name: pin.name.clone(),
                        sha256: pin.sha256.clone(),
                        always,
                        state: "broken".into(),
                        line: why,
                        bytes: 0,
                        tokens: 0,
                        files: 0,
                    });
                    continue;
                }
                _ => {
                    let entry = source(&pin.name)?;
                    if !pin.sha256.is_empty() && pin.sha256 != entry.sha256 {
                        return Err(role_skills::changed(&pin.name));
                    }
                    if set {
                        role_skills::keep(&home, &entry)?;
                    }
                    let skill = Loaded::of(entry).ok_or_else(|| role_skills::changed(&pin.name))?;
                    (skill, "ok")
                }
            };
            rows.push(RoleSkillRow {
                name: pin.name.clone(),
                sha256: skill.entry.sha256.clone(),
                always,
                state: state.into(),
                line: skill.entry.description.clone(),
                bytes: skill.text.len(),
                tokens: crate::library::estimate_tokens(&skill.text),
                files: skill.entry.file_count(),
            });
            loaded.push(skill);
        }
        Ok(loaded)
    };
    let always = load(&chosen.always, true)?;
    let when_needed = load(&chosen.when_needed, false)?;
    let head = role_skills::compose(&role.name, &always, &when_needed);
    if set {
        role_skills::fits(&head)?;
        let pins = |of: bool| {
            (rows.iter().filter(|r| r.always == of))
                .map(|r| RolePin {
                    name: r.name.clone(),
                    sha256: r.sha256.clone(),
                })
                .collect()
        };
        let skills = RoleSkills {
            always: pins(true),
            when_needed: pins(false),
        };
        roles.set_skills(&role.name, skills.clone(), &seen)?;
        registry
            .lock()
            .map_err(|_| "session registry unavailable")?
            .role_chosen(&role.name, &skills);
    }
    Ok(Reply::RoleSkills {
        role: role.name,
        skills: rows,
        head_bytes: head.len(),
        head_tokens: crate::library::estimate_tokens(&head),
        head_limit: role_skills::HEAD_MAX,
    })
}
