//! Per-bot portrait sidecars stored under `<home>/team/<bot-id>/face.{png,json}`.
//!
//! `team/bots.rs` (`Face`, `Bot`, `Stored`) is never mutated so older builds roll back cleanly.
//! Uploaded or proposed images are checked by size and magic bytes, converted to a 256x256 PNG
//! inside a macOS Seatbelt sandbox via `/usr/bin/sips`, stripped of metadata chunks, and written
//! atomically. Agent proposals stage into `team/.face-stage/` and only commit on owner approval.
use crate::store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, DirBuilder, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{Mutex, MutexGuard, OnceLock},
    time::{Duration, Instant},
};

pub const MAX_INPUT_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_OUTPUT_BYTES: usize = 256 * 1024;
pub const PORTRAIT_PX: u32 = 256;
const SIPS_TIMEOUT: Duration = Duration::from_secs(5);
const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
#[path = "face_upload.rs"]
mod upload;
pub use upload::{GetQuery, UploadPiece, get_png_b64, upload_piece};
pub(crate) use upload::{clean_uploads, handle_request};

const STAGE_DIR: &str = ".face-stage";
/// The earlier picture while a replacement is under way (`replace`).
const OLD_PNG: &str = "face.old.png";
const NEW_PNG: &str = "face.new.png";
const NEW_JSON: &str = "face.new.json";

/// One writer of portraits at a time, so that a look at what a bot has and the write after it are one step. Taken after
/// the lock of the roster (`CHANGE`), never before it.
pub(super) fn writing() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Closed color accent words permitted in drawn sidecars.
pub const ACCENTS: [&str; 8] = [
    "lilac", "sky", "mint", "peach", "teal", "slate", "gold", "coral",
];
/// Closed accessory words permitted in drawn sidecars.
pub const EXTRAS: [&str; 7] = [
    "none",
    "glasses",
    "hat",
    "badge",
    "headphones",
    "visor",
    "spark",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FaceSource {
    Upload,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaceSidecar {
    Image {
        v: u32,
        sha256: String,
        source: FaceSource,
        at: u64,
    },
    Drawn {
        v: u32,
        accent: String,
        extra: String,
    },
}

pub fn validate_bot_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.contains("..")
        || id.contains('/')
        || id.contains('\\')
        || id.contains('\0')
        || !store::valid_id(id)
    {
        return Err("invalid bot portrait id".into());
    }
    Ok(())
}

pub fn validate_drawn(accent: &str, extra: &str) -> Result<(), String> {
    if !ACCENTS.contains(&accent) {
        return Err("portrait accent is not in the allowed word list".into());
    }
    if !EXTRAS.contains(&extra) {
        return Err("portrait extra is not in the allowed word list".into());
    }
    Ok(())
}

pub fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Refuses URLs and URI schemes before any filesystem touch.
pub fn reject_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("portrait file path is empty or invalid".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    for bad in [
        "http://",
        "https://",
        "file://",
        "ftp://",
        "data:",
        "javascript:",
        "blob:",
    ] {
        if lower.starts_with(bad) {
            return Err("portrait URLs are refused; pass a local file path".into());
        }
    }
    if let Some(pos) = trimmed.find("://") {
        let scheme = &trimmed[..pos];
        if !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return Err("portrait URLs are refused; pass a local file path".into());
        }
    }
    Ok(())
}

/// Accepts only PNG, JPEG, HEIC/HEIF, or WebP by magic bytes; explicitly rejects SVG/XML/HTML.
pub fn detect_format(bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.len() < 12 {
        return Err("portrait image is too small or unreadable".into());
    }
    let head_trim = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let first_non_ws = head_trim
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(head_trim.len());
    if head_trim.get(first_non_ws) == Some(&b'<') {
        return Err("SVG and markup files are not allowed as portraits".into());
    }
    if bytes.starts_with(PNG_SIG) {
        return Ok("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("jpg");
    }
    if &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok("webp");
    }
    if &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(
            brand,
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1"
        ) {
            return Ok("heic");
        }
    }
    Err("portrait must be PNG, JPEG, HEIC, or WebP".into())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Validates PNG structure, checks exact 256x256 IHDR dimensions, and strips all metadata chunks
