//! The skills of a role (`library/role_skills.rs`) at the sessions: the window's request for them.
use super::*;
use crate::library::role_skills::{self, Loaded, RolePin, RoleSkillRow, RoleSkills};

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
        roles.set_skills(&role.name, skills, &seen)?;
    }
    Ok(Reply::RoleSkills {
        role: role.name,
        skills: rows,
        head_bytes: head.len(),
        head_tokens: crate::library::estimate_tokens(&head),
        head_limit: role_skills::HEAD_MAX,
    })
}
