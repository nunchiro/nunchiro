//! Ticket 990 slice i / ORCH-2 §5.4: seat presets (roles). A preset is the user's: a name, what it does,
//! and the agent/model it runs with. `Builder`, `Reviewer`, `Lead`, and `Scout` are seeded once into
//! `<home>/roles.json` as removable presets (gated by `<home>/roles.seeded.json`).
//! A seat is one session of a preset on one task, named "<Role> · <task>".
use crate::api::AgentKind;
use crate::library::role_skills::{MAX_ALWAYS, MAX_WHEN_NEEDED, RoleSkills};
use crate::store;
use nunchiro_vocab::RouteRule;
use nunchiro_wire::schedule::Level;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What `store::read_regular` reads.
const FILE_MAX: u64 = store::READ_MAX;
const ROLES_MAX: usize = 200;
const NAME_MAX: usize = 40;
const JOB_MAX: usize = 600;
const TAGS_MAX: usize = 8;
const TAG_LEN_MAX: usize = 24;

/// Dedicated seed marker file owned by `roles.rs` recording which preset names have already been seeded once.
pub const SEEDED_FILE: &str = "roles.seeded.json";

/// Preset names seeded by older builds before `SEEDED_FILE` existed.
const LEGACY_PRESETS: &[&str] = &["builder", "reviewer"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Role {
    /// Stable lowercase slug for durable receipts and collision-free references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    /// What a seat of this role does, in a few lines: it opens the seat's first prompt.
    pub job: String,
    pub kind: AgentKind,
    /// Named ACP agent in `agents.toml` when `kind` is ACP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Whether its seats change files. One live writer per task; a seat that does not write starts read-only
    /// (`read_only_args`).
    pub writes: bool,
    /// Whether its `task pass` / `task changes` counts as the task's review. Only valid when `writes == false`.
    #[serde(default)]
    pub verdict: bool,
    /// Coordinates a place. Never staffed onto a task; at most one live per place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub coordinates: bool,
    /// `follow` (default) lets the router switch harness/model; `pinned` stays on `kind`/`model`.
    #[serde(default, skip_serializing_if = "RouteRule::is_default")]
    pub route: RouteRule,
    /// Default level its seats open at when none is asked (absent: `team.workers`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    /// Lowercase words matched against bot delegation tags (at most 8 words of at most 24 chars).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The skills whose text the first message of its seats carries. Only `set_skills` changes them.
    #[serde(flatten)]
    pub skills: RoleSkills,
}

#[derive(Serialize)]
struct Stored<'a> {
    version: u32,
    roles: &'a [Role],
}

#[derive(Deserialize)]
struct StoredRaw {
    version: u32,
    roles: Vec<serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
struct StoredSeeded {
    version: u32,
    seeded: Vec<String>,
}

static CHANGE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct Roles {
    file: PathBuf,
}

/// Initial removable presets seeded once into `roles.json` (gated by `roles.seeded.json`).
fn seed_presets() -> Vec<Role> {
    vec![
        Role {
            id: Some("builder".into()),
            name: "Builder".into(),
            job: "Build the task in its worktree: the change, its tests, and a short report of what you did and \
                  what you did not check. Ask your lead when the task does not say (`nunchiro agent ask`). Propose \
                  a lesson worth keeping with `nunchiro task learn`."
                .into(),
            kind: AgentKind::Claude,
            agent: None,
            model: None,
            effort: None,
            writes: true,
            verdict: false,
            coordinates: false,
            route: RouteRule::Follow,
            level: None,
            tags: vec![],
            skills: RoleSkills::default(),
        },
        Role {
            id: Some("reviewer".into()),
            name: "Reviewer".into(),
            job: "Review the task's change against its acceptance conditions for the files as they are now. Read \
                  the code around the diff and run the checks. Do not edit files. Record the verdict with \
                  `nunchiro task pass \"<one line>\"` or `nunchiro task changes \"<what must change>\"`."
                .into(),
            kind: AgentKind::Claude,
            agent: None,
            model: None,
            effort: None,
            writes: false,
            verdict: true,
            coordinates: false,
            route: RouteRule::Follow,
            level: None,
            tags: vec!["review".into()],
            skills: RoleSkills::default(),
        },
        Role {
            id: Some("lead".into()),
            name: "Lead".into(),
            job: "Coordinate a place: split work into tasks, staff the right roles, follow progress, and report to \
                  the owner."
                .into(),
            kind: AgentKind::Claude,
            agent: None,
            model: None,
            effort: None,
            writes: true,
            verdict: false,
            coordinates: true,
            route: RouteRule::Follow,
            level: None,
            tags: vec![],
            skills: RoleSkills::default(),
        },
        Role {
            id: Some("scout".into()),
            name: "Scout".into(),
            job: "Explore the codebase, trace behavior, and report findings with file references. Do not edit files."
                .into(),
            kind: AgentKind::Claude,
            agent: None,
            model: None,
            effort: None,
            writes: false,
            verdict: false,
            coordinates: false,
            route: RouteRule::Follow,
            level: Some(Level::Light),
            tags: vec!["explore".into()],
            skills: RoleSkills::default(),
        },
    ]
}

fn line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = String::from_utf8_lossy(&crate::logs::mask(flat.as_bytes())).into_owned();
    flat.chars().take(max).collect()
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= TAG_LEN_MAX && crate::approval::valid_name(tag)
}