/// (`eXIf`, `tEXt`, `iTXt`, `zTXt`, `tIME`, `pHYs`, `iCCP`, etc.).
pub fn strip_png_metadata(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 8 || &bytes[..8] != PNG_SIG {
        return Err("sanitized portrait is not a valid PNG".into());
    }
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(PNG_SIG);
    let mut pos = 8usize;
    let mut saw_ihdr = false;
    let mut saw_idat = false;
    let mut saw_iend = false;
    while pos < bytes.len() {
        if pos + 12 > bytes.len() {
            return Err("sanitized portrait PNG is truncated".into());
        }
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let end = pos
            .checked_add(12)
            .and_then(|v| v.checked_add(len))
            .ok_or("sanitized portrait PNG is malformed")?;
        if end > bytes.len() {
            return Err("sanitized portrait PNG is truncated".into());
        }
        if !saw_ihdr {
            if kind != b"IHDR" || len < 13 {
                return Err("sanitized portrait PNG is missing IHDR".into());
            }
            let d = &bytes[pos + 8..pos + 16];
            let w = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
            let h = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
            if w != PORTRAIT_PX || h != PORTRAIT_PX {
                return Err("sanitized portrait PNG must be 256x256".into());
            }
            saw_ihdr = true;
        }
        if kind == b"IDAT" {
            saw_idat = true;
        }
        let keep = matches!(
            kind,
            b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"sRGB" | b"gAMA" | b"cHRM"
        );
        if keep {
            out.extend_from_slice(&bytes[pos..end]);
        }
        pos = end;
        if kind == b"IEND" {
            saw_iend = true;
            break;
        }
    }
    if !saw_ihdr || !saw_idat || !saw_iend {
        return Err("sanitized portrait PNG is incomplete".into());
    }
    if out.len() > MAX_OUTPUT_BYTES {
        return Err("sanitized portrait exceeds 256 KiB".into());
    }
    Ok(out)
}

/// Whether another Mac sent a portrait as this core keeps one: a PNG of 256x256 with nothing to strip.
pub(crate) fn is_clean_b64(png_b64: &str) -> bool {
    png_b64.len() <= MAX_OUTPUT_BYTES.div_ceil(3) * 4
        && crate::images::decode(png_b64).is_ok_and(|png| {
            png.len() <= MAX_OUTPUT_BYTES
                && strip_png_metadata(&png).is_ok_and(|clean| clean == png)
        })
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SANDBOX_SECRETS: [&str; 14] = [
    ".cargo/credentials.toml",
    ".cargo/credentials",
    ".claude",
    ".codex",
    ".ssh",
    ".nunchiro",
    ".aws",
    ".gnupg",
    ".config/gh",
    ".docker",
    ".kube",
    ".netrc",
    ".git-credentials",
    "Library/Keychains",
];

#[cfg(target_os = "macos")]
fn sbpl_quote(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("portrait scratch path is not UTF-8")?;
    if text
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("portrait scratch path is invalid".into());
    }
    Ok(format!("\"{text}\""))
}

/// Hardened Seatbelt profile for `/usr/bin/sips`: no network, writes allowed ONLY inside
/// the per-invocation scratch directory, and reads/writes denied for Nunchiro home and all
/// credential directories (matching `judge.rs`).
#[cfg(target_os = "macos")]
fn darwin_user_temp_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let out = crate::process::command("/usr/bin/getconf")
            .arg("DARWIN_USER_TEMP_DIR")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let raw = String::from_utf8(out.stdout).ok()?;
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        let path = PathBuf::from(trimmed);
        Some(fs::canonicalize(&path).unwrap_or(path))
    })
    .clone()
}

