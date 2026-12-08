//! Ticket 990 slice i / ORCH-2 §5.4: seat presets (roles). A preset is the user's: a name, what it does,
//! and the agent/model it runs with. `Builder` and `Reviewer` are seeded once into `<home>/roles.json` as
//! removable presets. A seat is one session of a preset on one task, named "<Role> · <task>".
use crate::api::AgentKind;
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What `store::read_regular` reads.
const FILE_MAX: u64 = store::READ_MAX;
const ROLES_MAX: usize = 30;
const NAME_MAX: usize = 40;
const JOB_MAX: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Role {
    pub name: String,
    /// What a seat of this role does, in a few lines: it opens the seat's first prompt.
    pub job: String,
    pub kind: AgentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Whether its seats change files. One live writer per task; a seat that does not write starts read-only
    /// (`read_only_args`).
    pub writes: bool,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    roles: Vec<Role>,
}

static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct Roles {
    file: PathBuf,
}

/// Initial presets seeded once into `roles.json` when the file does not exist yet (both are removable).
fn seed_presets() -> Vec<Role> {
    vec![
        Role {
            name: "Builder".into(),
            job: "Build the task in its worktree: the change, its tests, and a short report of what you did and \
                  what you did not check. Ask your lead when the task does not say (`nunchiro agent ask`). Propose \
                  a lesson worth keeping with `nunchiro task learn`."
                .into(),
            kind: AgentKind::Claude,
            model: None,
            effort: None,
            writes: true,
        },
        Role {
            name: "Reviewer".into(),
            job: "Review the task's change against its acceptance conditions for the files as they are now. Read \
                  the code around the diff and run the checks. Do not edit files. Record the verdict with \
                  `nunchiro task pass \"<one line>\"` or `nunchiro task changes \"<what must change>\"`."
                .into(),
            kind: AgentKind::Claude,
            model: None,
            effort: None,
            writes: false,
        },
    ]
}

fn line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = String::from_utf8_lossy(&crate::logs::mask(flat.as_bytes())).into_owned();
    flat.chars().take(max).collect()
}

/// A role as it may be stored: one-line name with no seat separator, a job, and any agent kind (a role's job is
/// typed into its session, so a plain shell is never a role).
pub fn checked(role: Role) -> Result<Role, String> {
    let name = line(&role.name, NAME_MAX);
    if name.is_empty() || name.contains('·') {
        return Err("a role needs a short name without `·`".into());
    }
    let job = line(&role.job, JOB_MAX);
    if job.is_empty() {
        return Err("a role needs what it does, in a line or two".into());
    }
    if role.kind == AgentKind::Shell {
        return Err("a role cannot run a plain shell".into());
    }
    if matches!(role.kind, AgentKind::Claude | AgentKind::Codex) {
        crate::sessions::check_model(role.kind, role.model.as_deref(), role.effort.as_deref())?;
    }
    Ok(Role { name, job, ..role })
}

impl Roles {
    pub fn open(home: &Path) -> Self {
        Self {
            file: home.join("roles.json"),
        }
    }

    /// The user's seat presets. On first access when `roles.json` does not exist yet, seeds `Builder` and `Reviewer`
    /// once into `roles.json` as removable presets.
    pub fn list(&self) -> Result<Vec<Role>, String> {
        if self.file.exists() {
            return self.list_unlocked(false);
        }
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        self.list_unlocked(true)
    }

