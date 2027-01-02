//! The tables, and how a file is made and opened.
use rusqlite::{Connection, OpenFlags};
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

const SCHEMA: u32 = 1;
/// "NUNC" in the header of the file.
const APPLICATION: u32 = 0x4e55_4e43;
const TABLES: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE project (id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('folder', 'home')),
  path TEXT UNIQUE, last_path TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE record (kind TEXT NOT NULL, key TEXT NOT NULL, place INTEGER NOT NULL, project TEXT REFERENCES project (id),
  body TEXT NOT NULL, n INTEGER NOT NULL, PRIMARY KEY (kind, key)) STRICT, WITHOUT ROWID;
CREATE TABLE line (source TEXT NOT NULL, place INTEGER NOT NULL, why TEXT NOT NULL CHECK (why IN ('ok', 'damaged', 'tail')),
  project TEXT REFERENCES project (id), bytes BLOB NOT NULL, PRIMARY KEY (source, place)) STRICT, WITHOUT ROWID;
CREATE TABLE change (n INTEGER PRIMARY KEY, save INTEGER NOT NULL, at INTEGER NOT NULL, who TEXT NOT NULL,
  started TEXT NOT NULL CHECK (started IN ('button', 'command', 'schedule', 'rule', 'unknown')), why TEXT,
  app TEXT NOT NULL, kind TEXT NOT NULL, key TEXT NOT NULL, was TEXT, now TEXT) STRICT;
CREATE TABLE words (n INTEGER PRIMARY KEY, save INTEGER NOT NULL, at INTEGER NOT NULL, who TEXT NOT NULL, session TEXT,
  whose TEXT NOT NULL CHECK (whose IN ('owner', 'review')), kind TEXT NOT NULL, key TEXT NOT NULL, part TEXT NOT NULL,
  text TEXT NOT NULL, heard INTEGER NOT NULL CHECK (heard IN (0, 1)), outside TEXT) STRICT;
CREATE TABLE to_send (id TEXT PRIMARY KEY, kind TEXT NOT NULL CHECK (kind IN ('quota', 'after', 'take', 'legacy')),
  dest TEXT NOT NULL, body TEXT NOT NULL, due INTEGER NOT NULL, state TEXT NOT NULL CHECK (state IN ('waiting', 'held')),
  save INTEGER NOT NULL) STRICT, WITHOUT ROWID;
";

pub(crate) fn number(db: &Connection, key: &str) -> rusqlite::Result<i64> {
    let sql = "SELECT CAST(value AS INTEGER) FROM meta WHERE key = ?1";
    db.query_row(sql, [key], |r| r.get(0))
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
    Ok(folder.map_err(|e| e.to_string())?.join(name))
}

/// A new empty store. A stop in the middle leaves a file that `look` refuses or that has no tables: make it under
/// another name and rename it.
pub(crate) fn create(path: &Path, id: &str) -> Result<(), String> {
    let mut new = OpenOptions::new();
    let file = new.write(true).create_new(true).mode(0o600).open(path);
    drop(file.map_err(|e| e.to_string())?);
    (|| {
        let db = connect(path)?;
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
        db.close().map_err(|(_, e)| e)
    })()
    .map_err(|e: rusqlite::Error| e.to_string())?;
    let folder = File::open(path.parent().unwrap_or(Path::new(".")));
    folder.and_then(|f| f.sync_all()).map_err(|e| e.to_string())
}

/// Is this a store of this version? Read from the header, because SQLite itself can change a file that it only opens.
pub(crate) fn look(path: &Path) -> Result<(), String> {
    let mut head = [0; 100];
    let mut read = OpenOptions::new();
    read.read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = read.open(path).and_then(|mut f| f.read_exact(&mut head));
    file.map_err(|e| format!("the task database cannot be read: {e}"))?;
    let word = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    if !head.starts_with(b"SQLite format 3\0") || word(68) != APPLICATION {
        return Err("this is no task database of Nunchiro".into());
    }
    match word(60) {
        SCHEMA => Ok(()),
        v => Err(format!(
            "the task database has version {v}, this build reads {SCHEMA}"
        )),
    }
}

pub(crate) fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(path, flags)?;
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
    db.pragma_update(None, "foreign_keys", true)?;
    Ok(db)
}

pub(crate) fn healthy(db: &Connection) -> Result<(), String> {
    let said = db.query_row("PRAGMA quick_check(1)", [], |r| r.get::<_, String>(0));
    match said {
        Ok(s) if s == "ok" => Ok(()),
        Ok(s) => Err(format!("the task database is damaged: {s}")),
        Err(e) => Err(format!("the task database is damaged: {e}")),
    }
}