#[cfg(target_os = "macos")]
fn sbpl_regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '.' | '+' | '*' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' | '|' | '\\'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(target_os = "macos")]
pub(crate) fn sips_profile(home: &Path, scratch: &Path) -> Result<String, String> {
    let canon_scratch = fs::canonicalize(scratch).unwrap_or_else(|_| scratch.to_path_buf());
    let canon_home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let mut s = format!(
        "(version 1)\n(allow default)\n(deny network*)\n(deny file-write*)\n(allow file-write* (subpath {}))\n",
        sbpl_quote(&canon_scratch)?
    );
    // macOS sips stages its output via confstr(_CS_DARWIN_USER_TEMP_DIR) ignoring $TMPDIR;
    // allow ONLY flat direct-child files inside that user temp dir, never subdirectories or caches.
    if let Some(darwin_tmp) = darwin_user_temp_dir()
        && let Some(text) = darwin_tmp.to_str()
        && !text
            .chars()
            .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        let escaped = sbpl_regex_escape(text.trim_end_matches('/'));
        s.push_str(&format!(
            "(allow file-write* (regex #\"^{escaped}/[^/]+$\"))\n"
        ));
    }
    s.push_str(&format!(
        "(deny file-read* file-write* (subpath {}))\n",
        sbpl_quote(&canon_home)?
    ));
    if let Some(user_home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let user = PathBuf::from(user_home);
        let canon_user = fs::canonicalize(&user).unwrap_or(user);
        for rel in SANDBOX_SECRETS {
            let dir = canon_user.join(rel);
            s.push_str(&format!(
                "(deny file-read* file-write* (subpath {}))\n",
                sbpl_quote(&dir)?
            ));
        }
    }
    s.push_str("(deny file-read* file-write* (regex #\"/core\\.token$\"))\n");
    Ok(s)
}

#[cfg(target_os = "macos")]
fn run_sips_sandboxed(
    home: &Path,
    scratch: &Path,
    input: &Path,
    output: &Path,
) -> Result<(), String> {
    let canon_scratch = fs::canonicalize(scratch).unwrap_or_else(|_| scratch.to_path_buf());
    let profile = sips_profile(home, &canon_scratch)?;
    let mut cmd = crate::process::command("/usr/bin/sandbox-exec");
    cmd.env_clear()
        .env("TMPDIR", &canon_scratch)
        .arg("-p")
        .arg(profile)
        .arg("/usr/bin/sips")
        .arg("-s")
        .arg("format")
        .arg("png")
        .arg("-z")
        .arg(PORTRAIT_PX.to_string())
        .arg(PORTRAIT_PX.to_string())
        .arg(input)
        .arg("--out")
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|_| "portrait sanitizer could not start".to_string())?;
    let deadline = Instant::now() + SIPS_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Ok(st),
            Ok(None) if Instant::now() >= deadline => break Err(()),
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break Err(()),
        }
    };
    match status {
        Ok(st) if st.success() => Ok(()),
        Ok(_) => Err("portrait image could not be converted".into()),
        Err(()) => {
            let _ = child.kill();
            let _ = child.wait();
            Err("portrait sanitizer timed out".into())
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn run_sips_sandboxed(
    _home: &Path,
    _scratch: &Path,
    _input: &Path,
    _output: &Path,
) -> Result<(), String> {
    Err("portrait sanitizer requires macOS sips".into())
}

/// Validates and sanitizes raw image bytes into a stripped 256x256 PNG (`<= 256 KiB`) + SHA-256 hex.
pub fn sanitize_bytes(home: &Path, bytes: &[u8]) -> Result<(Vec<u8>, String), String> {
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err("portrait file exceeds 10 MiB".into());
    }
    let ext = detect_format(bytes)?;
    let id = store::new_id()?;
    let scratch_path = std::env::temp_dir().join(format!("nunchiro-face-{id}"));
    DirBuilder::new()
        .mode(0o700)
        .create(&scratch_path)
        .map_err(|e| format!("portrait scratch dir: {e}"))?;
    let scratch = TempDir(scratch_path);
    let input = scratch.0.join(format!("in.{ext}"));
    let output = scratch.0.join("out.png");
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&input)
        .map_err(|e| format!("portrait scratch write: {e}"))?;
    f.write_all(bytes)
        .map_err(|e| format!("portrait scratch write: {e}"))?;
    drop(f);
    run_sips_sandboxed(home, &scratch.0, &input, &output)?;
    let raw_png =
        fs::read(&output).map_err(|_| "portrait sanitizer produced no PNG".to_string())?;
    let clean = strip_png_metadata(&raw_png)?;
    let sha = sha256_hex(&clean);
    Ok((clean, sha))
}

