//! The task database of a home, open once in this process. None while the old files count; the rule stands in
//! `nunchiro_store::home`.
use crate::store;
use nunchiro_store::{Counts, OldFiles, Store, home as place};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

pub use nunchiro_store::home::{moved, record_path};

static OPEN: Mutex<BTreeMap<PathBuf, Arc<Store>>> = Mutex::new(BTreeMap::new());

fn stores() -> MutexGuard<'static, BTreeMap<PathBuf, Arc<Store>>> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}
/// One home can have two names, for example through a link above it.
fn real(home: &Path) -> PathBuf {
    home.canonicalize().unwrap_or_else(|_| home.into())
}
fn take(
    home: &Path,
    open: fn(&Path) -> Result<Option<Store>, String>,
) -> Result<Option<Arc<Store>>, String> {
    let (key, mut stores) = (real(home), stores());
    if let Some(store) = stores.get(&key) {
        return Ok(Some(store.clone()));
    }
    let store = open(&key)?.map(Arc::new);
    if let Some(store) = &store {
        stores.insert(key, store.clone());
    }
    Ok(store)
}

/// None: the old files count. An error: neither counts for certain, so refuse, change nothing and say it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the saving functions are its first callers")
)]
pub(crate) fn of(home: &Path) -> Result<Option<Arc<Store>>, String> {
    take(home, place::open)
}
/// Once at the start of a core, under its lock and before anything else of the home changes. The store closes with the
/// answer, also when the start fails later.
pub(crate) fn start(home: &Path) -> Result<Running, String> {
    take(home, place::start).map(|_| Running(real(home)))
}
pub(crate) struct Running(PathBuf);
impl Drop for Running {
    fn drop(&mut self) {
        let store = stores().remove(&self.0);
        if let Some(store) = store
            && let Err(e) = known_head(&self.0, store.read().n)
        {
            eprintln!("task database: {e}");
        }
    }
}
/// Raises the last known number, so that an older copy in the place of the database is found at the next start.
pub(crate) fn known_head(home: &Path, n: i64) -> Result<(), String> {
    place::known_head(home, n)
}
/// The lock that a core holds for its whole life. `Err` holds what the system said.
pub(crate) fn lock(home: &Path) -> Result<Result<File, std::io::Error>, String> {
    let path = place::lock_path(home);
    let lock = OpenOptions::new()
        .create(path.ends_with("core.lock"))
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|e| format!("core.lock: {e}"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(Err(std::io::Error::last_os_error()));
    }
    Ok(Ok(lock))
}

/// The move of a home, in two halves, so that another program can compare the database with the files in between. No core
/// runs during either.
pub fn move_home(home: &Path, half: &str) -> Result<Counts, String> {
    let half: fn(&OldFiles) -> Result<Counts, String> = match half {
        "prepare" => |old| place::prepare(old, &store::new_id()?),
        "finish" => place::finish,
        _ => return Err("usage: nunchiro store prepare|finish".into()),
    };
    // The shell of an agent can outlive the core, with or without the variable.
    if std::env::var_os("NUNCHIRO_SESSION").is_some()
        || crate::peer::self_under_holder().unwrap_or(true)
    {
        return Err("only the owner moves a home, in a terminal outside Nunchiro".into());
    }
    let _lock = lock(home)?.map_err(|_| "a core runs on this home: stop it first")?;
    let sessions = store::load_all(home)?.0;
    let sessions = sessions
        .iter()
        .filter_map(|s| s.project.to_str().map(String::from))
        .collect();
    let old = OldFiles {
        home: home.into(),
        user: std::env::var("HOME").map_err(|_| "HOME is not set")?,
        // The name of a plan file says only the hash of its project.
        projects: crate::tree::Tree::load(home)?
            .known(&sessions)
            .into_iter()
            .collect(),
    };
    half(&old)
}

#[cfg(test)]
mod tests;
