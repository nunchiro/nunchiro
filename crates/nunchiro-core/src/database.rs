//! The task database of a home, open once in this process. None while the old files count; the rule stands in
//! `nunchiro_store::home`.
use crate::store;
use nunchiro_store::{Counts, OldFiles, Store, StoreCopy, home as place};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

pub(crate) mod save;

pub use nunchiro_store::home::{moved, record_path};

/// Off until tasks are saved into the database and read from it everywhere: a version that still uses the files would work
/// on with old ones. The last of these changes sets it to true. The tests of this crate go around it.
const READY: bool = cfg!(test);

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
pub(crate) fn of(home: &Path) -> Result<Option<Arc<Store>>, String> {
    take(home, place::open)
}
/// Once at the start of a core, under its lock and before anything else of the home changes. The store closes with the
/// answer, also when the start fails later. A refusal names the newest good copy.
pub(crate) fn start(home: &Path) -> Result<Running, String> {
    if !READY && place::moved(home) == Ok(true) {
        return Err(
            "this version cannot use the task database of this home: open a newer Nunchiro".into(),
        );
    }
    let why = match take(home, place::start) {
        Ok(_) => return Ok(Running(real(home))),
        Err(why) => why,
    };
    Err(match needed(home) {
        Ok(Some(copy)) => format!(
            "{why}. Nothing was changed. The newest good copy is number {}, from {}. To put it back: nunchiro store restore {}",
            copy.number,
            local_time(copy.at),
            copy.number
        ),
        Ok(None) => why,
        Err(e) => format!("{why}. No copy can be offered now: {e}"),
    })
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
fn local_time(ms: i64) -> String {
    let t = ms.div_euclid(1000);
    let t = t + crate::usage::local_offset(t);
    let (year, month, day) = crate::usage::civil_from_days(t.div_euclid(86_400));
    let minute = t.rem_euclid(86_400) / 60;
    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02}",
        minute / 60,
        minute % 60
    )
}

/// A copy at once and then when it is time, in a thread of its own: no request waits for the packing. It ends with the store.
pub(crate) fn keep_copies(home: &Path) {
    let Ok(Some(store)) = of(home) else {
        return;
    };
    let (home, store) = (home.to_path_buf(), Arc::downgrade(&store));
    let run = move || {
        while let Some(store) = store.upgrade() {
            copy_when_due(&home, &store);
            drop(store);
            std::thread::sleep(std::time::Duration::from_secs(600));
        }
    };
    let made = std::thread::Builder::new()
        .name("store-copies".into())
        .spawn(run);
    if let Err(e) = made {
        eprintln!("copies of the task database: {e}");
    }
}
fn copy_when_due(home: &Path, store: &Store) {
    let head = store.copy_when_due();
    if let Err(e) = head.and_then(|n| n.map_or(Ok(()), |n| known_head(home, n))) {
        eprintln!("copy of the task database: {e}");
    }
}
/// The newest good copy, only when the database itself is refused. A start can also fail for another reason, and then a
/// copy in the place of a good database would lose work.
fn needed(home: &Path) -> Result<Option<StoreCopy>, String> {
    match place::open(home) {
        Ok(_) => Ok(None),
        Err(_) => place::offer(home),
    }
}
/// For the window, with the core stopped. Null: the database opens, so something else stopped the start. Else the copy, or
/// why there is none to offer, as a fixed word: the window says it in its own language. `begun`: a restore did not end, so
/// something was changed. `kept`: there is a file that could not be read.
pub fn offer(home: &Path) -> Result<serde_json::Value, String> {
    use serde_json::json;
    owner_only()?;
    if !READY {
        return Ok(serde_json::Value::Null);
    }
    let _lock = lock(home)?.map_err(|_| "a core runs on this home: stop it first")?;
    let Err(refused) = place::open(home) else {
        return Ok(serde_json::Value::Null);
    };
    // A newer app wrote it: that app is the answer, and no copy is.
    let newer = |why: &str| why.contains("version");
    let mut said = match place::offer(home) {
        _ if newer(&refused) => json!({"none": "version"}),
        Ok(Some(copy)) => json!({"number": copy.number, "at": copy.at}),
        Ok(None) => json!({"none": "copy"}),
        Err(why) if why.contains("space") => json!({"none": "space"}),
        Err(why) => return Err(why),
    };
    let begun = place::half_restored(home);
    let names = std::fs::read_dir(home).map_err(|e| format!("the home cannot be read: {e}"))?;
    let mut names = names.flatten().map(|e| e.file_name());
    said["kept"] = names
        .any(|name| match begun {
            true => name.to_string_lossy().starts_with("nunchiro.db.kept-"),
            false => name == "nunchiro.db",
        })
        .into();
    said["begun"] = begun.into();
    Ok(said)
}
/// Puts a copy back, for the owner and with the core stopped.
pub fn restore(home: &Path, number: u64) -> Result<String, String> {
    if !READY {
        return Err("the move is not ready in this version".into());
    }
    owner_only()?;
    let _lock = lock(home)?.map_err(|_| "a core runs on this home: stop it first")?;
    if let Ok(Some(_)) = place::open(home) {
        return Err("the task database opens, so no copy is put in its place".into());
    }
    let back = place::put_back(home, number, &store::new_id()?)?;
    let kept = back.kept.map_or("nothing was there before".into(), |path| {
        format!("the database of before stands in {}", path.display())
    });
    Ok(format!(
        "copy {number} from {} is back, up to change {}; {kept}",
        local_time(back.at),
        back.head
    ))
}
/// Raises the last known number, so that an older copy in the place of the database is found at the next start.
pub(crate) fn known_head(home: &Path, n: i64) -> Result<(), String> {
    // The copy and the stop can come together, and each reads the file before it writes.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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

/// The shell of an agent can outlive the core.
fn owner_only() -> Result<(), String> {
    if std::env::var_os("NUNCHIRO_SESSION").is_some() {
        return Err(
            "only the owner moves or restores a home, in a terminal outside Nunchiro".into(),
        );
    }
    Ok(())
}
/// The move of a home, in two halves, so that another program can compare the database with the files in between. No core
/// runs during either.
pub fn move_home(home: &Path, half: &str) -> Result<Counts, String> {
    let half: fn(&OldFiles) -> Result<Counts, String> = match half {
        "prepare" => |old| place::prepare(old, &store::new_id()?),
        "finish" => place::finish,
        _ => return Err("usage: nunchiro store prepare|finish|restore <number>".into()),
    };
    if !READY {
        return Err("the move is not ready in this version".into());
    }
    owner_only()?;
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
