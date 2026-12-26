//! What a limits-only read keeps in memory of each Codex rollout, so the next one reads only the lines written since. A
//! staffed start, a preview and the status bar all need these numbers, and nine days of rollouts are hundreds of
//! megabytes. The records hold no clock: `Tally` judges days, windows and passed resets at each look, so a look gives
//! what a full read gives. The caller still lists the folder and opens each file, so a removed or old file is not counted.
use super::{Event, Limit, Tally, codex, codex_meta, codex_model, codex_windows, next_line_end};
use std::{
    collections::BTreeMap,
    fs::{File, Metadata},
    io::{BufReader, Read, Seek, SeekFrom},
    os::unix::fs::{FileExt, MetadataExt},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The most bytes of records kept over all files: an agent writes these files, so their size is not ours to trust. A
/// file that does not fit is read whole each time.
const ROOM: usize = if cfg!(test) { 1 << 20 } else { 32 << 20 };
/// A file no read asked for in this time is dropped: it is removed, too old, or its account is gone.
const UNUSED: Duration = Duration::from_secs(60 * 60);
/// How many bytes before `Kept::end` must be unchanged for the file to count as the same one, grown.
/// Longer than a limits record, whose own end is the same in each one: the record's time is in it.
const MARK: u64 = 1 << 10;

static KEPT: Mutex<Files> = Mutex::new(Files {
    by_path: BTreeMap::new(),
    weight: 0,
});

struct Files {
    by_path: BTreeMap<PathBuf, Kept>,
    weight: usize,
}
impl Files {
    fn take(&mut self, path: &Path) -> Option<Kept> {
        let kept = self.by_path.remove(path)?;
        self.weight -= kept.weight;
        Some(kept)
    }
    /// `path` is held in a later state of the same file than `stamp`: another read opened it after this one.
    fn is_past(&self, path: &Path, stamp: &Stamp) -> bool {
        self.by_path.get(path).is_some_and(|held| {
            let held = &held.stamp;
            held.file == stamp.file && (held.changed, held.len) > (stamp.changed, stamp.len)
        })
    }
    /// The room is judged here, not when the read began: other reads put their files meanwhile.
    fn put(&mut self, path: &Path, mut kept: Kept) {
        if self.is_past(path, &kept.stamp) {
            return;
        }
        self.take(path);
        if self.weight + kept.weight > ROOM {
            return;
        }
        kept.used = Instant::now();
        self.weight += kept.weight;
        self.by_path.insert(path.to_path_buf(), kept);
    }
}

/// What the lines of one Codex rollout so far say about its next line.
#[derive(Clone, Default)]
pub(super) struct Rollout {
    previous_total: Option<u64>,
    model: Option<String>,
    meta: (Option<String>, Option<String>),
}
impl Rollout {
    pub(super) fn line(&mut self, line: &str) -> (Option<(i64, Windows)>, Option<Event>) {
        if let Some(m) = codex_model(line) {
            self.model = m;
            return (None, None);
        }
        if let Some(m) = codex_meta(line) {
            self.meta = m;
            return (None, None);
        }
        let turn = codex(line, &mut self.previous_total, &self.model, &self.meta);
        (codex_windows(line), turn)
    }
}

/// The windows of one `rate_limits` record as written, each with its length in minutes. No clock is in them, so they can
/// be kept and judged again later.
pub(super) type Windows = [Option<(u64, Limit)>; 2];

/// (session, weekly) of `windows`: a window of at most 12 h is the session's, a longer one the week's; one already
/// reset by `now` is none.
pub(super) fn ahead_of(windows: &Windows, now: i64) -> (Option<Limit>, Option<Limit>) {
    let (mut session, mut weekly) = (None, None);
    for (mins, limit) in windows.iter().flatten().filter(|w| w.1.resets_at > now) {
        if (1..=720).contains(mins) {
            session = Some(*limit);
        } else if *mins >= 7 * 24 * 60 {
            weekly = Some(*limit);
        }
    }
    (session, weekly)
}

enum Record {
    Limits(i64, Windows),
    Turn(Event),
}
impl Record {
    fn add_to(&self, tally: &mut Tally) {
        match self {
            Self::Limits(at, windows) => tally.limits(*at, windows),
            Self::Turn(e) => tally.event(e),
        }
    }
    fn weight(&self) -> usize {
        let model = match self {
            Self::Limits(..) => 0,
            Self::Turn(e) => e.model.as_ref().map_or(0, String::len),
        };
        size_of::<Self>() + model
    }
}

/// Which file, and which state of it. The change time also moves when a writer sets the modification time back.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    file: (u64, u64),
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
impl Stamp {
    fn of(meta: &Metadata) -> Self {
        Self {
            file: (meta.dev(), meta.ino()),
            len: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}

struct Kept {
    stamp: Stamp,
    used: Instant,
    records: Vec<Record>,
    /// How many of the last `records` come from a last line with no newline yet.
    unfinished: usize,
    /// Where the last complete line ends, the bytes before it, and what the lines up to there say about the next.
    end: u64,
    mark: Vec<u8>,
    rollout: Rollout,
    weight: usize,
}
impl Kept {
    fn new(stamp: Stamp) -> Self {
        Self {
            stamp,
            used: Instant::now(),
            records: vec![],
            unfinished: 0,
            end: 0,
            mark: vec![],
            rollout: Rollout::default(),
            weight: 0,
        }
    }
    /// `now` is this file with more bytes at its end.
    fn grew_to(&self, now: &Stamp, file: &File) -> bool {
        now.file == self.stamp.file
            && now.len > self.stamp.len
            && mark_at(file, self.end).as_ref() == Some(&self.mark)
    }
    /// Reads from `end` to the stamped length. False when the records are not all of the file: more than `room`, or
    /// the file got shorter or failed while it was read.
    fn read_on(
        &mut self,
        mut file: &File,
        buf: &mut Vec<u8>,
        tally: &mut Tally,
        room: usize,
    ) -> bool {
        if file.seek(SeekFrom::Start(self.end)).is_err() {
            return false;
        }
        let mut left = self.stamp.len - self.end;
        let mut reader = BufReader::with_capacity(64 << 10, file.take(left));
        self.weight = size_of::<Self>()
            + MARK as usize
            + self.records.iter().map(Record::weight).sum::<usize>();
        while let Ok(Some((bytes, ended))) = next_line_end(&mut reader, buf) {
            left -= bytes;
            let mut aside;
            let rollout = if ended {
                self.end += bytes;
                &mut self.rollout
            } else {
                // The line counts now, as in a full read, but the next look reads it again with its rest.
                aside = self.rollout.clone();
                &mut aside
            };
            let Ok(line) = std::str::from_utf8(buf) else {
                continue;
            };
            let (limits, turn) = rollout.line(line);
            let limits = limits.map(|(at, windows)| Record::Limits(at, windows));
            let turn = turn.map(|e| {
                Record::Turn(Event {
                    cwd: None,
                    session: None,
                    ..e
                })
            });
            for record in limits.into_iter().chain(turn) {
                record.add_to(tally);
                self.weight += record.weight();
                if self.weight <= room {
                    self.records.push(record);
                    self.unfinished += usize::from(!ended);
                } else {
                    self.records = vec![];
                }
            }
        }
        self.weight <= room && left == 0
    }
}

fn mark_at(file: &File, end: u64) -> Option<Vec<u8>> {
    let len = end.min(MARK);
    let mut mark = vec![0; len as usize];
    file.read_exact_at(&mut mark, end - len).ok()?;
    Some(mark)
}

fn files() -> MutexGuard<'static, Files> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Adds what `file` (at `path`, with `meta` from this handle) holds to `tally`, reading only what is new since the last
/// call. The lock is never held during file work, so a slow file stops no other read. Meanwhile its entry is out: a
/// second read of it reads the file whole. Whichever state is then held, the next read checks it against the file.
pub(super) fn read(
    path: &Path,
    file: &File,
    meta: &Metadata,
    buf: &mut Vec<u8>,
    tally: &mut Tally,
) {
    let stamp = Stamp::of(meta);
    let (held, room) = {
        let mut files = files();
        let held = if files.is_past(path, &stamp) {
            None
        } else {
            files.take(path)
        };
        match held {
            Some(kept) if kept.stamp == stamp => {
                kept.records.iter().for_each(|r| r.add_to(tally));
                files.put(path, kept);
                return;
            }
            held => (held, ROOM.saturating_sub(files.weight)),
        }
    };
    let mut kept = held
        .filter(|k| k.grew_to(&stamp, file))
        .unwrap_or_else(|| Kept::new(stamp));
    kept.stamp = stamp;
    kept.records.truncate(kept.records.len() - kept.unfinished);
    kept.unfinished = 0;
    kept.records.iter().for_each(|r| r.add_to(tally));
    if kept.read_on(file, buf, tally, room)
        && let Some(mark) = mark_at(file, kept.end)
    {
        kept.mark = mark;
        files().put(path, kept);
    }
}

pub(super) fn drop_unused() {
    let mut files = files();
    let Files { by_path, weight } = &mut *files;
    by_path.retain(|_, kept| {
        let used = kept.used.elapsed() < UNUSED;
        if !used {
            *weight -= kept.weight;
        }
        used
    });
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
