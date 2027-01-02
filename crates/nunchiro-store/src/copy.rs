//! One complete file of the store, its check, and a new store from it.
use crate::{Store, save::short, schema};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

pub(crate) fn said(what: &'static str) -> impl Fn(io::Error) -> String {
    move |e| format!("{what}: {}", e.kind())
}
pub(crate) fn new_file(path: &Path) -> io::Result<File> {
    let mut new = OpenOptions::new();
    new.write(true).create_new(true).mode(0o600).open(path)
}
pub(crate) fn old_file(path: &Path) -> io::Result<File> {
    let mut old = OpenOptions::new();
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    old.read(true).custom_flags(flags).open(path)
}
pub(crate) fn sync_folder(path: &Path) -> io::Result<()> {
    File::open(path.parent().unwrap_or(Path::new("."))).and_then(|f| f.sync_all())
}
/// The file and what SQLite puts beside it.
pub(crate) fn remove(path: &Path) {
    for end in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(schema::beside(path, end));
    }
}

impl Store {
    /// One complete file at a free path, without a log beside it. Saves wait for it, readers do not. The answer is its head.
    pub fn copy(&self, to: &Path) -> Result<i64, String> {
        let to = schema::real(to)?;
        drop(new_file(&to).map_err(said("the copy cannot be made"))?);
        let done = self.still(|db| {
            (|| {
                let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
                let mut new = Connection::open_with_flags(&to, flags)?;
                new.pragma_update(None, "journal_mode", "off")?;
                let step = Backup::new(db, &mut new)?.step(-1)?;
                new.close().map_err(|(_, e)| e)?;
                Ok((matches!(step, StepResult::Done), schema::numbers(db)?.0))
            })()
            .map_err(|e| schema::plain("the copy failed", &e))
        });
        let done = done.and_then(|(whole, head)| {
            let sync = || File::open(&to)?.sync_all().and_then(|()| sync_folder(&to));
            sync().map_err(said("the copy is not on the disk"))?;
            whole.then_some(head).ok_or("the copy is not whole".into())
        });
        done.inspect_err(|_| remove(&to))
    }
}

/// Is it a healthy store? Its id and its head.
pub fn check_copy(copy: &Path) -> Result<(String, i64), String> {
    let copy = schema::real(copy)?;
    schema::look(&copy)?;
    let db = schema::connect(&copy, false)?;
    schema::healthy(&db)?;
    (|| {
        let strays = db.prepare("PRAGMA foreign_key_check")?.exists([])?;
        let found = (schema::id(&db)?, schema::numbers(&db)?.0);
        // Without this the close leaves an empty log beside the file.
        schema::empty_at_close(&db, true)?;
        Ok((strays, found))
    })()
    .map_err(|e| schema::plain("the copy cannot be read", &e))
    .and_then(|(strays, found)| match strays {
        true => Err("the copy names a project that it does not hold".into()),
        false => Ok(found),
    })
}

/// A new store at a free path. It gets a new id, because its numbers after the head were given before. Everything to send is
/// held: nobody knows what was sent after the copy.
pub fn restore(copy: &Path, to: &Path, id: &str) -> Result<i64, String> {
    short("the store id", id, 64)?;
    let (old, head) = check_copy(copy)?;
    if old == id {
        return Err("a restored store needs a new id".into());
    }
    let to = schema::real(to)?;
    let mut new = new_file(&to).map_err(said("the restored database cannot be made"))?;
    let done = (|| {
        let bytes = old_file(copy).and_then(|mut old| io::copy(&mut old, &mut new));
        bytes.map_err(said("the restored database cannot be written"))?;
        let mut db = schema::connect(&to, false)?;
        (|| {
            let t = db.transaction()?;
            t.execute("UPDATE meta SET value = ?1 WHERE key = 'store'", [id])?;
            t.execute("UPDATE to_send SET state = 'held'", [])?;
            t.commit()?;
            schema::empty_at_close(&db, true)?;
            db.close().map_err(|(_, e)| e)
        })()
        .map_err(|e| schema::plain("the restored database cannot be changed", &e))?;
        // The close says nothing when it could not move the log into the file, and the caller renames only the file.
        if schema::beside(&to, "-wal").exists() {
            return Err("the restored database has changes outside its file".into());
        }
        let sync = new.sync_all().and_then(|()| sync_folder(&to));
        sync.map_err(said("the restored database is not on the disk"))
    })();
    done.map(|()| head).inspect_err(|_| remove(&to))
}
