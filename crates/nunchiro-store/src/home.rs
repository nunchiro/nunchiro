//! Which data of a home count, the old files or the database, and the move from one to the other. The caller holds the lock
//! of the home (`lock_path`) during every call, so nothing else writes there.
use crate::{
    Arriving, Counts, OldFiles, PutBack, Store, StoreCopy, Told, copies, form, import::plain,
    newest_good, schema,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind::NotFound, Write},
    os::unix::fs::{OpenOptionsExt, symlink},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const DATABASE: &str = "nunchiro.db";
/// Made under this name, so a stop can never leave half a database under the real one.
const SIDE: &str = "nunchiro.db.new";
/// Written last in a move. Without it the old files count.
const STATE: &str = "store.state";
/// Stands while a move is not finished. Only then may a start throw a database away: a lost state file alone must not
/// cost the work of weeks.
const MOVING: &str = "store.moving";
/// The copies of other Macs, in a folder for each. Its name begins as the database does, so the same rules protect it.
const FROM: &str = "nunchiro.db.from";
const SOURCES: usize = 4;
const LOCK: &str = "core.lock";
const NEW_LOCK: &str = "core.v2.lock";
const RECORD: &str = "core.start.json";
const NEW_RECORD: &str = "core.v2.start.json";

const OTHER: &str = "is from another version of Nunchiro";

#[derive(Serialize, Deserialize)]
struct Known {
    v: u32,
    store: String,
    schema: u32,
    /// The database never ends below this number. An older copy put in its place does.
    head: i64,
    /// The time of the move, or of the copy that was put back.
    #[serde(rename = "moved_at")]
    since: i64,
}

/// The lock file of a core. Open it without `create` when it is not `core.lock`: a start can be taking it away.
pub fn lock_path(home: &Path) -> PathBuf {
    let new = home.join(NEW_LOCK);
    if there(&new).unwrap_or(true) {
        new
    } else {
        home.join(LOCK)
    }
}
/// Where a core keeps how it was started.
pub fn record_path(home: &Path) -> PathBuf {
    let old = home.join(RECORD);
    if folder(&old) {
        home.join(NEW_RECORD)
    } else {
        old
    }
}

/// Whether the database counts. A database that no state file names is an error, never "the old files count": they can be
/// weeks old by then. Only the mark of a move that was not finished makes it a leftover.
pub fn moved(home: &Path) -> Result<bool, String> {
    if known(home)?.is_some() {
        return Ok(true);
    }
    let sees = |name| there(&home.join(name)).map_err(|e| said("the home cannot be read", &e));
    if !sees(MOVING)? && (sees(DATABASE)? || sees(NEW_LOCK)?) {
        return Err(format!(
            "{STATE} is missing, but this home uses the task database"
        ));
    }
    Ok(false)
}
/// The store of a home whose state file names it. None: the old files count. An error changes no data: the caller stops.
pub fn open(home: &Path) -> Result<Option<Store>, String> {
    let Some(known) = known(home)? else {
        return moved(home).map(|_| None);
    };
    let store = Store::open(&home.join(DATABASE))?;
    let head = store.read().n;
    if store.id() != known.store {
        return Err("this task database is not the one that was used last".into());
    }
    if head < known.head {
        let known = known.head;
        return Err(format!(
            "the task database ends at change {head}, and change {known} was saved already"
        ));
    }
    Ok(Some(store))
}
/// As `open`, once at the start of a core. It also ends a move that was stopped: before the state file the old files still
/// hold everything, after it only the tidying is left.
pub fn start(home: &Path) -> Result<Option<Store>, String> {
    let store = open(home)?;
    if store.is_some() {
        bar(home).map_err(|e| said("older apps cannot be kept out", &e))?;
        remove(home, &[MOVING]).map_err(|e| said("the end of the move", &e))?;
    } else {
        undo(home)?;
    }
    Ok(store)
}
/// Raises the last known number: at a clean stop, and after each copy.
pub fn known_head(home: &Path, n: i64) -> Result<(), String> {
    let mut now = known(home)?.ok_or("this home does not use the task database")?;
    if n > now.head {
        now.head = n;
        save(home, &now)?;
    }
    Ok(())
}