/// Verifies `resolved` lies inside `allowed_roots` and outside Nunchiro home and credential dirs.
fn check_path_allowed(
    home: &Path,
    resolved: &Path,
    allowed_roots: &[PathBuf],
) -> Result<(), String> {
    let canon_roots: Vec<PathBuf> = allowed_roots
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    if !canon_roots
        .iter()
        .any(|root| resolved.starts_with(root) && resolved != root)
    {
        return Err("portrait file could not be read".into());
    }
    let canon_home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let canon_team_home = fs::canonicalize(super::Team::open(home).home()).ok();
    let in_allowed_team_home = canon_team_home.as_ref().is_some_and(|th| {
        canon_roots.iter().any(|r| r == th) && resolved.starts_with(th) && resolved != th
    });
    if resolved.starts_with(&canon_home) && !in_allowed_team_home {
        return Err("portrait file could not be read".into());
    }
    if let Some(user_home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let user = PathBuf::from(user_home);
        let canon_user = fs::canonicalize(&user).unwrap_or(user);
        for rel in SANDBOX_SECRETS {
            let secret = canon_user.join(rel);
            let secret_canon = fs::canonicalize(&secret).ok();
            let hits_secret = resolved.starts_with(&secret)
                || secret_canon
                    .as_ref()
                    .is_some_and(|s| resolved.starts_with(s));
            if hits_secret && !(rel == ".nunchiro" && in_allowed_team_home) {
                return Err("portrait file could not be read".into());
            }
        }
    }
    Ok(())
}

/// Canonicalizes `raw_path`'s parent, joins its normal leaf, and enforces workspace confinement.
fn resolve_safe_file(
    home: &Path,
    raw_path: &str,
    allowed_roots: Option<&[PathBuf]>,
) -> Result<PathBuf, String> {
    reject_url(raw_path)?;
    let path = Path::new(raw_path.trim());
    if allowed_roots.is_some() && !path.is_absolute() {
        return Err("portrait file could not be read".into());
    }
    let Some(Component::Normal(leaf)) = path.components().next_back() else {
        return Err("portrait file could not be read".into());
    };
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        Some(_) if allowed_roots.is_none() => Path::new("."),
        _ => return Err("portrait file could not be read".into()),
    };
    let canon_parent =
        fs::canonicalize(parent).map_err(|_| "portrait file could not be read".to_string())?;
    let resolved = canon_parent.join(leaf);
    if let Some(roots) = allowed_roots {
        check_path_allowed(home, &resolved, roots)?;
    }
    Ok(resolved)
}

/// Reads a local regular image file (refusing URLs, symlinks, FIFOs, paths outside `allowed_roots`,
/// and oversize inputs) and sanitizes it.
pub fn sanitize_file(
    home: &Path,
    raw_path: &str,
    allowed_roots: Option<&[PathBuf]>,
) -> Result<(Vec<u8>, String), String> {
    let resolved = resolve_safe_file(home, raw_path, allowed_roots)?;
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&resolved)
        .map_err(|_| "portrait file could not be read".to_string())?;
    let meta = f
        .metadata()
        .map_err(|_| "portrait file could not be read".to_string())?;
    if !meta.file_type().is_file() {
        return Err("portrait file could not be read".into());
    }
    if meta.len() > MAX_INPUT_BYTES {
        return Err("portrait file exceeds 10 MiB".into());
    }
    let mut bytes = Vec::new();
    f.take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "portrait file could not be read".to_string())?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err("portrait file exceeds 10 MiB".into());
    }
    sanitize_bytes(home, &bytes)
}

fn bot_dir(home: &Path, bot_id: &str) -> Result<PathBuf, String> {
    validate_bot_id(bot_id)?;
    Ok(home.join("team").join(bot_id))
}

fn ensure_bot_exists(home: &Path, bot_id: &str) -> Result<(), String> {
    validate_bot_id(bot_id)?;
    let bots = super::Team::open(home).bots()?;
    if !bots.iter().any(|b| b.id == bot_id) {
        return Err("no bot with that id".into());
    }
    Ok(())
}

/// Replaces the picture and its `face.json` together or not at all. Both are written beside the old ones first, so a full
/// disk changes nothing; when the second rename fails, the earlier picture comes back. A core that stops between the two
/// renames leaves `face.old.png` for `settle`.
fn replace(dir: &Path, png: &[u8], json: &[u8]) -> Result<(), String> {
    let at = |name: &str| dir.join(name);
    let result = (|| {
        store::atomic_write(&at(NEW_PNG), png)?;
        store::atomic_write(&at(NEW_JSON), json)?;
        let failed = |e: std::io::Error| format!("portrait write: {e}");
        let _ = fs::remove_file(at(OLD_PNG));
        let had = match fs::hard_link(at("face.png"), at(OLD_PNG)) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(failed(e)),
        };
        let moved = fs::rename(at(NEW_PNG), at("face.png"))
            .and_then(|()| fs::rename(at(NEW_JSON), at("face.json")));
        if moved.is_ok() {
            let _ = fs::remove_file(at(OLD_PNG));
        } else if had {
            let _ = put_back(dir);
        } else {
            let _ = fs::remove_file(at("face.png"));
        }
        moved.map_err(failed)
    })();
    for name in [NEW_PNG, NEW_JSON] {
        let _ = fs::remove_file(at(name));
    }
    result
}

