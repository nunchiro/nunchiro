//! The compressed copies beside the database: when one is made, which ones stay, and the way back from one.
//!
//! They stand in `<database>.copies` as `<number>-<unix milliseconds>-<store id>.db.gz`. The number gives the order: a clock can
//! go back. After a restore the database is another store, and its copies never count for those of the one before.
use crate::{Store, check_copy, home::step, schema};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// So long after the oldest copy that stands each hour, then each day. The oldest is the last one of the first day.
const HOURLY: i64 = 14 * DAY;
/// Holds the time in the name of what is kept, from before the first rename until the new database has its name.
const MOVING: &str = "moving";
const NEWEST: usize = 24;
/// Besides the newest: the last copy of each of so many days that have one.
const DAYS: usize = 30;
/// A copy of another Mac never takes the last of this disk.
const LEAVE: u64 = 5 << 30;

#[derive(Clone, Debug, PartialEq)]
pub struct StoreCopy {
    pub number: u64,
    /// When it was made, in unix milliseconds.
    pub at: i64,
    /// The id of the store that it was made from.
    pub store: String,
    pub path: PathBuf,
}
/// What `put_back` did. The caller now writes the new id and the head into its own state.
#[derive(Debug, PartialEq)]
pub struct PutBack {
    /// The time of the copy.
    pub at: i64,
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

fn now() -> i64 {
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    at.map_or(0, |d| d.as_millis() as i64)
}
fn folder(db: &Path) -> PathBuf {
    schema::beside(db, ".copies")
}
fn there(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        found => found.map(|_| true),
    }
}
/// The free bytes of the disk that holds this folder.
#[allow(clippy::unnecessary_cast)] // the types differ between macOS and Linux
fn spare(folder: &Path) -> io::Result<u64> {
    #[cfg(test)]
    if let Some(left) = crate::tests::copies::LEFT.get() {
        return Ok(left);
    }
    let path = CString::new(folder.as_os_str().as_bytes())?;
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live locals; statvfs writes only `found`.
    if unsafe { libc::statvfs(path.as_ptr(), &mut found) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(found.f_bavail as u64 * found.f_frsize as u64)
}
/// Asked before the work, so that a full disk never looks like a damaged copy.
fn room(folder: &Path, what: &str, need: u64) -> Result<(), String> {
    let left = spare(folder).map_err(said("the free space cannot be read"))?;
    let mb = |n: u64| n.div_ceil(1 << 20);
    (left >= need).then_some(()).ok_or_else(|| {
        let (need, left) = (mb(need), left >> 20);
        format!("not enough space {what}: it needs {need} MB, {left} MB are free")
    })
}

/// All copies of this database, the newest first. Nothing is opened. A link in the place of the folder is refused here, so
/// before anything is offered or cleaned.
pub fn copies(db: &Path) -> Result<Vec<StoreCopy>, String> {
    let io = said("the copies of the task database cannot be listed");
    let mut all = vec![];
    let folder = folder(&schema::real(db)?);
    if !there(&folder).map_err(&io)? {
        return Ok(all);
    }
    if !fs::symlink_metadata(&folder).map_err(&io)?.is_dir() {
        return Err("the folder of the copies is a link or no folder".into());
    }
    for entry in fs::read_dir(folder).map_err(&io)? {
        let entry = entry.map_err(&io)?;
        if !entry.file_type().map_err(&io)?.is_file() {
            continue;
        }
        all.extend(named(entry.path()));
    }
    all.sort_by_key(|c| std::cmp::Reverse(c.number));
    Ok(all)
}
fn named(path: PathBuf) -> Option<StoreCopy> {
    let name = path.file_name()?.to_str()?.strip_suffix(".db.gz")?;
    let mut parts = name.splitn(3, '-');
    let (number, at) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let store = parts.next()?.to_string();
    Some(StoreCopy {
        number,
        at,
        store,
        path,
    })
}
/// Only the copies of this store, or of the one that made the newest copy.
fn of_store(mut all: Vec<StoreCopy>, store: Option<&str>) -> Vec<StoreCopy> {
    let Some(newest) = all.first() else {
        return all;
    };
    let store = store.unwrap_or(&newest.store).to_string();
    all.retain(|c| c.store == store);
    all
}
/// The id becomes a part of a file name.
fn plain_id(store: &str) -> Result<(), String> {
    let plain = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
    (!store.is_empty() && store.len() <= 64 && store.bytes().all(plain))
        .then_some(())
        .ok_or("the store id is not valid".into())
}
/// Makes a private folder, or takes the one that stands. A link in its place would lead the copies away.
pub(crate) fn own_folder(path: &Path) -> Result<(), String> {
    let made = fs::DirBuilder::new().mode(0o700).create(path);
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    let why = made
        .err()
        .map_or(io::ErrorKind::NotADirectory, |e| e.kind());
    Err(format!("the folder of the copies cannot be made: {why}"))
}
/// Gives a checked copy its name beside the others, and removes those that are too many.
fn keep(db: &Path, packed: &Path, at: i64, store: &str) -> Result<(), String> {
    plain_id(store)?;
    let all = copies(db)?;
    let number = all.first().map_or(1, |c| c.number + 1);
    let mut all = of_store(all, Some(store));
    // One that is sent again, because its answer was lost, stands already.
    if let Some(last) = all.first().filter(|last| last.at == at)
        && same(packed, &last.path).map_err(said("the copy cannot be read"))?
    {
        return Ok(());
    }
    let path = folder(db).join(format!("{number:08}-{at}-{store}.db.gz"));
    let stands = fs::rename(packed, &path).and_then(|()| sync_folder(&path));
    stands.map_err(said("the copy did not get its name"))?;
    let store = store.into();
    all.insert(
        0,
        StoreCopy {
            number,
            at,
            store,
            path,
        },
    );
    for old in too_many(&all) {
        // One that stays is tried again after the next copy.
        let _ = fs::remove_file(&old.path);
    }
    Ok(())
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

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (old_file(a)?, old_file(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![], vec![]);
    loop {
        x.clear();
        y.clear();
        (&mut a).take(1 << 20).read_to_end(&mut x)?;
        (&mut b).take(1 << 20).read_to_end(&mut y)?;
        if x != y || x.is_empty() {
            return Ok(x == y);
        }
    }
}

/// The two side files of one piece of work; what a stop left of them goes first.
struct Work {
    folder: PathBuf,
    db: PathBuf,
    packed: PathBuf,
    /// What must stay free on the disk after the unpacking.
    leave: u64,
}
impl Work {
    fn at(folder: &Path) -> Self {
        let work = Self {
            folder: folder.into(),
            db: folder.join("work.db"),
            packed: folder.join("work.gz"),
            leave: 0,
        };
        work.clean();
        work
    }
    fn clean(&self) {
        schema::remove(&self.db);
        let _ = fs::remove_file(&self.packed);
    }
    fn pack(&self) -> io::Result<()> {
        let new = new_file(&self.packed)?;
        let mut new = GzEncoder::new(new, Compression::default());
        io::copy(&mut old_file(&self.db)?, &mut new)?;
        new.finish()?.sync_all()
    }
    /// The packed file is read once to its end first: the checksum there finds
    /// damage, and every later error is one of this Mac and not of the copy.
    fn unpack(&self, from: &Path) -> Result<(String, i64), Bad> {
        schema::remove(&self.db);
        let stop = |what| move |e| Bad::Stop(said(what)(e));
        let open = || old_file(from).map_err(stop("the copy cannot be opened"));
        let size = io::copy(&mut GzDecoder::new(open()?), &mut io::sink());
        let size = size.map_err(|e| match e.kind() {
            io::ErrorKind::InvalidInput
            | io::ErrorKind::InvalidData
            | io::ErrorKind::UnexpectedEof => Bad::Damaged,
            _ => stop("the copy cannot be read")(e),
        })?;
        let need = size + (1 << 20) + self.leave;
        room(&self.folder, "for the copy", need).map_err(Bad::Stop)?;
        let mut new = new_file(&self.db).map_err(stop("the copy cannot be unpacked"))?;
        let done = io::copy(&mut GzDecoder::new(open()?), &mut new);
        done.map_err(stop("the copy cannot be unpacked"))?;
        let found = check_copy(&self.db);
        #[cfg(test)]
        let found = crate::tests::copies::CHECK.take().map_or(found, Err);
        found.map_err(
            |e| match schema::of_this_mac(&e) || schema::is_other_version(&e) {
                true => Bad::Stop(e),
                false => Bad::Damaged,
            },
        )
    }
}
/// Only a damaged copy may be passed over for an older one.
enum Bad {
    Damaged,
    Stop(String),
}
impl From<Bad> for String {
    fn from(bad: Bad) -> Self {
        match bad {
            Bad::Damaged => "the copy is damaged".into(),
            Bad::Stop(why) => why,
        }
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
        if !due(&of_store(copies(&self.path)?, Some(self.id())), now) {
            return Ok(None);
        }
        let folder = folder(&self.path);
        own_folder(&folder)?;
        let work = Work::at(&folder);
        let size = ["", "-wal"].map(|end| fs::metadata(schema::beside(&self.path, end)));
        let size: u64 = size.into_iter().flatten().map(|m| m.len()).sum();
        room(&folder, "for a copy of the task database", size * 2)?;
        let head = self.copy(&work.db)?;
        work.pack().map_err(said("the copy cannot be packed"))?;
        if work.unpack(&work.packed)? != (self.id().into(), head) {
            return Err("the packed copy is not the database".into());
        }
        keep(&self.path, &work.packed, now, self.id())?;
        Ok(Some(head))
    }
}

/// The newest copy that can really be put back, to show its date when the database cannot be opened. It changes nothing in the
/// database. An error also when a running core has the database, and when space is missing: an older copy is no answer to that.
///
/// Only among the copies of `store`. None: that id cannot be read, so the store of the newest copy counts.
pub fn newest_good(db: &Path, store: Option<&str>) -> Result<Option<StoreCopy>, String> {
    let db = schema::real(db)?;
    let all = of_store(copies(&db)?, store);
    if all.is_empty() {
        return Ok(None);
    }
    let _owner = schema::own(&db)?;
    replaceable(&db)?;
    let work = Work::at(&folder(&db));
    for copy in all {
        match work.unpack(&copy.path) {
            Ok(_) => return Ok(Some(copy)),
            Err(Bad::Damaged) => {}
            Err(stop) => return Err(stop.into()),
        }
    }
    Ok(None)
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
    place(&db, &copy.path, copy.at, id, || Ok(()))
}
/// As `put_back`, from a file that stands anywhere. `ready` runs when the file is found good, before anything is moved.
pub(crate) fn put_back_file(
    db: &Path,
    file: &Path,
    id: &str,
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<PutBack, String> {
    let db = schema::real(db)?;
    let _owner = schema::own(&db)?;
    replaceable(&db)?;
    let made = || {
        let made = fs::metadata(file).and_then(|m| m.modified()).ok()?;
        Some(made.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
    };
    let at = named(file.into()).map(|c| c.at).or_else(made);
    own_folder(&folder(&db))?;
    place(&db, file, at.unwrap_or(0), id, ready)
}
fn place(
    db: &Path,
    from: &Path,
    at: i64,
    id: &str,
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<PutBack, String> {
    let work = Work::at(&folder(db));
    work.unpack(from)?;
    let head = schema::renew(&work.db, id)?;
    ready()?;
    let moved = || {
        let kept = aside(db)?;
        fs::rename(&work.db, db)?;
        sync_folder(db)?;
        // One that stays is no fault: it counts only while there is no database.
        let _ = fs::remove_file(folder(db).join(MOVING));
        Ok(kept)
    };
    let kept = moved().map_err(said("the restored database did not get its name"))?;
    Ok(PutBack { at, head, kept })
}
/// The file goes first: a stop in the middle leaves no database, and never a new one beside an old log, which SQLite would
/// play into it. The next try goes on under the same name, because the log holds saves that the file does not have yet.
fn aside(db: &Path) -> io::Result<Option<PathBuf>> {
    let name = |at: i64| schema::beside(db, &format!(".kept-{at}"));
    let ends = ["", "-wal", "-shm"];
    let any = |of: &Path| -> io::Result<bool> {
        let all: io::Result<Vec<bool>> = ends
            .iter()
            .map(|end| there(&schema::beside(of, end)))
            .collect();
        Ok(all?.contains(&true))
    };
    let mark = folder(db).join(MOVING);
    let begun = fs::read_to_string(&mark)
        .ok()
        .and_then(|at| at.parse().ok());
    let to = match begun {
        Some(at) if !there(db)? => name(at),
        _ => {
            let mut at = now();
            while any(&name(at))? {
                at += 1;
            }
            let _ = fs::remove_file(&mark);
            let mut new = new_file(&mark)?;
            new.write_all(at.to_string().as_bytes())?;
            new.sync_all()?;
            sync_folder(&mark)?;
            name(at)
        }
    };
    for end in ends {
        let (from, to) = (schema::beside(db, end), schema::beside(&to, end));
        if there(&from)? {
            if there(&to)? {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)?;
        }
        step(&format!("aside{end}"));
    }
    sync_folder(db)?;
    Ok(any(&to)?.then_some(to))
}

/// What another Mac says of its copy before it sends it.
#[derive(Clone, Debug)]
pub struct Told {
    /// When the copy was made, in unix milliseconds.
    pub at: i64,
    /// The size of the packed file.
    pub bytes: u64,
    pub store: String,
    pub head: i64,
}
/// A copy that is on its way from another Mac. It gets its name only when it is whole and good; dropped before that, it is gone.
pub struct Arriving {
    db: PathBuf,
    told: Told,
    left: u64,
    file: File,
    packed: PathBuf,
}
impl Arriving {
    /// `db` only gives the name of the folder: no database stands there.
    pub(crate) fn begin(db: &Path, told: Told) -> Result<Self, String> {
        plain_id(&told.store)?;
        let db = schema::real(db)?;
        let folder = folder(&db);
        own_folder(&folder)?;
        // What a stop left of the last one goes first: it holds the space that this one needs.
        let packed = folder.join("arriving.gz");
        let _ = fs::remove_file(&packed);
        let need = told.bytes.saturating_add(LEAVE);
        room(&folder, "for a copy of another Mac", need)?;
        let file = new_file(&packed).map_err(said("the copy cannot be written"))?;
        let left = told.bytes;
        Ok(Self {
            db,
            told,
            left,
            file,
            packed,
        })
    }
    pub fn add(&mut self, piece: &[u8]) -> Result<(), String> {
        let left = self.left.checked_sub(piece.len() as u64);
        self.left = left.ok_or("the copy is longer than announced")?;
        self.file
            .write_all(piece)
            .map_err(said("the copy cannot be written"))
    }
    /// The same check as at a start. Ok: the copy is on the disk under its name.
    pub fn finish(self) -> Result<(), String> {
        if self.left > 0 {
            return Err("the copy is not complete".into());
        }
        self.file
            .sync_all()
            .map_err(said("the copy cannot be written"))?;
        let mut work = Work::at(&folder(&self.db));
        work.leave = LEAVE;
        if work.unpack(&self.packed)? != (self.told.store.clone(), self.told.head) {
            return Err("the copy is not the one that was announced".into());
        }
        keep(&self.db, &self.packed, self.told.at, &self.told.store)
    }
}
impl Drop for Arriving {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.packed);
    }
}