    fn list_unlocked(&self, may_seed: bool) -> Result<Vec<Role>, String> {
        let bytes = match store::read_regular(&self.file) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let presets = seed_presets();
                if may_seed && self.file.parent().is_some_and(|p| p.exists()) {
                    let _ = self.write(&presets);
                }
                return Ok(presets);
            }
            Err(e) => return Err(e.to_string()),
        };
        let stored: Stored =
            serde_json::from_slice(&bytes).map_err(|e| format!("roles.json: {e}"))?;
        if stored.version != 1 {
            return Err(format!(
                "roles.json has version {}, this build reads 1",
                stored.version
            ));
        }
        // The file is not signed and a role's job is typed into a session: each one is checked again as it is read.
        // Q9 pin-J24-1: a model or effort a later build retired falls back to the agent's default; it fails no list
        // (and so no `get`, which would make a reviewer seat a writer).
        let current = |role: Role| match crate::sessions::check_model(
            role.kind,
            role.model.as_deref(),
            role.effort.as_deref(),
        ) {
            Err(e) if matches!(role.kind, AgentKind::Claude | AgentKind::Codex) => {
                eprintln!("roles.json: {}: {e}, using the agent's default", role.name);
                Role {
                    model: None,
                    effort: None,
                    ..role
                }
            }
            _ => role,
        };
        let all: Vec<Role> = stored
            .roles
            .into_iter()
            .map(current)
            .map(checked)
            .collect::<Result<_, _>>()?;
        Ok(all)
    }

    pub fn get(&self, name: &str) -> Option<Role> {
        let name = name.trim().to_lowercase();
        self.list()
            .ok()?
            .into_iter()
            .find(|r| r.name.to_lowercase() == name)
    }

    /// Adds the role, or replaces the one of the same name.
    pub fn save(&self, role: Role) -> Result<Vec<Role>, String> {
        let role = checked(role)?;
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        let mut all = self.list_unlocked(false)?;
        let at = all
            .iter()
            .position(|r| r.name.to_lowercase() == role.name.to_lowercase());
        match at {
            Some(at) => all[at] = role,
            None if all.len() >= ROLES_MAX => {
                return Err(format!("at most {ROLES_MAX} roles"));
            }
            None => all.push(role),
        }
        self.write(&all)?;
        Ok(all)
    }

    /// Removes a preset by name (all seeded and custom presets are removable).
    pub fn remove(&self, name: &str) -> Result<Vec<Role>, String> {
        let name = name.trim().to_lowercase();
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        let mut all = self.list_unlocked(false)?;
        let before = all.len();
        all.retain(|r| r.name.to_lowercase() != name);
        if all.len() == before {
            return Err(format!("no role {name}"));
        }
        self.write(&all)?;
        Ok(all)
    }

    fn write(&self, roles: &[Role]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&Stored {
            version: 1,
            roles: roles.to_vec(),
        })
        .map_err(|e| e.to_string())?;
        store::write_capped(&self.file, &bytes, FILE_MAX)
    }
}

/// A seat's name: the role and its assignment.
pub fn seat_name(role: &str, task: &str) -> String {
    let task = task.trim();
    let Some((at, next)) = task.char_indices().nth(40) else {
        return format!("{role} · {task}");
    };
    // Look 1117 v9 (B N-S3-5): a long task is cut after its last whole word, and says so with "…".
    let head = &task[..at];
    let head = match head.rsplit_once(char::is_whitespace) {
        Some((words, _)) if !next.is_whitespace() => words,
        _ => head,
    };
    format!("{role} · {}…", head.trim_end())
}

/// The role a session's name says, and whether that role writes: "<Role> · <task>" for a role the user has; None for
/// any other name. For display only: ORCH-2 `t97`, a name never decides read-only by its words ("rev-1094-r2" was a
/// writer, "review-fix" a reader). A seat is read-only only when its launch is (`caps::launched_read_only`) or the core
/// staffed it so.
pub fn of(home: &Path, name: &str) -> Option<(String, bool)> {
    let (role, _) = name.split_once('·')?;
    let role = Roles::open(home).get(role)?;
    Some((role.name.to_lowercase(), role.writes))
}