/// The earlier picture is the picture again. A failure keeps its copy for the next `settle`.
fn put_back(dir: &Path) -> std::io::Result<()> {
    let old = dir.join(OLD_PNG);
    fs::rename(&old, dir.join("face.png"))?;
    // A rename onto a link of the same file does nothing, so the copy is removed after it.
    let _ = fs::remove_file(old);
    Ok(())
}

/// At the start and before each replacement: ends one that did not finish. The earlier picture comes back only when
/// `face.json` was read and names it, not the picture that lies there. An error when a file cannot be read, or the
/// picture cannot go back: then all files stay, and a new replacement would take the copy away.
pub(super) fn settle(home: &Path, bot_id: &str) -> Result<(), String> {
    let dir = bot_dir(home, bot_id)?;
    let read = |name: &str| match store::read_regular(&dir.join(name)) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!(
            "the earlier portrait of this bot cannot be checked, so nothing was changed: {name} cannot be read ({e})"
        )),
    };
    let Some(before) = read(OLD_PNG)? else {
        return Ok(());
    };
    let (now, json) = (read("face.png")?, read("face.json")?);
    let Some(FaceSidecar::Image { sha256, .. }) =
        json.and_then(|json| serde_json::from_slice(&json).ok())
    else {
        return Ok(());
    };
    if now.is_some_and(|png| sha256_hex(&png) == sha256) {
        let _ = fs::remove_file(dir.join(OLD_PNG));
    } else if sha256_hex(&before) == sha256 {
        put_back(&dir).map_err(|e| format!("portrait write: {e}"))?;
    }
    Ok(())
}

/// Writes an already-sanitized 256x256 PNG and its `face.json` to `<home>/team/<bot-id>/`, both or none.
pub fn set_image(
    home: &Path,
    bot_id: &str,
    png: &[u8],
    sha256: &str,
    source: FaceSource,
    at: u64,
) -> Result<FaceSidecar, String> {
    let _one = writing();
    write_image(home, bot_id, png, sha256, source, at)
}

/// `set_image` for a caller that holds `writing`.
pub(super) fn write_image(
    home: &Path,
    bot_id: &str,
    png: &[u8],
    sha256: &str,
    source: FaceSource,
    at: u64,
) -> Result<FaceSidecar, String> {
    ensure_bot_exists(home, bot_id)?;
    let clean = strip_png_metadata(png)?;
    let actual = sha256_hex(&clean);
    if !is_hex(sha256, 64) || actual != sha256 {
        return Err("portrait hash does not match PNG bytes".into());
    }
    let dir = bot_dir(home, bot_id)?;
    store::private_dir(&dir)?;
    settle(home, bot_id)?;
    let sidecar = FaceSidecar::Image {
        v: 1,
        sha256: actual,
        source,
        at,
    };
    let json = serde_json::to_vec_pretty(&sidecar).map_err(|e| e.to_string())?;
    replace(&dir, &clean, &json)?;
    Ok(sidecar)
}

/// Writes a closed-word drawn sidecar atomically to `<home>/team/<bot-id>/face.json`.
pub fn set_drawn(
    home: &Path,
    bot_id: &str,
    accent: &str,
    extra: &str,
) -> Result<FaceSidecar, String> {
    let _one = writing();
    ensure_bot_exists(home, bot_id)?;
    validate_drawn(accent, extra)?;
    let dir = bot_dir(home, bot_id)?;
    store::private_dir(&dir)?;
    let sidecar = FaceSidecar::Drawn {
        v: 1,
        accent: accent.to_string(),
        extra: extra.to_string(),
    };
    let json = serde_json::to_vec_pretty(&sidecar).map_err(|e| e.to_string())?;
    store::atomic_write(&dir.join("face.json"), &json)?;
    let _ = fs::remove_file(dir.join("face.png"));
    Ok(sidecar)
}