/// The newest good copy for the refusal of `start`, with the database closed. None: no copy, or a copy is no answer, because
/// the old files count or the state file is from a newer app.
pub fn offer(home: &Path) -> Result<Option<StoreCopy>, String> {
    if !uses_database(home).unwrap_or(false) {
        return Ok(None);
    }
    let store = known(home).ok().flatten().map(|known| known.store);
    newest_good(&home.join(DATABASE), store.as_deref())
}
/// Puts this copy in the place of the database, only after the user said so. The state file is last: after a stop before it
/// the next start refuses and offers again.
pub fn put_back(home: &Path, number: u64, id: &str) -> Result<PutBack, String> {
    if !uses_database(home)? {
        return Err("this home uses its files".into());
    }
    let back = copies::put_back(&home.join(DATABASE), number, id)?;
    step("back");
    keep_state(home, &back)?;
    restored(home, id, back.head).map(|()| back)
}
/// A state file that cannot be read goes beside the database of before, and is never written over.
fn keep_state(home: &Path, back: &PutBack) -> Result<(), String> {
    if known(home).is_ok() {
        return Ok(());
    }
    let kept = back.kept.as_ref().and_then(|k| k.file_name()?.to_str());
    let mut name = format!("{}.state", kept.unwrap_or("nunchiro.db.kept-0"));
    let moved = (|| {
        while there(&home.join(&name))? {
            name.push_str("-1");
        }
        fs::rename(home.join(STATE), home.join(&name))?;
        sync(home)
    })();
    moved.map_err(|e| said(&format!("{STATE} cannot be kept"), &e))
}
/// As `put_back`, from a file, for example a copy that another Mac kept. Also in a home that has no tasks yet.
pub fn put_back_file(home: &Path, file: &Path, id: &str) -> Result<PutBack, String> {
    let used = uses_database(home)?;
    if !used {
        for name in [
            "ledger.json",
            "board.json",
            form::ARCHIVE,
            "roads",
            "packages",
            MOVING,
            DATABASE,
        ] {
            if there(&home.join(name)).map_err(|e| said("the home cannot be read", &e))? {
                return Err(format!(
                    "this home has tasks already ({name}): use an empty home"
                ));
            }
        }
    }
    // Only for a good file: a home that keeps older apps out and has no database does not start. Each time, also in a home
    // that is used: the try before can have stopped in the middle of it.
    let ready = || bar(home).map_err(|e| said("older apps cannot be kept out", &e));
    let back = copies::put_back_file(&home.join(DATABASE), file, id, ready)?;
    step("back");
    keep_state(home, &back)?;
    restored(home, id, back.head).map(|()| back)
}
/// The place for a copy of another Mac. `source` is one plain name: the caller checked it. This home may use its files.
pub fn arriving(home: &Path, source: &str, told: Told) -> Result<Arriving, String> {
    let from = home.join(FROM);
    copies::own_folder(&from)?;
    let folder = from.join(source);
    let io = |e| said("the copies of other Macs cannot be listed", &e);
    if !there(&folder).map_err(io)? && fs::read_dir(&from).map_err(io)?.count() >= SOURCES {
        return Err(format!(
            "the copies of {SOURCES} other Macs are kept here already: remove the folder of one in {FROM}"
        ));
    }
    copies::own_folder(&folder)?;
    Arriving::begin(&folder.join(DATABASE), told)
}
/// A state file that is lost or unreadable is no reason against a copy; one of a newer app is.
fn uses_database(home: &Path) -> Result<bool, String> {
    let sees = |name| there(&home.join(name)).map_err(|e| said("the home cannot be read", &e));
    match known(home) {
        Ok(Some(_)) => Ok(true),
        Err(e) if e.ends_with(OTHER) => Err(e),
        _ => Ok(!sees(MOVING)? && sees(NEW_LOCK)?),
    }
}
/// After a copy was put in the place of the database: from now on that one counts. The caller opens it afterwards.
pub fn restored(home: &Path, id: &str, head: i64) -> Result<(), String> {
    first_state(home, id, head)
}
fn first_state(home: &Path, id: &str, head: i64) -> Result<(), String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let state = Known {
        v: 1,
        store: id.into(),
        schema: schema::SCHEMA,
        head,
        since: now.map_or(0, |d| d.as_millis() as i64),
    };
    save(home, &state)
}

/// The first half of a move: the database under a side name, compared with the files. Another program can look at it
/// before `finish`; a start of the core in between throws it away.
pub fn prepare(old: &OldFiles, id: &str) -> Result<Counts, String> {
    let home = &old.home;
    not_moved(home)?;
    undo(home)?;
    write(home, MOVING, b"").map_err(|e| said("the mark of the move", &e))?;
    step("marked");
    let counts = old.import(&home.join(SIDE), id)?;
    step("imported");
    Ok(counts)
}
/// The second half. It compares again, so a change of the files since `prepare` stops it. The state file is last: after any
/// stop or error before it, the next start takes the rest back.
pub fn finish(old: &OldFiles) -> Result<Counts, String> {
    let home = &old.home;
    not_moved(home)?;
    if !there(&home.join(MOVING)).map_err(|e| said("the mark of the move", &e))? {
        return Err("no database is prepared".into());
    }
    let counts = old.check(&home.join(SIDE))?;
    // A program that still reads the database can keep changes in its log, and the rename would leave them behind.
    let log = fs::metadata(home.join(format!("{SIDE}-wal")));
    if log.is_ok_and(|log| log.len() > 0) {
        return Err("another program has the new database open".into());
    }
    step("checked");
    let moved = fs::rename(home.join(SIDE), home.join(DATABASE)).and_then(|()| sync(home));
    moved.map_err(|e| said("the database cannot get its name", &e))?;
    step("named");
    bar(home).map_err(|e| said("older apps cannot be kept out", &e))?;
    let store = Store::open(&home.join(DATABASE))?;
    first_state(home, store.id(), store.read().n)?;
    step("moved");
    // The move is done; the next start takes the mark away when this cannot.
    let _ = remove(home, &[MOVING]);
    Ok(counts)
}
fn not_moved(home: &Path) -> Result<(), String> {
    (!moved(home)?)
        .then_some(())
        .ok_or("this home uses the task database already".into())
}

