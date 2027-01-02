//! The compressed copies beside the database: when one is made, which ones stay, and the way back from one.
//!
//! They stand in `<database>.copies` as `<number>-<unix milliseconds>.db.gz`. The number gives the order: a clock can go back.
use crate::{Store, check_copy, restore, schema};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// So long after the oldest copy that stands each hour, then each day. The oldest is the last one of the first day.
const HOURLY: i64 = 14 * DAY;
const NEWEST: usize = 24;
/// Besides the newest: the last copy of each of so many days that have one.
const DAYS: usize = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct StoreCopy {
    pub number: u64,
    /// When it was made, in unix milliseconds.
    pub at: i64,
    pub path: PathBuf,
}
/// What `put_back` did. The caller now writes the new id and the head into its own state.
#[derive(Debug, PartialEq)]
pub struct PutBack {
    pub head: i64,
    /// Where the database of before stands now, with its log beside it. Nothing removes it.
    pub kept: Option<PathBuf>,
}

fn said(what: &'static str) -> impl Fn(io::Error) -> String {
    move |e| format!("{what}: {}", e.kind())
}
fn new_file(path: &Path) -> io::Result<File> {
    let mut new = OpenOptions::new();
    new.write(true).create_new(true).mode(0o600).open(path)
}
fn old_file(path: &Path) -> io::Result<File> {
    let mut old = OpenOptions::new();
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    old.read(true).custom_flags(flags).open(path)
}
fn sync_folder(path: &Path) -> io::Result<()> {
    File::open(path.parent().unwrap_or(Path::new("."))).and_then(|f| f.sync_all())
}
/// The file and what the engine puts beside it.
fn remove(path: &Path) {
    for end in ["", "-wal", "-shm", ".lock"] {
        let _ = fs::remove_file(schema::beside(path, end));
    }
}

fn now() -> i64 {
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    at.map_or(0, |d| d.as_millis() as i64)
}
fn folder(db: &Path) -> PathBuf {
    schema::beside(db, ".copies")
}

/// All copies of this database, the newest first. Nothing is opened.
pub fn copies(db: &Path) -> Result<Vec<StoreCopy>, String> {
    let io = said("the copies of the task database cannot be listed");
    let mut all = vec![];
    let entries = match fs::read_dir(folder(&schema::real(db)?)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(all),
        entries => entries.map_err(&io)?,
    };
    for entry in entries {
        let path = entry.map_err(&io)?.path();
        let name = path.file_name().and_then(|n| n.to_str());
        let parts = name.and_then(|n| n.strip_suffix(".db.gz")?.split_once('-'));
        if let Some((number, at)) = parts
            && let (Ok(number), Ok(at)) = (number.parse(), at.parse())
        {
            all.push(StoreCopy { number, at, path });
        }
    }
    all.sort_by_key(|c| std::cmp::Reverse(c.number));
    Ok(all)
}

/// `all` has the newest first. A last copy from the future means that the clock went back.
pub(crate) fn due(all: &[StoreCopy], now: i64) -> bool {
    let (Some(last), Some(first)) = (all.first(), all.iter().map(|c| c.at).min()) else {
        return true;
    };
    let wait = if now - first < HOURLY { HOUR } else { DAY };
    last.at > now || now - last.at >= wait
}
pub(crate) fn too_many(all: &[StoreCopy]) -> Vec<&StoreCopy> {
    let mut days = BTreeSet::new();
    let gone = all.iter().enumerate().filter(|(i, c)| {
        let of_its_day = days.len() < DAYS && days.insert(c.at.div_euclid(DAY));
        *i >= NEWEST && !of_its_day
    });
    gone.map(|(_, c)| c).collect()
}

/// The two side files of one piece of work; what a stop left of them goes first.
struct Work {
    db: PathBuf,
    packed: PathBuf,
}
impl Work {
    fn at(folder: &Path) -> Self {
        let work = Self {
            db: folder.join("work.db"),
            packed: folder.join("work.gz"),
        };
        work.clean();
        work
    }
    fn clean(&self) {
        remove(&self.db);
        let _ = fs::remove_file(&self.packed);
    }
    fn pack(&self) -> io::Result<()> {
        let new = new_file(&self.packed)?;
        let mut new = GzEncoder::new(new, Compression::default());
        io::copy(&mut old_file(&self.db)?, &mut new)?;
        new.finish()?.sync_all()
    }
    /// The end of the packed file holds a checksum, so a damaged one is an error here.
    fn unpack(&self, from: &Path) -> Result<(String, i64), String> {
        remove(&self.db);
        let unpack = || {
            let mut old = GzDecoder::new(old_file(from)?);
            io::copy(&mut old, &mut new_file(&self.db)?)
        };
        unpack().map_err(said("the copy cannot be unpacked"))?;
        check_copy(&self.db)
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.clean();
    }
}

