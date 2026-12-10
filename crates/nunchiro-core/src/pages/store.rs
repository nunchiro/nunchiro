//! Atomic, symlink-safe, `0600` disk storage for `<home>/pages/<id>/`.
use super::validate::{check_page_id, check_single_line, parse_and_validate, valid_page_id};
use super::{DATA_MAX_BYTES, PAGES_DIR, PageChanges, PageData, PageItem, PageMeta, PageTemplate};
use crate::{dirfd, store};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Mutex;

const META_FILE: &str = "page.json";
const DATA_FILE: &str = "data.json";
const PREV_FILE: &str = "prev.json";
const META_MAX_BYTES: u64 = 64 * 1024;
const LIST_MAX_PAGES: usize = 512;
/// A put fills a fresh folder under this name, then swaps it in for `<id>/`; no page id starts with a dot.
const NEW_PREFIX: &str = ".put-";

/// Puts, and every read of a page's files, one at a time: a put swaps folders and then removes the old one, so a read
/// that held the old folder would find its files gone.
static CHANGE: Mutex<()> = Mutex::new(());

fn change() -> std::sync::MutexGuard<'static, ()> {
    CHANGE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn open_dir_nofollow(path: &Path) -> io::Result<File> {
    let c = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid path"))?;
    let fd = unsafe {
        libc::open(
            c.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn open_pages_dir(home: &Path, create: bool) -> Result<Option<File>, String> {
    if create {
        store::private_dir(home)?;
    }
    let home_dir = match open_dir_nofollow(home) {
        Ok(f) => f,
        Err(e) if !create && e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("open home dir: {e}")),
    };
    let name = dirfd::c(OsStr::new(PAGES_DIR))?;
    match dirfd::dir_at(&home_dir, &name, create) {
        Ok(f) => Ok(Some(f)),
        Err(e) if !create && e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("open pages dir: {e}")),
    }
}

fn read_regular_at(dir: &File, name: &str, max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
    read_at(dir, name, max_bytes, false)
}

/// `linked_as_none`: a file with a second name reads as absent instead of as an error.
fn read_at(
    dir: &File,
    name: &str,
    max_bytes: u64,
    linked_as_none: bool,
) -> Result<Option<Vec<u8>>, String> {
    let c = dirfd::c(OsStr::new(name))?;
    // O_NONBLOCK: a FIFO under the name opens at once (and is then refused) instead of waiting for a writer.
    let flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOCTTY;
    let file = match dirfd::open_at(dir, &c, flags, 0) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read {name}: {e}")),
    };
    let meta = file.metadata().map_err(|e| format!("stat {name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name} is not a regular file"));
    }
    // The store writes each file fresh (a new temp file renamed in), so a second name is never its own.
    if std::os::unix::fs::MetadataExt::nlink(&meta) != 1 {
        if linked_as_none {
            return Ok(None);
        }
        return Err(format!("{name} must not be a hard link"));
    }
    store::read_capped(file, max_bytes)
        .map(Some)
        .map_err(|e| format!("read {name}: {e}"))
}

fn write_temp_at(dir: &File, bytes: &[u8]) -> Result<CString, String> {
    let tmp = format!(".tmp-{}", store::new_id()?);
    let tmp_c = dirfd::c(OsStr::new(&tmp))?;
    let mut file = dirfd::open_at(
        dir,
        &tmp_c,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        0o600,
    )
    .map_err(|e| format!("create temp file: {e}"))?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        unlink_at(dir, &tmp_c);
        return Err(format!("write temp file: {e}"));
    }
    Ok(tmp_c)
}

