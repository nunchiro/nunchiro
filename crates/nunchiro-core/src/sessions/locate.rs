//! Ticket 1040 (Settings > Projects): the folder states of the list, and Locate: a project whose folder moved keeps
//! what the core stores under its old path. One edit, all or nothing: every store file is kept as it was before the
//! first write, and a step that fails puts them all back. notes.json goes back by the ids that moved (`notes::Moving`),
//! never as a whole file.
//!
//! Moved: tree.toml (group, pin, added, name), the icon file, settings.json (`worktree.scripts`, `worktree.shared`),
//! sessions.json (project, a folder under it, and `repo`), worktrees.json, ledger.json, task-answers.json, notes.json, the team (team/bots.json;
//! team/team.json before ticket 1168's move) and the room's folder.
//! Never moved, they fail closed (coordinator 2026-11-22): what the owner granted for the old folder is dropped and
//! asked again at the new one: `permission_answers` (verified-yes), the repo setup script's approval and the API tokens
//! limited to the project. The project's schedules move switched off, so nothing runs until the owner turns them on.
//! Not touched: a pending owner ask (queue.json), a machine's folder map (`machines`), import.json (where a transcript
//! came from) and the agents' own stores.
use super::*;
use crate::tree::moved_path;
use std::sync::Mutex;

pub(crate) const ALREADY: &str = "That folder is already a project in Nunchiro.";
pub(crate) const RUNNING: &str = "Stop this project's sessions, then try again.";
/// The stores Locate may write, under the core's home.
const STORES: [&str; 11] = [
    "tree.toml",
    "sessions.json",
    "settings.json",
    "ledger.json",
    "task-answers.json",
    "team/team.json",
    "team/bots.json", // ticket 1168: where a located project's bots are written
    "worktrees.json",
    "approvals.json",
    "tokens.json",
    "schedules.json",
];

/// The folder state of every known project. The stats run off the registry lock (a stalled mount holds this reply only).
pub fn folders(registry: &Mutex<Sessions>) -> Response {
    let projects = tree_projects(
        &*registry
            .lock()
            .map_err(|_| "session registry unavailable")?,
    );
    let state = |p: String| {
        let state =
            crate::tree::folder_state_within(Path::new(&p), crate::tree::FOLDER_CHECK_BOUND);
        (p, state)
    };
    let folders: std::collections::BTreeMap<_, _> = projects.into_iter().map(state).collect();
    // Only a folder that just answered is read: a stalled disk already reads `Offline` and is skipped.
    let origins = folders
        .iter()
        .filter(|(_, s)| matches!(s, crate::tree::FolderState::Ok))
        .filter_map(|(p, _)| {
            crate::machines::folder_probe::read_git_origin(Path::new(p)).map(|o| (p.clone(), o))
        })
        .collect();
    let no_git = folders
        .iter()
        .filter(|(p, s)| {
            matches!(s, crate::tree::FolderState::Ok) && crate::tree::outside_git(Path::new(p))
        })
        .map(|(p, _)| p.clone())
        .collect();
    Ok(Reply::ProjectFolders {
        folders,
        origins,
        no_git,
    })
}

/// The picked folder is checked on disk off the registry lock, as an added one; the edit runs under it.
pub fn serve(registry: &Mutex<Sessions>, from: &str, to: &str) -> Response {
    let to = crate::tree::located_within(to)?;
    registry
        .lock()
        .map_err(|_| "session registry unavailable")?
        .project_locate(from, &to)
}

