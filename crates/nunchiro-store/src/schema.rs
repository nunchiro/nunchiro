//! The tables, and how a file is made and opened.
use crate::state::State;
use rusqlite::{Connection, OpenFlags, config::DbConfig};
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const SCHEMA: u32 = 1;
/// "NUNC" in the header of the file.
const APPLICATION: u32 = 0x4e55_4e43;
const TABLES: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE project (id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('folder', 'home')),
  path TEXT UNIQUE, last_path TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE record (kind TEXT NOT NULL, key TEXT NOT NULL, place INTEGER NOT NULL, project TEXT REFERENCES project (id),
  body TEXT NOT NULL CHECK (json_valid(body)), n INTEGER NOT NULL, PRIMARY KEY (kind, key)) STRICT, WITHOUT ROWID;
CREATE TABLE line (source TEXT NOT NULL, place INTEGER NOT NULL, why TEXT NOT NULL CHECK (why IN ('ok', 'damaged', 'unknown')),
  ends INTEGER NOT NULL CHECK (ends IN (0, 1)), project TEXT REFERENCES project (id), bytes BLOB NOT NULL, PRIMARY KEY (source, place)) STRICT, WITHOUT ROWID;
CREATE TABLE save (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, who TEXT NOT NULL,
  started TEXT NOT NULL CHECK (started IN ('button', 'command', 'schedule', 'rule', 'unknown', 'import')), why TEXT,
  app TEXT NOT NULL, token INTEGER NOT NULL) STRICT;
CREATE TABLE change (n INTEGER PRIMARY KEY, save INTEGER NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL,
  was TEXT CHECK (json_valid(was)), now TEXT CHECK (json_valid(now)), stays INTEGER CHECK (stays IN (0, 1))) STRICT;
CREATE TABLE words (n INTEGER PRIMARY KEY, save INTEGER NOT NULL, at INTEGER NOT NULL, who TEXT NOT NULL, session TEXT,
  whose TEXT NOT NULL CHECK (whose IN ('owner', 'review')), kind TEXT NOT NULL, key TEXT NOT NULL, part TEXT NOT NULL,
  text TEXT NOT NULL, heard INTEGER NOT NULL CHECK (heard IN (0, 1)), outside TEXT) STRICT;
CREATE TABLE to_send (id TEXT PRIMARY KEY, place INTEGER NOT NULL, kind TEXT NOT NULL CHECK (kind IN ('quota', 'after', 'take', 'legacy')),
  dest TEXT NOT NULL, body TEXT NOT NULL, due INTEGER NOT NULL, state TEXT NOT NULL CHECK (state IN ('waiting', 'held')),
  save INTEGER NOT NULL) STRICT, WITHOUT ROWID;
";

/// The number of the last change and of the last save, and the random token of that save: two programs can give the same
/// numbers, but not the same token.
pub(crate) fn numbers(db: &Connection) -> rusqlite::Result<(i64, i64, i64)> {
    let sql = "SELECT CAST(h.value AS INTEGER), CAST(s.value AS INTEGER),
               coalesce((SELECT token FROM save WHERE id = CAST(s.value AS INTEGER)), 0)
               FROM meta h, meta s WHERE h.key = 'head' AND s.key = 'save'";
    db.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
}

pub(crate) fn id(db: &Connection) -> rusqlite::Result<String> {
    db.query_row("SELECT value FROM meta WHERE key = 'store'", [], |r| {
        r.get(0)
    })
}

/// The words of SQLite and of its crate can hold a path or a value, so only the code goes on.
pub(crate) fn plain(what: &str, e: &rusqlite::Error) -> String {
    match e.sqlite_error() {
        Some(e) => format!("{what}: SQLite error {}", e.extended_code),
        None => format!("{what}: an unexpected value"),
    }
}

/// One owner of the database, also against a second one in this process: two would answer each other's saves. The lock
/// file is never removed, else two owners could hold two files of one name.
pub(crate) fn own(path: &Path) -> Result<File, String> {
    let mut lock = OpenOptions::new();
    let lock = lock.create(true).truncate(false).read(true).write(true);
    let lock = lock.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    let file = lock.open(beside(path, ".lock"));
    let file = file.map_err(|e| format!("the lock of the task database: {}", e.kind()))?;
    // A program that a former owner was just starting holds the lock for a moment more.
    for _ in 0..20 {
        if file.try_lock().is_ok() {
            return Ok(file);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("the task database is open already".into())
}

pub(crate) fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(end);
    name.into()
}

/// SQLite refuses a link anywhere in the path, and macOS has links above its temporary folder.
pub(crate) fn real(path: &Path) -> Result<PathBuf, String> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err("the database needs a folder and a name".into());
    };
    let folder = folder.canonicalize();
    Ok(folder
        .map_err(|e| format!("the folder of the task database: {}", e.kind()))?
        .join(name))
}