/// Removes the portrait of `bot_id`. `face.json` stays and says so: a bot without that file gets a bundled portrait at
/// the next start (`face_presets::give_missing`). Every build reads this word as "no portrait".
pub fn clear(home: &Path, bot_id: &str) -> Result<(), String> {
    let _one = writing();
    ensure_bot_exists(home, bot_id)?;
    let dir = bot_dir(home, bot_id)?;
    store::private_dir(&dir)?;
    store::atomic_write(&dir.join("face.json"), br#"{"kind":"none"}"#)?;
    let _ = fs::remove_file(dir.join("face.png"));
    Ok(())
}

/// Whether nobody ever set or removed a portrait of this bot. A file that cannot be read counts as set.
pub(super) fn never_set(home: &Path, bot_id: &str) -> bool {
    bot_dir(home, bot_id).is_ok_and(|dir| {
        fs::symlink_metadata(dir.join("face.json"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// The hash of the bot's picture as `face.json` names it; none for a bot without a picture.
pub(crate) fn image_sha(home: &Path, bot_id: &str) -> Option<String> {
    match read_meta(home, bot_id)? {
        FaceSidecar::Image { sha256, .. } => Some(sha256),
        FaceSidecar::Drawn { .. } => None,
    }
}

/// Best-effort cleanup of `team/<bot-id>/face.{json,png}` when a bot is removed.
pub(crate) fn remove_in_team_dir(team_dir: &Path, bot_id: &str) {
    if validate_bot_id(bot_id).is_err() {
        return;
    }
    let _one = writing();
    let dir = team_dir.join(bot_id);
    for name in ["face.json", "face.png", OLD_PNG, NEW_PNG, NEW_JSON] {
        let _ = fs::remove_file(dir.join(name));
    }
}

/// Reads `face.json` and checks `face.png` file metadata without hashing PNG bytes.
/// Used by `team_list` so listing the roster never hashes portrait images under lock.
fn read_meta(home: &Path, bot_id: &str) -> Option<FaceSidecar> {
    let dir = bot_dir(home, bot_id).ok()?;
    let bytes = store::read_regular(&dir.join("face.json")).ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let sidecar: FaceSidecar = serde_json::from_slice(&bytes).ok()?;
    match &sidecar {
        FaceSidecar::Image { v: 1, sha256, .. } if is_hex(sha256, 64) => {
            let meta = fs::symlink_metadata(dir.join("face.png")).ok()?;
            let ok = meta.file_type().is_file()
                && meta.len() >= PNG_SIG.len() as u64
                && meta.len() <= MAX_OUTPUT_BYTES as u64;
            ok.then_some(sidecar)
        }
        FaceSidecar::Drawn {
            v: 1,
            accent,
            extra,
        } => validate_drawn(accent, extra).ok().map(|()| sidecar),
        _ => None,
    }
}

/// Reads and verifies a bot's sidecar (including bot existence and PNG SHA-256).
pub fn read(home: &Path, bot_id: &str) -> Option<FaceSidecar> {
    ensure_bot_exists(home, bot_id).ok()?;
    let sidecar = read_meta(home, bot_id)?;
    if let FaceSidecar::Image { sha256, .. } = &sidecar {
        let png = store::read_regular(&bot_dir(home, bot_id).ok()?.join("face.png")).ok()?;
        if png.len() > MAX_OUTPUT_BYTES || !png.starts_with(PNG_SIG) || sha256_hex(&png) != *sha256
        {
            return None;
        }
    }
    Some(sidecar)
}

/// Reads all valid portrait sidecar descriptors for the given roster without hashing PNGs.
pub fn read_all(home: &Path, bots: &[super::Bot]) -> BTreeMap<String, FaceSidecar> {
    let mut map = BTreeMap::new();
    for b in bots {
        if let Some(sidecar) = read_meta(home, &b.id) {
            map.insert(b.id.clone(), sidecar);
        }
    }
    map
}

/// Reads a bot's portrait PNG only if the bot exists and `sha16` matches `face.json` and PNG bytes.
pub fn read_png_checked(home: &Path, bot_id: &str, sha16: &str) -> Option<Vec<u8>> {
    if !is_hex(sha16, 16) {
        return None;
    }
    ensure_bot_exists(home, bot_id).ok()?;
    let FaceSidecar::Image { sha256, .. } = read_meta(home, bot_id)? else {
        return None;
    };
    if !sha256.starts_with(sha16) {
        return None;
    }
    let png = store::read_regular(&bot_dir(home, bot_id).ok()?.join("face.png")).ok()?;
    if png.len() <= MAX_OUTPUT_BYTES && png.starts_with(PNG_SIG) && sha256_hex(&png) == sha256 {
        Some(png)
    } else {
        None
    }
}

fn stage_path(home: &Path, stage_id: &str) -> Result<PathBuf, String> {
    validate_bot_id(stage_id)?;
    Ok(home
        .join("team")
        .join(STAGE_DIR)
        .join(format!("{stage_id}.png")))
}

/// Stages a sanitized PNG under `team/.face-stage/` without touching `team/<bot-id>/`.
pub fn stage_image(home: &Path, png: &[u8], sha256: &str) -> Result<String, String> {
    let clean = strip_png_metadata(png)?;
    if !is_hex(sha256, 64) || sha256_hex(&clean) != sha256 {
        return Err("portrait hash does not match PNG bytes".into());
    }
    let dir = home.join("team").join(STAGE_DIR);
    store::private_dir(&dir)?;
    let stage_id = store::new_id()?;
    store::atomic_write(&stage_path(home, &stage_id)?, &clean)?;
    Ok(stage_id)
}

/// Reads a staged offer preview PNG only if `stage_id` is valid and bytes match `sha16`.
pub fn read_staged_png_checked(home: &Path, stage_id: &str, sha16: &str) -> Option<Vec<u8>> {
    if !is_hex(sha16, 16) {
        return None;
    }
    let png = store::read_regular(&stage_path(home, stage_id).ok()?).ok()?;
    if png.len() <= MAX_OUTPUT_BYTES
        && png.starts_with(PNG_SIG)
        && sha256_hex(&png).starts_with(sha16)
    {
        Some(png)
    } else {
        None
    }
}

/// Commits a previously staged portrait into `team/<bot-id>/` after owner approval and cleans staging.
pub fn commit_staged_image(
    home: &Path,
    bot_id: &str,
    stage_id: &str,
    expected_sha256: &str,
    at: u64,
) -> Result<FaceSidecar, String> {
    let path = stage_path(home, stage_id)?;
    let png = store::read_regular(&path).map_err(|_| "staged portrait is gone".to_string())?;
    let sidecar = set_image(
        home,
        bot_id,
        &png,
        expected_sha256,
        FaceSource::Generated,
        at,
    )?;
    let _ = fs::remove_file(path);
    Ok(sidecar)
}

/// Discards a staged portrait file (on owner denial or card replacement).
pub fn discard_staged(home: &Path, stage_id: &str) {
    if let Ok(path) = stage_path(home, stage_id) {
        let _ = fs::remove_file(path);
    }
}

/// Sweeps staged portrait files not referenced by any live `FaceOffer` card.
pub(crate) fn sweep_orphan_stages(home: &Path, live_stages: &BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(home.join("team").join(STAGE_DIR)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let keep = name
            .to_str()
            .and_then(|s| s.strip_suffix(".png"))
            .is_some_and(|id| live_stages.contains(id));
        if !keep {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Direct owner set from file path, base64 image bytes, or closed drawn words.
pub fn owner_set(
    home: &Path,
    id: &str,
    file: Option<&str>,
    image_b64: Option<&str>,
    accent: Option<&str>,
    extra: Option<&str>,
    at: u64,
) -> Result<FaceSidecar, String> {
    match (file, image_b64, accent, extra) {
        (Some(path), None, None, None) => {
            ensure_bot_exists(home, id)?;
            let (png, sha) = sanitize_file(home, path, None)?;
            set_image(home, id, &png, &sha, FaceSource::Upload, at)
        }
        (None, Some(b64), None, None) => {
            ensure_bot_exists(home, id)?;
            let raw = crate::images::decode(b64)?;
            let (png, sha) = sanitize_bytes(home, &raw)?;
            set_image(home, id, &png, &sha, FaceSource::Upload, at)
        }
        (None, None, Some(accent), Some(extra)) => set_drawn(home, id, accent, extra),
        _ => Err("portrait set takes file, image_b64, or accent and extra".into()),
    }
}

#[cfg(test)]
#[path = "face_tests.rs"]
mod tests;
