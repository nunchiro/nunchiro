//! Single-use OS drag-and-drop image allowlist for bot portrait drops in the Tauri desktop app.
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

const ALLOWLIST_TTL: Duration = Duration::from_secs(10);
const ALLOWLIST_MAX: usize = 16;
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

static DROPPED: Mutex<Vec<(PathBuf, Instant)>> = Mutex::new(Vec::new());

pub(crate) fn record(paths: &[PathBuf]) {
    record_at(paths, Instant::now());
}

fn record_at(paths: &[PathBuf], now: Instant) {
    let mut list = DROPPED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(_, at)| now.saturating_duration_since(*at) <= ALLOWLIST_TTL);
    for path in paths.iter().take(ALLOWLIST_MAX) {
        if let Some(pos) = list.iter().position(|(p, _)| p == path) {
            list.remove(pos);
        }
        list.push((path.clone(), now));
    }
    if list.len() > ALLOWLIST_MAX {
        let drain = list.len() - ALLOWLIST_MAX;
        list.drain(..drain);
    }
}

fn take_at(path: &Path, now: Instant) -> bool {
    let mut list = DROPPED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    list.retain(|(_, at)| now.saturating_duration_since(*at) <= ALLOWLIST_TTL);
    let Some(pos) = list.iter().position(|(p, _)| p == path) else {
        return false;
    };
    list.remove(pos);
    true
}

fn is_allowed_magic(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    let head = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let first = head.iter().position(|b| !b.is_ascii_whitespace());
    if first.and_then(|i| head.get(i)) == Some(&b'<') {
        return false;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return true;
    }
    if &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return true;
    }
    &bytes[4..8] == b"ftyp"
        && matches!(
            &bytes[8..12],
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1"
        )
}

pub(crate) fn read(path: &Path) -> Result<Vec<u8>, String> {
    read_at(path, Instant::now())
}

fn read_at(path: &Path, now: Instant) -> Result<Vec<u8>, String> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    if !take_at(path, now) {
        return Err("dropped file path is not allowed".into());
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = opts
        .open(path)
        .map_err(|e| format!("could not open dropped image: {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("could not inspect dropped image: {e}"))?;
    if !meta.is_file() {
        return Err("dropped path is not a regular file".into());
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err("portrait image exceeds 10 MiB limit".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not read dropped image: {e}"))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err("portrait image exceeds 10 MiB limit".into());
    }
    if !is_allowed_magic(&bytes) {
        return Err("portrait must be PNG, JPEG, HEIC, or WebP".into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{ALLOWLIST_TTL, MAX_IMAGE_BYTES, read_at, record_at};
    use std::time::{Duration, Instant};

    #[test]
    fn non_dropped_oversize_expired_svg_and_symlink_are_refused() {
        let dir = std::env::temp_dir().join(format!("nunchiro-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (png_path, big_path, svg_path) =
            (dir.join("ok.png"), dir.join("big.png"), dir.join("x.svg"));
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0u8; 24]);
        std::fs::write(&png_path, &png).unwrap();
        let now = Instant::now();
        assert!(read_at(&png_path, now).unwrap_err().contains("not allowed"));
        record_at(std::slice::from_ref(&png_path), now);
        assert_eq!(read_at(&png_path, now).unwrap(), png);
        assert!(read_at(&png_path, now).is_err());
        record_at(std::slice::from_ref(&png_path), now);
        assert!(read_at(&png_path, now + ALLOWLIST_TTL + Duration::from_secs(1)).is_err());
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(MAX_IMAGE_BYTES as usize + 16, 0);
        std::fs::write(&big_path, &big).unwrap();
        record_at(std::slice::from_ref(&big_path), now);
        assert!(read_at(&big_path, now).unwrap_err().contains("10 MiB"));
        std::fs::write(
            &svg_path,
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        )
        .unwrap();
        record_at(std::slice::from_ref(&svg_path), now);
        assert!(read_at(&svg_path, now).unwrap_err().contains("PNG"));
        #[cfg(unix)]
        {
            let link = dir.join("link.png");
            std::os::unix::fs::symlink(&png_path, &link).unwrap();
            record_at(std::slice::from_ref(&link), now);
            assert!(read_at(&link, now).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
