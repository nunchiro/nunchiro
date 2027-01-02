//! The stored files whose last read failed, for this Mac's own window. The readers report each read themselves.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

/// By path: how many lines of it cannot be read, 0 for the whole file.
static UNREAD: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());
/// The length of `UNREAD`: while it is 0, a good read takes no lock.
static HELD: AtomicUsize = AtomicUsize::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Unread {
    /// Below the home folder.
    pub file: String,
    pub folder: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<usize>,
}

pub(crate) fn set(file: &Path, state: Option<usize>) {
    if state.is_none() && HELD.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut all = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    let before = match state {
        Some(lines) => all.insert(file.to_path_buf(), lines),
        None => all.remove(file),
    };
    HELD.store(all.len(), Ordering::Release);
    if before != state {
        MOVED.fetch_add(1, Ordering::Release);
    }
}
/// Tries a failed `read` once more: the file can be in the middle of a replacement.
pub(crate) fn twice<T>(
    _file: &Path,
    mut read: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    #[cfg(test)]
    let mut read = || super::write_tests::check_read(_file).and_then(|()| read());
    read().or_else(|_| read())
}
pub(crate) fn noted<T>(file: &Path, read: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let read = twice(file, read);
    set(file, read.is_err().then_some(0));
    read
}
pub(crate) fn marked(file: &Path) -> bool {
    let all = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    all.contains_key(file)
}
pub(crate) fn moved() -> u64 {
    MOVED.load(Ordering::Acquire)
}
pub(crate) fn list(home: &Path) -> Vec<Unread> {
    let all = UNREAD.lock().unwrap_or_else(|e| e.into_inner());
    all.iter()
        .filter_map(|(file, lines)| {
            Some(Unread {
                file: file.strip_prefix(home).ok()?.to_string_lossy().into_owned(),
                folder: file.parent()?.to_path_buf(),
                lines: (*lines > 0).then_some(*lines),
            })
        })
        .collect()
}