/// A new empty store. A stop in the middle leaves a file that `look` refuses or that has no tables: make it under
/// another name and rename it.
pub(crate) fn create(path: &Path, id: &str) -> Result<(), String> {
    drop(free(path)?);
    let done = tables(path, id).and_then(|()| synced(path));
    done.inspect_err(|_| remove(path))
}
/// Only for a file that this process has just made.
pub(crate) fn remove(path: &Path) {
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(beside(path, end));
    }
}
fn tables(path: &Path, id: &str) -> Result<(), String> {
    let db = connect(path, true)?;
    (|| {
        db.execute_batch(&format!("BEGIN IMMEDIATE; {TABLES}"))?;
        for (key, value) in [
            ("store", id),
            ("head", "0"),
            ("save", "0"),
            ("complete_from", "1"),
            ("settled", "0"),
        ] {
            db.execute("INSERT INTO meta VALUES (?1, ?2)", [key, value])?;
        }
        db.execute_batch(&format!(
            "PRAGMA application_id = {APPLICATION}; PRAGMA user_version = {SCHEMA}; COMMIT;"
        ))?;
        empty_at_close(&db, true)?;
        db.close().map_err(|(_, e)| e)
    })()
    .map_err(|e| plain("the task database cannot be made", &e))
}
/// Moves everything from the log into the file. The close does it too, but it hides an error, as of a full disk, and then
/// the file alone is not complete.
pub(crate) fn emptied(db: &Connection) -> Result<(), String> {
    let busy = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        r.get::<_, bool>(0)
    });
    match busy {
        Ok(false) => Ok(()),
        Ok(true) => Err("the log of the task database is in use".into()),
        Err(e) => Err(plain("the log of the task database cannot be emptied", &e)),
    }
}
fn io(e: std::io::Error) -> String {
    format!("the task database cannot be written: {}", e.kind())
}
/// Never over a file that stands there.
fn free(path: &Path) -> Result<File, String> {
    let mut new = OpenOptions::new();
    let file = new.write(true).create_new(true).mode(0o600).open(path);
    file.map_err(io)
}
fn synced(path: &Path) -> Result<(), String> {
    File::open(path).and_then(|f| f.sync_all()).map_err(io)?;
    let folder = File::open(path.parent().unwrap_or(Path::new(".")));
    folder.and_then(|f| f.sync_all()).map_err(io)
}

/// An error leaves no file.
pub(crate) fn copy(db: &Connection, to: &Path) -> Result<(), String> {
    let to = real(to)?;
    let name = to.to_str().ok_or("the name of the copy is no text")?;
    drop(free(&to)?);
    let done = db.execute("VACUUM INTO ?1", [name]);
    let done = done.map_err(|e| plain("the copy failed", &e));
    done.and_then(|_| synced(&to)).inspect_err(|_| {
        let _ = std::fs::remove_file(&to);
    })
}
/// Would a start accept it? Its id and its last number. It is only read.
pub fn check_copy(copy: &Path) -> Result<(String, i64), String> {
    read(copy).map(|(id, state)| (id, state.n))
}
/// The whole state in one moment, also beside the owner. It changes nothing, and it can only delay the emptying of the log.
pub(crate) fn read(path: &Path) -> Result<(String, State), String> {
    let path = real(path)?;
    look(&path)?;
    let sql = |e| plain("the task database cannot be read", &e);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut db = Connection::open_with_flags(&path, flags).map_err(sql)?;
    in_memory(&db).map_err(sql)?;
    let moment = db.transaction().map_err(sql)?;
    State::checked(&moment)
}
/// A new store from a copy, at a free path. An error leaves no store.
pub fn restore(copy: &Path, to: &Path, new: &str) -> Result<i64, String> {
    let to = real(to)?;
    let _owner = own(&to)?;
    let mut file = free(&to)?;
    let done = File::open(copy).and_then(|mut from| std::io::copy(&mut from, &mut file));
    let done = done.map_err(io).and_then(|_| renew(&to, new));
    done.inspect_err(|_| remove(&to))
}
/// Makes a new store of this file, which nobody else has open. It gets a new id, because numbers after the copy were given
/// already. What was to send is held, because it may have been sent, but not the end of a wait for the quota: a second one does
/// no harm, and without it the task waits for ever. Afterwards all of it is in the file, on the disk.
pub(crate) fn renew(path: &Path, new: &str) -> Result<i64, String> {
    crate::save::short("the store id", new, 64)?;
    let (old, head) = check_copy(path)?;
    if old == new {
        return Err("a restored store needs a new id".into());
    }
    let db = connect(path, false)?;
    let sql = |e| plain("the copy cannot be restored", &e);
    db.execute("UPDATE meta SET value = ?1 WHERE key = 'store'", [new])
        .map_err(sql)?;
    let held = "UPDATE to_send SET state = 'held' WHERE kind <> 'quota' AND NOT (kind = 'legacy' AND id LIKE 'quota-%')";
    db.execute(held, []).map_err(sql)?;
    // Tasks that were made after the copy are lost, but sessions, commits and people still name them. No other file shows
    // all of their numbers, so the counter goes further than any hour or day of work does.
    let further = "UPDATE record SET body = CAST(json_extract(body, '$') + 1000 AS TEXT) WHERE kind = 'ledger' AND key = 'next'";
    db.execute(further, []).map_err(sql)?;
    emptied(&db)?;
    empty_at_close(&db, true).map_err(sql)?;
    db.close().map_err(|(_, e)| sql(e))?;
    synced(path)?;
    Ok(head)
}

