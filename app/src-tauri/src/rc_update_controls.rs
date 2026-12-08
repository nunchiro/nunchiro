//! Persistence, daily cadence, downgrade re-checks, and sanitized release metadata for the in-app updater.
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tauri::Url;
use tauri_plugin_updater::Update;

/// Preference file in the core home: `"1"` (default when missing) enables daily background remote checks, `"0"` disables them.
pub const AUTO_CHECK: &str = "update-auto-check";
/// UTC epoch seconds of the last remote feed check, stored in the core home.
pub const LAST_CHECK: &str = "update-last-check";
/// Minimum interval between automatic background remote feed checks (24 hours).
pub const DAILY_SECS: u64 = 24 * 60 * 60;
/// Maximum character length of plain-text release notes shown before install.
pub const MAX_NOTES_CHARS: usize = 2000;

/// Metadata for a verified release waiting to install, shown before the user chooses to install.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: Option<String>,
    pub url: Option<String>,
}

/// Core-home files controlling feed checks and downgrade protection.
pub struct FeedPaths {
    pub floor: PathBuf,
    pub auto_check: PathBuf,
    pub last_check: PathBuf,
}

pub fn now_epoch_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Returns `Ok(true)` if `file` exists and is a regular file, `Ok(false)` if missing, and `Err` for symlinks or non-files.
fn refuse_non_file(file: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(file) {
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err(format!(
            "refused: {} is a link or not a file",
            file.display()
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// Reads the automatic update check flag. Missing defaults to `true`; corrupt content fails closed (`false`);
/// symlinks and non-files are refused.
pub fn read_auto_check(file: &Path) -> Result<bool, String> {
    if !refuse_non_file(file)? {
        return Ok(true);
    }
    Ok(matches!(
        super::read_small(file).as_deref().map(str::trim),
        Some("1")
    ))
}

/// Persists the automatic update check flag using symlink-safe atomic replacement, then re-reads it.
pub fn write_auto_check(file: &Path, enabled: bool) -> Result<bool, String> {
    super::save(file, if enabled { b"1\n" } else { b"0\n" })?;
    read_auto_check(file)
}

/// Returns whether a background remote check is due under the 24-hour cadence.
///
/// Missing timestamp means never checked (`Ok(true)`). On a backward clock jump (stored timestamp in the future) or
/// corrupt timestamp content, clamps/repairs the stored value to `now` and returns `Ok(false)` so background checks
/// neither spam the remote feed nor stay wedged forever.
pub fn remote_check_due(file: &Path, now: u64) -> Result<bool, String> {
    if !refuse_non_file(file)? {
        return Ok(true);
    }
    let parsed = super::read_small(file).and_then(|s| s.trim().parse::<u64>().ok());
    match parsed {
        Some(last) if last > now => {
            super::save(file, format!("{now}\n").as_bytes())?;
            Ok(false)
        }
        Some(last) => Ok(now - last >= DAILY_SECS),
        None => {
            super::save(file, format!("{now}\n").as_bytes())?;
            Ok(false)
        }
    }
}

/// Persists the UTC epoch seconds of a remote check using symlink-safe atomic replacement.
pub fn record_last_check(file: &Path, now: u64) -> Result<(), String> {
    super::save(file, format!("{now}\n").as_bytes())
}

fn hidden_or_control(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

/// Normalizes line endings, strips control and hidden bidi/format characters, trims whitespace, and bounds length on a
/// valid UTF-8 character boundary.
pub fn sanitize_notes(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let cleaned: String = normalized
        .chars()
        .filter(|&c| !hidden_or_control(c))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.chars();
    let prefix: String = chars.by_ref().take(MAX_NOTES_CHARS).collect();
    if chars.next().is_some() {
        let mut short: String = trimmed.chars().take(MAX_NOTES_CHARS - 1).collect();
        short.push('…');
        Some(short)
    } else {
        Some(prefix)
    }
}

/// Strictly constructs the release page URL from `RELEASES` and a parsed semver version.
/// Never forwards untrusted URLs from a feed manifest.
pub fn release_url(version: &str) -> Option<String> {
    let parsed = semver::Version::parse(version.trim()).ok()?;
    let tag = parsed.to_string();
    if !tag
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || tag.contains("..")
    {
        return None;
    }
    Some(format!("{}/tag/v{tag}", super::RELEASES))
}

pub fn release_info(update: &Update) -> ReleaseInfo {
    ReleaseInfo {
        version: update.version.clone(),
        notes: sanitize_notes(update.body.as_deref()),
        url: release_url(&update.version),
    }
}

/// Re-verifies that `version` parses as semver, is strictly newer than `running`, and meets or exceeds the stored floor.
pub fn version_allowed(version: &str, running: &semver::Version, floor_file: &Path) -> bool {
    let Ok(parsed) = semver::Version::parse(version.trim()) else {
        return false;
    };
    parsed > *running && super::floor(floor_file).is_none_or(|f| parsed >= f)
}

pub fn is_local_archive(url: &Url, port: u16) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(port)
        && url.path() == format!("/{}", super::ARCHIVE)
}

/// Chooses which endpoints to query for a check: manual checks always include remote endpoints and refresh the
/// timestamp; background checks include remote endpoints only when auto-check is enabled and 24h have elapsed.
/// The local loopback feed endpoint is always included when configured.
pub fn check_endpoints(
    remote: &[String],
    local: Option<&str>,
    paths: &FeedPaths,
    manual: bool,
    now: u64,
) -> Result<Vec<String>, String> {
    let mut urls = Vec::new();
    if !remote.is_empty() {
        let should_check = manual
            || (read_auto_check(&paths.auto_check)? && remote_check_due(&paths.last_check, now)?);
        if should_check {
            record_last_check(&paths.last_check, now)?;
            urls.extend(remote.iter().cloned());
        }
    }
    if let Some(local_url) = local {
        urls.push(local_url.to_string());
    }
    Ok(urls)
}