/// `Request::Role`.
pub(crate) fn serve(
    registry: &std::sync::Mutex<crate::sessions::Sessions>,
    caller: Option<&crate::grants::Caller>,
    operation: String,
    role: Option<Role>,
    name: Option<String>,
    _why: Option<String>, // the retired proposal's
) -> crate::api::Response {
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    let (home, who) = {
        let sessions = lock()?;
        (
            sessions.home().to_path_buf(),
            sessions.task_caller(caller, None)?,
        )
    };
    let roles = Roles::open(&home);
    let owner = who.session.is_none();
    match operation.as_str() {
        "list" => {}
        "save" if owner => {
            roles.save(role.ok_or("a role to save")?)?;
        }
        "remove" if owner => {
            roles.remove(name.as_deref().ok_or("name the role")?)?;
        }
        "save" | "remove" => return Err("only the user changes roles".into()),
        _ => return Err("unknown role operation".into()),
    }
    Ok(crate::api::Reply::Roles {
        roles: roles.list()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("roles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn builder_and_reviewer_seeded_once_and_all_presets_removable() {
        let home = home("list");
        let roles = Roles::open(&home);
        assert_eq!(
            roles
                .list()
                .unwrap()
                .iter()
                .map(|r| (r.name.as_str(), r.writes))
                .collect::<Vec<_>>(),
            [("Builder", true), ("Reviewer", false)]
        );
        assert!(
            home.join("roles.json").exists(),
            "first list seeds Builder and Reviewer once into roles.json"
        );
        // A seat's name says its role; an unknown word before the dot, or any other name, says none (`t97`).
        assert_eq!(
            of(&home, "Reviewer · tax"),
            Some(("reviewer".into(), false))
        );
        assert_eq!(of(&home, "builder · tax"), Some(("builder".into(), true)));
        for name in [
            "review-tax",
            "review-fix",
            "Reviewer",
            "rev-1094-r2",
            "lane-tax",
        ] {
            assert_eq!(of(&home, name), None, "{name}");
        }
        assert_eq!(of(&home, "Frontend reviewer · header"), None);
        assert_eq!(
            seat_name("Reviewer", " Tax in integer cents "),
            "Reviewer · Tax in integer cents"
        );
        assert_eq!(
            seat_name(
                "Builder",
                "Create w2.txt containing the word the user picks"
            ),
            "Builder · Create w2.txt containing the word the…"
        );

        // Non-Claude/Codex agent kinds (ACP) are allowed; plain Shell is still refused.
        let acp_role = Role {
            name: " Frontend   reviewer ".into(),
            job: "Review web/ for style\nand accessibility.".into(),
            kind: AgentKind::Acp,
            model: None,
            effort: None,
            writes: false,
        };
        let all = roles.save(acp_role.clone()).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(
            (all[2].name.as_str(), all[2].job.as_str()),
            (
                "Frontend reviewer",
                "Review web/ for style and accessibility."
            )
        );
        assert_eq!(
            of(&home, "Frontend reviewer · header"),
            Some(("frontend reviewer".into(), false))
        );
        // The same name again replaces; a shell, a name with the seat separator, and an empty job are refused.
        assert_eq!(roles.save(acp_role.clone()).unwrap().len(), 3);
        for bad in [
            Role {
                kind: AgentKind::Shell,
                ..acp_role.clone()
            },
            Role {
                name: "A · B".into(),
                ..acp_role.clone()
            },
            Role {
                job: "  ".into(),
                ..acp_role.clone()
            },
        ] {
            assert!(roles.save(bad).is_err());
        }
        // All presets including Builder and Reviewer are removable and are not re-seeded once roles.json exists.
        assert_eq!(roles.remove("FRONTEND REVIEWER").unwrap().len(), 2);
        assert_eq!(roles.remove("reviewer").unwrap().len(), 1);
        assert!(roles.get("reviewer").is_none());
        assert_eq!(roles.list().unwrap().len(), 1);
        assert_eq!(roles.remove("builder").unwrap().len(), 0);
        assert!(roles.list().unwrap().is_empty());
    }

    /// Q9 pin-J24-1: a stored role whose model a newer build retired still lists, gets and saves.
    #[test]
    fn a_retired_model_falls_back_to_the_default() {
        let home = home("retired");
        let mut all = seed_presets();
        all[1].model = Some("retired-model".into());
        all[1].effort = Some("high".into());
        std::fs::write(
            home.join("roles.json"),
            serde_json::json!({"version": 1, "roles": all}).to_string(),
        )
        .unwrap();
        let roles = Roles::open(&home);
        let reviewer = roles.get("reviewer").unwrap();
        assert_eq!(
            (reviewer.model, reviewer.effort, reviewer.writes),
            (None, None, false)
        );
        assert_eq!(
            of(&home, "Reviewer · tax"),
            Some(("reviewer".into(), false))
        );
        assert_eq!(roles.save(seed_presets()[0].clone()).unwrap().len(), 2);
    }
}