/// A role as it may be stored: one-line name with no seat separator, a job, valid attributes, and any non-shell
/// agent kind (a role's job is typed into its session, so a plain shell is never a role).
pub fn checked(role: Role) -> Result<Role, String> {
    checked_inner(role, false)
}

fn checked_inner(role: Role, allow_missing_acp_agent: bool) -> Result<Role, String> {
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
    if role.verdict && role.writes {
        return Err("a writing role cannot record a review verdict".into());
    }
    if role.verdict && role.coordinates {
        return Err("a coordinating role cannot record a review verdict".into());
    }
    match (role.kind, role.agent.as_deref()) {
        (AgentKind::Acp, Some(agent)) if crate::approval::valid_name(agent) => {}
        (AgentKind::Acp, None) if allow_missing_acp_agent => {}
        (AgentKind::Acp, _) => return Err("an ACP role names its agent in agents.toml".into()),
        (_, Some(_)) => return Err("only an ACP role names an agent".into()),
        (_, None) => {}
    }
    if let Some(id) = role.id.as_deref()
        && !crate::approval::valid_name(id)
    {
        return Err("a role id is 1 to 64 of a-z, 0-9, - and _".into());
    }
    if role.tags.len() > TAGS_MAX {
        return Err(format!("a role has at most {TAGS_MAX} tags"));
    }
    if role.tags.iter().any(|t| !valid_tag(t)) {
        return Err(format!(
            "role tags are lowercase words of at most {TAG_LEN_MAX} characters"
        ));
    }
    if matches!(role.kind, AgentKind::Claude | AgentKind::Codex) {
        crate::sessions::check_model(role.kind, role.model.as_deref(), role.effort.as_deref())?;
    }
    Ok(Role { name, job, ..role })
}

fn read_seeded(home: &Path) -> Option<BTreeSet<String>> {
    let bytes = store::read_regular(&home.join(SEEDED_FILE)).ok()?;
    let stored: StoredSeeded = serde_json::from_slice(&bytes).ok()?;
    if stored.version != 1 {
        return None;
    }
    Some(
        stored
            .seeded
            .into_iter()
            .map(|s| s.to_lowercase())
            .collect(),
    )
}

fn record_seeded(home: &Path, seeded: &BTreeSet<String>) -> Result<(), String> {
    let path = home.join(SEEDED_FILE);
    let stored = StoredSeeded {
        version: 1,
        seeded: seeded.iter().cloned().collect(),
    };
    let bytes = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    store::write_capped(&path, &bytes, FILE_MAX)
}

fn check_unique_ids(roles: &[Role]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for role in roles {
        if let Some(id) = role.id.as_deref()
            && !seen.insert(id)
        {
            return Err(format!("a role with id {id} already exists"));
        }
    }
    Ok(())
}

impl Roles {
    pub fn open(home: &Path) -> Self {
        Self {
            file: home.join("roles.json"),
        }
    }