impl Store {
    /// Makes a copy when it is time for one and answers its head. Call it every few minutes from a thread that may wait for the
    /// disk, never under a lock: saves wait only for the first part, not for the packing and the check.
    pub fn copy_when_due(&self) -> Result<Option<i64>, String> {
        self.copy_at(now())
    }
    pub(crate) fn copy_at(&self, now: i64) -> Result<Option<i64>, String> {
        let _one = self.copying.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = copies(&self.path)?;
        if !due(&all, now) {
            return Ok(None);
        }
        let folder = folder(&self.path);
        let made = fs::DirBuilder::new().mode(0o700).create(&folder);
        if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            let why = made
                .err()
                .map_or(io::ErrorKind::NotADirectory, |e| e.kind());
            return Err(format!("the folder of the copies cannot be made: {why}"));
        }
        let work = Work::at(&folder);
        let head = self.copy(&work.db)?;
        work.pack().map_err(said("the copy cannot be packed"))?;
        if work.unpack(&work.packed)? != (self.id().into(), head) {
            return Err("the packed copy is not the database".into());
        }
        let number = all.first().map_or(1, |c| c.number + 1);
        let path = folder.join(format!("{number:08}-{now}.db.gz"));
        let stands = fs::rename(&work.packed, &path).and_then(|()| sync_folder(&path));
        stands.map_err(said("the copy did not get its name"))?;
        let at = now;
        all.insert(0, StoreCopy { number, at, path });
        for old in too_many(&all) {
            // One that stays is tried again after the next copy.
            let _ = fs::remove_file(&old.path);
        }
        Ok(Some(head))
    }
}

/// The newest copy that can really be put back, to show its date when the database cannot be opened. It changes nothing in the
/// database. An error also when a running core has the database: then there is nothing to put back.
pub fn newest_good(db: &Path) -> Result<Option<StoreCopy>, String> {
    let db = schema::real(db)?;
    let all = copies(&db)?;
    if all.is_empty() {
        return Ok(None);
    }
    let _owner = schema::own(&db)?;
    replaceable(&db)?;
    let work = Work::at(&folder(&db));
    Ok(all.into_iter().find(|c| work.unpack(&c.path).is_ok()))
}

/// An older app must not take the work of a newer one away.
fn replaceable(db: &Path) -> Result<(), String> {
    match schema::look(db) {
        Err(e) if schema::is_other_version(&e) => {
            Err("the task database belongs to another version of Nunchiro: use that one".into())
        }
        _ => Ok(()),
    }
}

/// Puts the copy of this number in the place of the database, only after the user said so. The database of before is moved
/// aside, never changed. Until the new one is whole on the disk, the old one stays where it is.
pub fn put_back(db: &Path, number: u64, id: &str) -> Result<PutBack, String> {
    let db = schema::real(db)?;
    let _owner = schema::own(&db)?;
    replaceable(&db)?;
    let copy = copies(&db)?.into_iter().find(|c| c.number == number);
    let copy = copy.ok_or("this copy is not there any more")?;
    let work = Work::at(&folder(&db));
    work.unpack(&copy.path)?;
    let new = folder(&db).join("restored.db");
    remove(&new);
    let head = restore(&work.db, &new, id)?;
    // A close says nothing when it could not move the log into the file, and only the file gets the name.
    if schema::beside(&new, "-wal").exists() {
        remove(&new);
        return Err("the restored database has changes outside its file".into());
    }
    let _ = fs::remove_file(schema::beside(&new, ".lock"));
    let moved = || {
        let kept = aside(&db)?;
        fs::rename(&new, &db)?;
        sync_folder(&db)?;
        Ok(kept)
    };
    let kept = moved().map_err(said("the restored database did not get its name"));
    let kept = kept.inspect_err(|_| remove(&new))?;
    Ok(PutBack { head, kept })
}
/// The file goes first: a stop in the middle leaves no database, and never a new one beside an old log, which SQLite would
/// play into it.
fn aside(db: &Path) -> io::Result<Option<PathBuf>> {
    let there = |path: &Path| fs::symlink_metadata(path).is_ok();
    let ends = ["", "-wal", "-shm"];
    let free = |at: &PathBuf| !ends.iter().any(|end| there(&schema::beside(at, end)));
    let names = (now()..).map(|at| schema::beside(db, &format!(".kept-{at}")));
    let to = names.into_iter().find(free).expect("numbers do not end");
    let mut kept = None;
    for end in ends {
        match fs::rename(schema::beside(db, end), schema::beside(&to, end)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
            Ok(()) => kept = Some(to.clone()),
        }
    }
    sync_folder(db)?;
    Ok(kept)
}