fn undo(home: &Path) -> Result<(), String> {
    let marked = there(&home.join(MOVING)).map_err(|e| said("the home cannot be read", &e))?;
    if !marked {
        return Ok(());
    }
    (|| {
        unbar(home)?;
        for name in [DATABASE, SIDE] {
            for end in ["", "-wal", "-shm"] {
                remove(home, &[&format!("{name}{end}")])?;
            }
        }
        remove(home, &[&format!("{SIDE}.lock")])?;
        sync(home)?;
        remove(home, &[MOVING])
    })()
    .map_err(|e| said("a move that was stopped cannot be taken back", &e))
}

/// An app from before the database must not start here: it would show the old files and change them. It opens its lock
/// without following a link. And it cannot write its start record over a folder; that also holds in a copy of the home in
/// which the link became a file.
fn bar(home: &Path) -> io::Result<()> {
    let (old, new, side) = (
        home.join(LOCK),
        home.join(NEW_LOCK),
        home.join("core.lock.new"),
    );
    if !there(&new)? {
        // The same file under a second name, so the lock that the caller holds counts for both.
        fs::hard_link(&old, &new)?;
        step("lock");
    }
    if !fs::symlink_metadata(&old).is_ok_and(|m| m.is_symlink()) {
        remove(home, &["core.lock.new"])?;
        symlink(NEW_LOCK, &side)?;
        fs::rename(&side, &old)?;
        step("link");
    }
    let (old, new) = (home.join(RECORD), home.join(NEW_RECORD));
    if !folder(&old) {
        if there(&old)? {
            fs::rename(&old, &new)?;
            step("record");
        }
        fs::create_dir(&old)?;
        step("folder");
    }
    sync(home)
}
fn unbar(home: &Path) -> io::Result<()> {
    if folder(&home.join(RECORD)) {
        fs::remove_dir(home.join(RECORD))?;
    }
    for (new, old) in [(NEW_RECORD, RECORD), (NEW_LOCK, LOCK)] {
        if there(&home.join(new))? {
            fs::rename(home.join(new), home.join(old))?;
        }
    }
    // A rename between two names of one file leaves both.
    remove(home, &[NEW_LOCK, "core.lock.new"])
}

fn known(home: &Path) -> Result<Option<Known>, String> {
    let Some(bytes) = plain(home, STATE)? else {
        return Ok(None);
    };
    let known: Option<Known> = serde_json::from_slice(&bytes).ok();
    match known {
        Some(k) if (k.v, k.schema) == (1, schema::SCHEMA) => Ok(Some(k)),
        Some(_) => Err(format!("{STATE} {OTHER}")),
        None => Err(format!("{STATE} cannot be read")),
    }
}
fn save(home: &Path, known: &Known) -> Result<(), String> {
    let bytes = serde_json::to_vec(known).map_err(|_| format!("{STATE} cannot be written"))?;
    write(home, STATE, &bytes).map_err(|e| said(&format!("{STATE} cannot be written"), &e))
}
/// Whole or not at all, and on the disk when it answers.
fn write(home: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let side = format!("{name}.new");
    remove(home, &[&side])?;
    let mut new = OpenOptions::new();
    let mut file = new
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(home.join(&side))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(home.join(&side), home.join(name))?;
    sync(home)
}
fn sync(home: &Path) -> io::Result<()> {
    File::open(home)?.sync_all()
}
fn there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
fn remove(home: &Path, names: &[&str]) -> io::Result<()> {
    for name in names {
        match fs::remove_file(home.join(name)) {
            Err(e) if e.kind() != NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}
fn said(what: &str, e: &io::Error) -> String {
    format!("{what}: {}", e.kind())
}
#[cfg(not(test))]
pub(crate) fn step(_: &str) {}
/// The stop test ends a process of its own here, as a power cut or a forced quit does.
#[cfg(test)]
pub(crate) use crate::tests::home::step;