    fn home(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new(""))
    }

    /// The user's seat presets. Seeds each built-in preset once (tracked in `roles.seeded.json`
    /// so removed presets never come back even after a rollback).
    pub fn list(&self) -> Result<Vec<Role>, String> {
        if self.file.exists() && self.all_presets_seeded() {
            return self.read_existing();
        }
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        self.list_unlocked(true, false)
    }

    fn all_presets_seeded(&self) -> bool {
        read_seeded(self.home()).is_some_and(|seen| {
            seed_presets()
                .iter()
                .all(|p| seen.contains(&p.name.to_lowercase()))
        })
    }

    fn read_existing(&self) -> Result<Vec<Role>, String> {
        let bytes = store::read_regular(&self.file).map_err(|e| e.to_string())?;
        self.parse_stored(&bytes)
    }

    fn parse_stored(&self, bytes: &[u8]) -> Result<Vec<Role>, String> {
        let stored: StoredRaw =
            serde_json::from_slice(bytes).map_err(|e| format!("roles.json: {e}"))?;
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
        let mut all = Vec::with_capacity(stored.roles.len());
        for raw in stored.roles {
            let had_verdict = raw.as_object().is_some_and(|o| o.contains_key("verdict"));
            let mut role: Role =
                serde_json::from_value(raw).map_err(|e| format!("roles.json: {e}"))?;
            // Legacy v1 compatibility: an old row with no `verdict` key, `!writes`, and name `reviewer` reads as
            // `verdict: true`; any other read-only row defaults fail-closed to `verdict: false`.
            if !had_verdict && !role.writes && role.name.trim().eq_ignore_ascii_case("reviewer") {
                role.verdict = true;
            }
            all.push(checked_inner(current(role), true)?);
        }
        check_unique_ids(&all)?;
        Ok(all)
    }

    fn list_unlocked(&self, may_seed: bool, strict_write: bool) -> Result<Vec<Role>, String> {
        let presets = seed_presets();
        let seeded = read_seeded(self.home());
        let (mut roles, existed) = match store::read_regular(&self.file) {
            Ok(bytes) => (self.parse_stored(&bytes)?, true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), false),
            Err(e) => return Err(e.to_string()),
        };
        let mut added = false;
        for preset in &presets {
            let key = preset.name.to_lowercase();
            let already_seeded = match &seeded {
                Some(seen) => seen.contains(&key),
                None => existed && LEGACY_PRESETS.contains(&key.as_str()),
            };
            let present = roles.iter().any(|r| r.name.to_lowercase() == key)
                || preset
                    .id
                    .as_deref()
                    .is_some_and(|id| roles.iter().any(|r| r.id.as_deref() == Some(id)));
            if !already_seeded && !present && roles.len() < ROLES_MAX {
                roles.push(preset.clone());
                added = true;
            }
        }
        if may_seed && self.home().exists() {
            let mut next_seeded = seeded.clone().unwrap_or_default();
            for preset in &presets {
                next_seeded.insert(preset.name.to_lowercase());
            }
            // A preset is marked seeded only once it is in `roles.json`: a marker without its role would hide the
            // preset for good.
            let mut wrote = true;
            if added || (!existed && !roles.is_empty()) {
                let res = self.write(&roles);
                wrote = res.is_ok();
                if strict_write {
                    res?;
                }
            }
            if wrote && seeded.as_ref() != Some(&next_seeded) {
                let res = record_seeded(self.home(), &next_seeded);
                if strict_write {
                    res?;
                }
            }
        }
        Ok(roles)
    }

    pub(crate) fn preview(&self, name: &str) -> Result<Role, String> {
        self.list_unlocked(false, false)?
            .into_iter()
            .find(|r| r.name.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| format!("no role named {}", name.trim()))
    }
    pub fn get(&self, name: &str) -> Option<Role> {
        let name = name.trim().to_lowercase();
        self.list()
            .ok()?
            .into_iter()
            .find(|r| r.name.to_lowercase() == name)
    }

    /// Adds the role, or replaces the one of the same name. Its skills stay as they are: a window that does not know them
    /// sends none.
    pub fn save(&self, role: Role) -> Result<Vec<Role>, String> {
        let role = checked(role)?;
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        let mut all = self.list_unlocked(true, true)?;
        let at = all
            .iter()
            .position(|r| r.name.to_lowercase() == role.name.to_lowercase());
        if let Some(id) = role.id.as_deref()
            && all
                .iter()
                .enumerate()
                .any(|(idx, r)| Some(idx) != at && r.id.as_deref() == Some(id))
        {
            return Err(format!("a role with id {id} already exists"));
        }
        let skills = at.map(|at| all[at].skills.clone()).unwrap_or_default();
        let role = Role { skills, ..role };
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

    /// Puts the user's chosen skills on the role. `seen` is what the user saw there: a list that changed since is not
    /// replaced unseen.
    pub fn set_skills(
        &self,
        name: &str,
        skills: RoleSkills,
        seen: &RoleSkills,
    ) -> Result<Role, String> {
        if skills.always.len() > MAX_ALWAYS || skills.when_needed.len() > MAX_WHEN_NEEDED {
            return Err(format!(
                "a role can carry {MAX_ALWAYS} skills \"always\" and {MAX_WHEN_NEEDED} \"when needed\""
            ));
        }
        let name = name.trim().to_lowercase();
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        let mut all = self.list_unlocked(true, true)?;
        let role = all
            .iter_mut()
            .find(|r| r.name.to_lowercase() == name)
            .ok_or_else(|| format!("no role {name}"))?;
        if role.skills != *seen {
            return Err(
                "the skills of this role changed while you chose; look at them again".into(),
            );
        }
        role.skills = skills;
        let role = role.clone();
        self.write(&all)?;
        Ok(role)
    }

    /// Removes a preset by name (all seeded and custom presets are removable).
    pub fn remove(&self, name: &str) -> Result<Vec<Role>, String> {
        let name = name.trim().to_lowercase();
        let _one = CHANGE.lock().map_err(|_| "roles unavailable".to_string())?;
        let mut all = self.list_unlocked(true, true)?;
        let before = all.len();
        all.retain(|r| r.name.to_lowercase() != name);
        if all.len() == before {
            return Err(format!("no role {name}"));
        }
        self.write(&all)?;
        Ok(all)
    }

    fn write(&self, roles: &[Role]) -> Result<(), String> {
        let bytes =
            serde_json::to_vec_pretty(&Stored { version: 1, roles }).map_err(|e| e.to_string())?;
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

/// The full role a session's name says: "<Role> · <task>" for a role the user has; None for any other name.
pub fn role_of(home: &Path, name: &str) -> Option<Role> {
    let (role, _) = name.split_once('·')?;
    Roles::open(home).get(role)
}

/// The role a session's name says, and whether that role writes: "<Role> · <task>" for a role the user has; None for
/// any other name. For display only: ORCH-2 `t97`, a name never decides read-only by its words ("rev-1094-r2" was a
/// writer, "review-fix" a reader). A seat is read-only only when its launch is (`caps::launched_read_only`) or the core
/// staffed it so.
pub fn of(home: &Path, name: &str) -> Option<(String, bool)> {
    let role = role_of(home, name)?;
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
#[path = "roles_tests.rs"]
mod roles_tests;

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
            [
                ("Builder", true),
                ("Reviewer", false),
                ("Lead", true),
                ("Scout", false)
            ]
        );
        assert!(home.join("roles.json").exists());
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

        let acp_role = Role {
            id: Some("frontend-reviewer".into()),
            name: " Frontend   reviewer ".into(),
            job: "Review web/ for style\nand accessibility.".into(),
            kind: AgentKind::Acp,
            agent: Some("antigravity".into()),
            ..seed_presets().remove(1)
        };
        let all = roles.save(acp_role.clone()).unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!(
            (all[4].name.as_str(), all[4].job.as_str()),
            (
                "Frontend reviewer",
                "Review web/ for style and accessibility."
            )
        );
        assert_eq!(
            of(&home, "Frontend reviewer · header"),
            Some(("frontend reviewer".into(), false))
        );
        assert_eq!(roles.save(acp_role.clone()).unwrap().len(), 5);
        for bad in [
            Role {
                kind: AgentKind::Shell,
                agent: None,
                ..acp_role.clone()
            },
            Role {
                agent: None,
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
        for name in ["FRONTEND REVIEWER", "reviewer", "lead", "scout", "builder"] {
            roles.remove(name).unwrap();
        }
        assert!(roles.list().unwrap().is_empty());
    }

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
            (
                reviewer.model,
                reviewer.effort,
                reviewer.writes,
                reviewer.verdict
            ),
            (None, None, false, true)
        );
        assert_eq!(roles.save(seed_presets()[0].clone()).unwrap().len(), 4);
    }
}