/// What a file holds; `None`: there is no file.
type Held = Option<Vec<u8>>;
/// Files as they were before the edit, and as the edit wrote them.
/// The last field: how the task database goes back.
struct Before(
    Vec<(PathBuf, Held, Option<Held>)>,
    Option<crate::ledger::WayBack>,
);
impl Before {
    fn read(path: &Path) -> Result<Held, String> {
        // A regular file only, with sessions.json's own size cap: a link is not read through, and a FIFO planted at a
        // store's name cannot hold the registry lock.
        match store::open_regular(path).and_then(|file| store::read_capped(file, 64 << 20)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    fn keep(&mut self, path: PathBuf) -> Result<(), String> {
        let old = Self::read(&path)?;
        self.0.push((path, old, None));
        Ok(())
    }
    /// A step of the edit ended, also with an error: what the files named `names` hold now is its work.
    fn wrote<T>(&mut self, names: &[&str], done: Result<T, String>) -> Result<T, String> {
        for (path, old, own) in &mut self.0 {
            if names.iter().any(|name| path.ends_with(name)) {
                *own = Self::read(path).ok().filter(|now| now != old);
            }
        }
        done
    }
    /// Every file that still holds what the edit wrote is as it was again. One that cannot be put back, or that another
    /// writer changed since, is logged.
    fn back(self) {
        if let Some(Err(e)) = self.1.map(|back| back()) {
            eprintln!("locate: the tasks were not put back: {e}");
        }
        for (path, old, own) in self.0 {
            let put = match old {
                now if Self::read(&path).is_ok_and(|held| held == now) => Ok(()),
                _ if own.is_none() || Self::read(&path).ok() != own => {
                    Err("it does not hold what the move wrote".into())
                }
                Some(bytes) => store::atomic_write(&path, &bytes),
                None => match fs::remove_file(&path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                    _ => Ok(()),
                },
            };
            if let Err(e) = put {
                eprintln!("locate: {} was not put back: {e}", path.display());
            }
        }
    }
}

/// A session row as it was: its id, `project`, `repo` and `cwd`.
type RowBefore = (String, PathBuf, Option<PathBuf>, PathBuf);
/// The session runs in `folder`, or in a linked worktree of it.
fn of(e: &Entry, folder: &Path) -> bool {
    e.meta.project == folder || e.meta.repo.as_deref() == Some(folder)
}

impl Sessions {
    fn project_locate(&mut self, from: &str, to: &str) -> Response {
        let tree = self.tree.as_ref().map_err(Clone::clone)?;
        if store::kept_aside(&self.home, "sessions.json") {
            return Err(
                "a set-aside sessions.json is kept: its sessions would stay at the old folder"
                    .into(),
            );
        }
        let known = tree_projects(self);
        if known.contains(to) {
            return Err(ALREADY.into());
        }
        if !known.contains(from) {
            return Err("unknown project".into());
        }
        let (old, new) = (Path::new(from), Path::new(to));
        let running = |e: &Entry| of(e, old) && e.meta.state == SessionState::Running;
        if self.entries.values().any(running) {
            return Err(RUNNING.into());
        }
        let next = tree.moved(from, to)?;
        let home = self.home.clone();
        // From before the first copy to the end, the way back too: a proposal or an answer waits for the whole move.
        let mut notes = crate::notes::Notes::open(&home).moving()?;
        notes.check(old, new)?;
        let mut before = Before(vec![], None);
        let icons = [old, new].map(|p| crate::projects::icon_files(&home, p));
        // With the task database the old file is only kept: nothing is read from it or written there.
        let files = crate::database::of(&home)?.is_none();
        for file in STORES
            .into_iter()
            .filter(|f| files || *f != "ledger.json")
            .map(|f| home.join(f))
            .chain(icons.concat())
        {
            before.keep(file)?;
        }
        let plan = crate::ledger::road::Moving::begin(&home, old, new).ready()?;
        let rows = self.rows_located(old, new);
        match self.stores_located(old, new, &next, &mut notes, &mut before) {
            Ok(settings) => {
                room::located(self, old, new);
                self.tree = Ok(next.clone());
                crate::tree::notify(&home, &next);
                self.settings = settings.unwrap_or_else(|| self.settings.clone());
                for icon in crate::projects::icon_files(&home, old) {
                    let _ = fs::remove_file(icon); // its copy is at the new name
                }
                if let Err(e) = plan.finish(true) {
                    eprintln!("{e}");
                }
                Ok(Reply::ProjectLocated {
                    project: to.into(),
                    tree: next,
                })
            }
            Err(e) => {
                before.back();
                if let Err(e) = plan.finish(false) {
                    eprintln!("{e}");
                }
                notes.back();
                crate::ledger::Ledger::raise_all();
                self.schedules = crate::schedule::Schedules::load(&home);
                for (id, project, repo, cwd) in rows {
                    let closing = self.close_hold.closing.as_mut().map(|c| &mut c.entry);
                    let row = closing.filter(|e| e.meta.id == id);
                    if let Some(entry) = row.or(self.entries.get_mut(&id)) {
                        (entry.meta.project, entry.meta.cwd) = (project, cwd);
                        entry.meta.repo = repo;
                    }
                }
                Err(e)
            }
        }
    }

    /// The project's session rows (the one in its close-undo window too) at the new folder; what they were, to put back.
    /// A session in a linked worktree of the project keeps its own folder; only the repository it is drawn under moves.
    fn rows_located(&mut self, from: &Path, to: &Path) -> Vec<RowBefore> {
        let closing = self.close_hold.closing.as_mut().map(|c| &mut c.entry);
        let mine = self.entries.values_mut().chain(closing);
        mine.filter(|e| of(e, from))
            .map(|e| {
                let m = &mut e.meta;
                let was = (
                    m.id.clone(),
                    m.project.clone(),
                    m.repo.clone(),
                    m.cwd.clone(),
                );
                if m.repo.as_deref() == Some(from) {
                    m.repo = Some(to.into());
                }
                if m.project == from {
                    m.project = to.into();
                    m.cwd = moved_path(&m.cwd, from, to).unwrap_or_else(|| m.cwd.clone());
                }
                was
            })
            .collect()
    }

    /// Every store on disk at the new path, each through its own writer. The settings to hold when they changed.
    fn stores_located(
        &mut self,
        from: &Path,
        to: &Path,
        tree: &crate::tree::Tree,
        notes: &mut crate::notes::Moving,
        before: &mut Before,
    ) -> Result<Option<Settings>, String> {
        let home = self.home.clone();
        before.wrote(&["tree.toml"], tree.save(&home))?;
        let settings = settings_located(&home, from, to);
        let settings = before.wrote(&["settings.json"], settings)?;
        let ledger = crate::ledger::Ledger::open(&home).locate(from, to);
        before.1 = before.wrote(&["ledger.json"], ledger)?;
        let answers = task_answers::locate(&home, from, to);
        before.wrote(&["task-answers.json"], answers)?;
        notes.go(from, to)?;
        let team = crate::team::Team::open(&home).locate(from, to);
        before.wrote(&["team/team.json", "team/bots.json"], team)?;
        let worktrees = worktrees_located(&home, from, to);
        before.wrote(&["worktrees.json"], worktrees)?;
        // Grants fail closed: the old folder's are dropped, none is carried to the new one.
        let tokens = crate::tokens::revoke_project(&home, from);
        before.wrote(&["tokens.json"], tokens)?;
        let approvals = setup_approval_dropped(&home, from);
        before.wrote(&["approvals.json"], approvals)?;
        let schedules = self.schedules.locate(from, to); // moved switched off
        before.wrote(&["schedules.json"], schedules)?;
        let sessions = self.save();
        before.wrote(&["sessions.json"], sessions)?;
        for (old, new) in crate::projects::icon_files(&home, from)
            .into_iter()
            .zip(crate::projects::icon_files(&home, to))
        {
            let _ = fs::remove_file(&new); // an icon left by a project removed from this folder
            let copied = match store::read_regular(&old) {
                Ok(bytes) => store::atomic_write(&new, &bytes),
                Err(_) => Ok(()),
            };
            before.wrote(&[&new.to_string_lossy()], copied)?;
        }
        // Last, as a rename has no way back here: nothing after it can fail.
        // shortcut: a room already at the new folder (of a project removed from it) stays, and this project's room is
        // left where it was; merge the two logs if someone meets it.
        crate::room::Log::open(&home, from).mend()?;
        let rooms = [from, to].map(|p| crate::room::Log::open(&home, p).dir().to_path_buf());
        if rooms[0].is_dir() && !rooms[1].exists() {
            fs::rename(&rooms[0], &rooms[1]).map_err(|e| format!("room: {e}"))?;
        }
        Ok(settings)
    }
}

/// The repo setup script's approval of the old folder is forgotten: the new folder's script is asked about again.
fn setup_approval_dropped(home: &Path, from: &Path) -> Result<(), String> {
    let setup = crate::approval::SubjectKind::Setup;
    let name = crate::approval::setup_name(from);
    crate::approval::store::update(home, |approvals| {
        let had = approvals.find(setup, &name).is_some();
        approvals.remove(setup, &name);
        Ok(had)
    })
}

/// settings.json with the project's own values under the new path: its setup scripts and shared files. Its
/// verified-yes switches (`permission_answers`, `agent_answers`) are dropped, not moved. None when it holds none of them.
fn settings_located(home: &Path, from: &Path, to: &Path) -> Result<Option<Settings>, String> {
    let (Some(from), Some(to)) = (from.to_str(), to.to_str()) else {
        return Ok(None);
    };
    let path = home.join("settings.json");
    let mut file = settings_file(&path)?;
    let mut changed = false;
    for (at, moves) in [
        ("/features/worktree.scripts", true),
        ("/features/worktree.shared", true),
        ("/permission_answers", false),
        ("/agent_answers", false),
    ] {
        let map = file.pointer_mut(at).and_then(|v| v.as_object_mut());
        let Some(map) = map else { continue };
        if moves {
            if let Some(value) = map.remove(from) {
                map.insert(to.into(), value);
                changed = true;
            }
            continue;
        }
        // A switch is dropped in every spelling of the old folder, so none is left to be read there again.
        let before = map.len();
        map.retain(|k, _| {
            !super::settings::linked_worktree::same_folder(Path::new(k), Path::new(from))
        });
        changed |= map.len() != before;
    }
    if !changed {
        return Ok(None);
    }
    let next =
        serde_json::from_value(file.clone()).map_err(|e| format!("invalid settings: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
    store::write_capped(&path, &bytes, store::SETTINGS_READ_MAX)?;
    Ok(Some(next))
}

/// worktrees.json under its own lock, as every worktree operation: the project's records, and their folders when the
/// worktrees lie inside the project. Git's own links of a moved repository are the user's `git worktree repair`.
fn worktrees_located(home: &Path, from: &Path, to: &Path) -> Result<(), String> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let file = home.join("worktrees.json");
    if !file.exists() {
        return Ok(());
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(home.join("worktrees.lock"))
        .map_err(|e| e.to_string())?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if std::time::Instant::now() >= until {
            return Err(WORKTREE_BUSY.into());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let Some(bytes) = read_worktree_store(&file)? else {
        return Ok(());
    };
    let mut disk: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid worktree store: {e}"))?;
    let records = disk.get_mut("worktrees").and_then(|w| w.as_array_mut());
    let mut changed = false;
    for record in records.into_iter().flatten() {
        if record
            .get("project")
            .and_then(|p| p.as_str())
            .map(Path::new)
            != Some(from)
        {
            continue;
        }
        for key in ["project", "path", "root"] {
            let at = record.get(key).and_then(|p| p.as_str()).map(Path::new);
            if let Some(next) = at.and_then(|p| moved_path(p, from, to)) {
                record[key] = serde_json::json!(next);
                changed = true;
            }
        }
    }
    if changed {
        let bytes = serde_json::to_vec_pretty(&disk).map_err(|e| e.to_string())?;
        store::atomic_write(&file, &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "locate_tests.rs"]
mod back_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn home(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nunchiro-locate-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn read(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn both_switches_drop_every_spelling_of_the_moved_project() {
        let dir = home("switches");
        let old = json!({"permission_answers": {"/w/old-blog/": true, "/w/api": true},
            "agent_answers": {"/w/old-blog": true}});
        fs::write(dir.join("settings.json"), old.to_string()).unwrap();
        let (from, to) = (Path::new("/w/old-blog"), Path::new("/w/blog-2024"));
        let next = settings_located(&dir, from, to).unwrap().unwrap();
        assert!(next.agent_answers.is_empty());
        assert_eq!(next.permission_answers.len(), 1);
        assert_eq!(
            read(&dir.join("settings.json")),
            json!({"permission_answers": {"/w/api": true}, "agent_answers": {}})
        );
    }

    #[test]
    fn settings_and_worktrees_follow_the_project_and_its_grants_are_dropped() {
        let dir = home("stores");
        let (old, new, other) = (
            Path::new("/w/old-blog"),
            Path::new("/w/blog-2024"),
            "/w/api",
        );
        // settings.json: the project's own values move; another project's, and a value that only looks alike, stay.
        let scripts = json!({"setup": "make"});
        fs::write(
            dir.join("settings.json"),
            json!({"keep_awake": true, "permission_answers": {"/w/old-blog": true, other: true},
                "features": {"worktree.scripts": {"/w/old-blog": scripts, "/w/old-blog-2": scripts},
                    "worktree.shared": {other: {"files": [], "sparse": ["a"]}}, "editor.app": "/w/old-blog"}})
            .to_string(),
        )
        .unwrap();
        let next = settings_located(&dir, old, new).unwrap().unwrap();
        // The verified-yes switch is dropped, not moved; another project's stays.
        assert_eq!(next.permission_answers.get(new), None);
        assert_eq!(next.permission_answers.len(), 1);
        assert_eq!(
            read(&dir.join("settings.json")),
            json!({"keep_awake": true, "permission_answers": {other: true},
                "features": {"worktree.scripts": {"/w/blog-2024": scripts, "/w/old-blog-2": scripts},
                    "worktree.shared": {other: {"files": [], "sparse": ["a"]}}, "editor.app": "/w/old-blog"}})
        );
        assert!(settings_located(&dir, old, new).unwrap().is_none());

        // worktrees.json: the project's records, and a worktree folder inside the project; another project's stay.
        let record = |project: &str, path: &str| json!({"project": project, "path": path, "branch": "b", "label": "l", "root": "/wt"});
        fs::write(
            dir.join("worktrees.json"),
            json!({"version": 1, "worktrees": [record("/w/old-blog", "/wt/old-blog/a"),
                record("/w/old-blog", "/w/old-blog/.wt/b"), record(other, "/w/old-blog/x")]})
            .to_string(),
        )
        .unwrap();
        worktrees_located(&dir, old, new).unwrap();
        assert_eq!(
            read(&dir.join("worktrees.json"))["worktrees"],
            json!([
                record("/w/blog-2024", "/wt/old-blog/a"),
                record("/w/blog-2024", "/w/blog-2024/.wt/b"),
                record(other, "/w/old-blog/x")
            ])
        );

        // tokens.json: a token limited to the project is revoked; one for every project is as it was.
        let real = fs::canonicalize(&dir).unwrap();
        let (mine, secret) =
            crate::tokens::create(&dir, crate::tokens::Scope::Read, Some(&real), None).unwrap();
        let (all, _) = crate::tokens::create(&dir, crate::tokens::Scope::Read, None, None).unwrap();
        crate::tokens::revoke_project(&dir, &real).unwrap();
        let listed = crate::tokens::list(&dir).unwrap();
        assert_eq!(listed.iter().map(|t| &t.id).collect::<Vec<_>>(), [&all.id]);
        assert!(
            crate::tokens::verify(&dir, &secret).is_none(),
            "{}",
            mine.id
        );

        // approvals.json: the old folder's setup-script approval is forgotten and the new folder has none; another
        // project's stays.
        let script = "pnpm install";
        let hash = crate::approval::setup_status(&dir, old, old, script)
            .unwrap()
            .hash;
        for project in [old, Path::new(other)] {
            crate::approval::grant_setup(&dir, project, project, script, &hash).unwrap();
        }
        setup_approval_dropped(&dir, old).unwrap();
        let state = |p: &Path| {
            crate::approval::setup_status(&dir, p, p, script)
                .unwrap()
                .state
        };
        use crate::approval::State;
        assert_eq!(
            [state(old), state(new), state(Path::new(other))],
            [State::Unapproved, State::Unapproved, State::Approved]
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