/// Is this a store, by the header of the main file? SQLite itself can change a file that it only opens. The log can hold a
/// newer header: `connect` looks again.
pub(crate) fn look(path: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("the task database cannot be read: {}", e.kind());
    // A second name has its own lock and its own log, so two owners could write one file.
    if std::fs::symlink_metadata(path).map_err(io)?.nlink() > 1 {
        return Err("the task database has a second name (hard link)".into());
    }
    let mut head = [0; 100];
    let mut read = OpenOptions::new();
    read.read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = read.open(path).and_then(|mut f| f.read_exact(&mut head));
    file.map_err(io)?;
    let word = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    if !head.starts_with(b"SQLite format 3\0") || word(68) != APPLICATION || head[16..18] != [16, 0]
    {
        return Err("this is no task database of Nunchiro".into());
    }
    version(word(60))
}
const OTHER: &str = "the task database has version";
pub(crate) fn is_other_version(error: &str) -> bool {
    error.starts_with(OTHER)
}
fn version(found: u32) -> Result<(), String> {
    if found == SCHEMA {
        return Ok(());
    }
    let known = format!("this build reads {SCHEMA}");
    Err(format!("{OTHER} {found}, {known}"))
}

/// Whether the last close moves the log into the file. Off until the file is known to be ours: that move is a write.
pub(crate) fn empty_at_close(db: &Connection, on: bool) -> rusqlite::Result<()> {
    let off = DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE;
    db.set_db_config(off, !on).map(drop)
}

pub(crate) fn connect(path: &Path, new: bool) -> Result<Connection, String> {
    let sql = |e| plain("the task database cannot be opened", &e);
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(path, flags).map_err(sql)?;
    empty_at_close(&db, false).map_err(sql)?;
    if !new {
        let now = |name| db.pragma_query_value(None, name, |r| r.get(0)).map_err(sql);
        if now("application_id")? != APPLICATION {
            return Err("this is no task database of Nunchiro".into());
        }
        version(now("user_version")?)?;
    }
    settings(&db).map_err(sql)?;
    Ok(db)
}
fn settings(db: &Connection) -> rusqlite::Result<()> {
    // Another program in the file is an error at once, never a wait under the locks of the caller.
    db.busy_timeout(Duration::ZERO)?;
    db.pragma_update(None, "journal_mode", "wal")?;
    // Below FULL a power cut can lose the last saves, and their numbers would be given again.
    db.pragma_update(None, "synchronous", "full")?;
    db.pragma_update(None, "fullfsync", true)?;
    db.pragma_update(None, "checkpoint_fullfsync", true)?;
    // The log is emptied by `Store` only: SQLite would do it inside a save.
    db.pragma_update(None, "wal_autocheckpoint", 0)?;
    // A page that leaves the cache early is written twice, and then the space counted before a save is too small.
    db.pragma_update(None, "cache_spill", false)?;
    in_memory(db)?;
    db.pragma_update(None, "foreign_keys", true)
}
/// The check counts the whole history. On a full disk a temporary file for that would stop a start.
fn in_memory(db: &Connection) -> rusqlite::Result<()> {
    db.pragma_update(None, "temp_store", "memory")
}

pub(crate) fn healthy(db: &Connection) -> Result<(), String> {
    let said = db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0));
    match said {
        Ok(s) if s == "ok" => Ok(()),
        Err(e) if of_this_mac(&plain("", &e)) => Err(plain("the task database cannot be read", &e)),
        _ => Err("the task database is damaged".into()),
    }
}
/// Does this error of `plain` say something about this Mac (memory, rights, a busy or full disk, input and output), and
/// nothing about the file? Then it is no proof of damage.
pub(crate) fn of_this_mac(error: &str) -> bool {
    use rusqlite::ffi::*;
    let code = error.rsplit_once("SQLite error ");
    let code = code.and_then(|(_, code)| code.parse::<i32>().ok());
    code.is_some_and(|code| {
        let mac = [
            SQLITE_PERM,
            SQLITE_BUSY,
            SQLITE_LOCKED,
            SQLITE_NOMEM,
            SQLITE_READONLY,
            SQLITE_IOERR,
            SQLITE_FULL,
            SQLITE_CANTOPEN,
            SQLITE_AUTH,
        ];
        mac.contains(&(code & 0xff))
    })
}