fn rename_at(dir: &File, from: &CStr, to: &CStr) -> io::Result<()> {
    let rc =
        unsafe { libc::renameat(dir.as_raw_fd(), from.as_ptr(), dir.as_raw_fd(), to.as_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn unlink_at(dir: &File, name: &CStr) {
    let _ = unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
}

fn atomic_write_at(dir: &File, name: &str, bytes: &[u8]) -> Result<(), String> {
    let dst_c = dirfd::c(OsStr::new(name))?;
    let tmp_c = write_temp_at(dir, bytes)?;
    if let Err(e) = rename_at(dir, &tmp_c, &dst_c) {
        unlink_at(dir, &tmp_c);
        return Err(format!("replace {name}: {e}"));
    }
    Ok(())
}

fn diff_items(prev: &[PageItem], next: &[PageItem]) -> PageChanges {
    let prev_map: HashMap<&str, &PageItem> = prev.iter().map(|i| (i.key.as_str(), i)).collect();
    let next_map: HashMap<&str, &PageItem> = next.iter().map(|i| (i.key.as_str(), i)).collect();
    let mut new = 0usize;
    let mut changed = 0usize;
    for item in next {
        match prev_map.get(item.key.as_str()) {
            None => new += 1,
            Some(old) if *old != item => changed += 1,
            Some(_) => {}
        }
    }
    let gone = prev
        .iter()
        .filter(|old| !next_map.contains_key(old.key.as_str()))
        .count();
    PageChanges { new, changed, gone }
}

/// Reads `<home>/pages/<id>/page.json` without following symlinks. Returns `Ok(None)` if absent.
pub fn read_meta(home: &Path, id: &str) -> Result<Option<PageMeta>, String> {
    check_page_id(id)?;
    let _read = change();
    let Some(pages_dir) = open_pages_dir(home, false)? else {
        return Ok(None);
    };
    let id_c = dirfd::c(OsStr::new(id))?;
    let page_dir = match dirfd::dir_at(&pages_dir, &id_c, false) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("open page {id}: {e}")),
    };
    let Some(bytes) = read_regular_at(&page_dir, META_FILE, META_MAX_BYTES)? else {
        return Ok(None);
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("parse page {id} metadata: {e}"))
}

/// The bot a page's `page.json` names when the file does not read as a whole page (a field of the wrong shape): only
/// to choose which error a bot's seat hears, never to serve the page. None when even that cannot be read.
pub(crate) fn page_bot(home: &Path, id: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Named {
        bot: String,
    }
    let _read = change();
    let page_dir = open_page_dir(home, id).ok()?;
    let bytes = read_regular_at(&page_dir, META_FILE, META_MAX_BYTES).ok()??;
    serde_json::from_slice::<Named>(&bytes).ok().map(|n| n.bot)
}

/// Opens `<home>/pages/<id>/` without following a symlink at any step; a missing page is an error.
fn open_page_dir(home: &Path, id: &str) -> Result<File, String> {
    check_page_id(id)?;
    let Some(pages_dir) = open_pages_dir(home, false)? else {
        return Err(format!("no page {id}"));
    };
    let id_c = dirfd::c(OsStr::new(id))?;
    match dirfd::dir_at(&pages_dir, &id_c, false) {
        Ok(f) => Ok(f),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(format!("no page {id}")),
        Err(e) => Err(format!("open page {id}: {e}")),
    }
}

/// Reads `<home>/pages/<id>/data.json` alone, capped, without following symlinks. The caller validates it.
pub fn read_data(home: &Path, id: &str) -> Result<Vec<u8>, String> {
    let _read = change();
    let page_dir = open_page_dir(home, id)?;
    read_regular_at(&page_dir, DATA_FILE, DATA_MAX_BYTES as u64)?
        .ok_or_else(|| format!("page {id} has no data"))
}

/// Reads both `page.json` and `data.json` for `<id>` without following symlinks.
pub fn get_page(home: &Path, id: &str) -> Result<(PageMeta, PageData), String> {
    let _read = change();
    let page_dir = open_page_dir(home, id)?;
    let meta_bytes = read_regular_at(&page_dir, META_FILE, META_MAX_BYTES)?
        .ok_or_else(|| format!("no page {id}"))?;
    let data_bytes = read_regular_at(&page_dir, DATA_FILE, DATA_MAX_BYTES as u64)?
        .ok_or_else(|| format!("page {id} has no data"))?;
    let meta: PageMeta = serde_json::from_slice(&meta_bytes)
        .map_err(|e| format!("parse page {id} metadata: {e}"))?;
    let data: PageData =
        serde_json::from_slice(&data_bytes).map_err(|e| format!("parse page {id} data: {e}"))?;
    Ok((meta, data))
}

/// Lists all stored pages under `<home>/pages/`, newest updated first (then by id).
pub fn list_pages(home: &Path) -> Result<Vec<PageMeta>, String> {
    let _read = change();
    let Some(pages_dir) = open_pages_dir(home, false)? else {
        return Ok(vec![]);
    };
    let entries = dirfd::entries(&pages_dir, LIST_MAX_PAGES, |kind| {
        kind == libc::DT_DIR || kind == libc::DT_UNKNOWN
    })?;
    let mut out = Vec::new();
    for (name_c, _) in entries {
        let Ok(id) = name_c.to_str() else { continue };
        if !valid_page_id(id) {
            continue;
        }
        let Ok(page_dir) = dirfd::dir_at(&pages_dir, &name_c, false) else {
            continue;
        };
        let Ok(Some(bytes)) = read_regular_at(&page_dir, META_FILE, META_MAX_BYTES) else {
            continue;
        };
        if let Ok(meta) = serde_json::from_slice::<PageMeta>(&bytes) {
            out.push(meta);
        }
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

/// Validates and writes a page: a fresh folder holds `page.json`, `data.json` and `prev.json` (the old data, when there
/// was any), and one rename swaps it in for the old one.
#[allow(clippy::too_many_arguments)]
pub fn put_page(
    home: &Path,
    id: &str,
    template: PageTemplate,
    title: &str,
    bot: &str,
    place: &str,
    raw_data: &serde_json::Value,
    now_ms: u64,
) -> Result<PageMeta, String> {
    check_page_id(id)?;
    check_single_line("title", title)?;
    let (data, data_bytes) = parse_and_validate(raw_data)?;
    let _guard = change();

    let pages_dir =
        open_pages_dir(home, true)?.ok_or_else(|| "could not open pages directory".to_string())?;
    // A folder a put left when the core stopped mid-way: no put runs now, so none is in use.
    // Every entry, not the first LIST_MAX_PAGES: a leftover past them would stay for good.
    for (name, _) in dirfd::entries(&pages_dir, usize::MAX, |_| true)? {
        if name.to_bytes().starts_with(NEW_PREFIX.as_bytes()) {
            remove_folder(&pages_dir, &name);
        }
    }
    let id_c = dirfd::c(OsStr::new(id))?;
    let old_dir = match dirfd::dir_at(&pages_dir, &id_c, false) {
        Ok(f) => Some(f),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("open page directory {id}: {e}")),
    };
    // A data.json with a second name (a dedup tool's link) counts as no previous data: the new folder replaces it, and
    // nothing is written through the link.
    let prev_bytes = match &old_dir {
        Some(dir) => read_at(dir, DATA_FILE, DATA_MAX_BYTES as u64, true)?,
        None => None,
    };
    let changes = match &prev_bytes {
        Some(bytes) => {
            let prev_data: PageData = serde_json::from_slice(bytes).unwrap_or_default();
            diff_items(&prev_data.items, &data.items)
        }
        None => PageChanges {
            new: data.items.len(),
            changed: 0,
            gone: 0,
        },
    };
    let meta = PageMeta {
        id: id.to_string(),
        title: title.trim().to_string(),
        template,
        bot: bot.to_string(),
        place: place.to_string(),
        updated: now_ms,
        data_hash: sha256_hex(&data_bytes),
        changes,
    };
    let meta_bytes =
        serde_json::to_vec_pretty(&meta).map_err(|e| format!("serialize page.json: {e}"))?;

    let new_c = dirfd::c(OsStr::new(&format!("{NEW_PREFIX}{}", store::new_id()?)))?;
    let new_dir = dirfd::dir_at(&pages_dir, &new_c, true)
        .map_err(|e| format!("open page directory {id}: {e}"))?;
    let files = [
        (PREV_FILE, prev_bytes.as_deref()),
        (DATA_FILE, Some(&data_bytes[..])),
        (META_FILE, Some(&meta_bytes[..])),
    ];
    let mut done = files
        .iter()
        .filter_map(|(name, bytes)| Some((*name, (*bytes)?)))
        .try_for_each(|(name, bytes)| atomic_write_at(&new_dir, name, bytes));
    if done.is_ok() {
        done = swap_in(&pages_dir, &new_c, &id_c, old_dir.as_ref(), &files)
            .map_err(|e| format!("replace {id}: {e}"));
    }
    // After a swap the old page sits under the new folder's name; after a failure, the unused new folder does.
    remove_folder(&pages_dir, &new_c);
    done.map(|()| meta)
}

/// Puts the filled folder `from` in place of `<id>/` (`to`) with one rename, so a reader finds the old page or the new
/// one whole. A volume that cannot swap two folders gets the files renamed into the old folder one by one instead,
/// `page.json` last; reads wait for a put (`CHANGE`), so they still never see a half-written page. That way is not
/// crash-safe: a failure or a stop after `data.json` and before `page.json` leaves the new data under the old
/// `page.json` until the next put.
fn swap_in(
    pages: &File,
    from: &CStr,
    to: &CStr,
    old: Option<&File>,
    files: &[(&str, Option<&[u8]>)],
) -> io::Result<()> {
    let Some(old) = old else {
        return rename_at(pages, from, to);
    };
    let rc = unsafe {
        libc::renameatx_np(
            pages.as_raw_fd(),
            from.as_ptr(),
            pages.as_raw_fd(),
            to.as_ptr(),
            libc::RENAME_SWAP,
        )
    };
    if rc == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if !matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) {
        return Err(e);
    }
    for (name, bytes) in files {
        let name_c = dirfd::c(OsStr::new(name)).map_err(io::Error::other)?;
        match bytes {
            Some(bytes) => atomic_write_at(old, name, bytes).map_err(io::Error::other)?,
            None => unlink_at(old, &name_c),
        }
    }
    Ok(())
}

/// Removes the folder `name` under `pages` and the files in it, never following a link; a link in its place goes alone.
fn remove_folder(pages: &File, name: &CStr) {
    let Ok(dir) = dirfd::dir_at(pages, name, false) else {
        unlink_at(pages, name);
        return;
    };
    for (entry, _) in dirfd::entries(&dir, LIST_MAX_PAGES, |_| true).unwrap_or_default() {
        unlink_at(&dir, &entry);
    }
    let _ = unsafe { libc::unlinkat(pages.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
}
