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

/// Planned endpoints for a single feed check and whether remote endpoints were included.
pub struct CheckPlan {
    pub urls: Vec<String>,
    pub checked_remote: bool,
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
            '\u{00AD}'
                | '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206F}'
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

/// Reads the stored version floor strictly: `Ok(None)` only when the floor file is missing (`NotFound`); any symlink,
/// non-regular file, unreadable, empty, corrupt, or oversized file returns `Err` so callers fail closed.
pub fn read_floor_strict(file: &Path) -> Result<Option<semver::Version>, String> {
    if !refuse_non_file(file)? {
        return Ok(None);
    }
    let text = super::read_small(file)
        .ok_or_else(|| format!("refused: invalid floor {}", file.display()))?;
    let parsed = semver::Version::parse(text.trim())
        .map_err(|e| format!("refused: invalid floor {}: {e}", file.display()))?;
    Ok(Some(parsed))
}

/// Re-verifies that `version` parses as semver, is strictly newer than `running`, and meets or exceeds the stored floor.
/// Fails closed if `floor_file` exists as a symlink, non-regular file, or unreadable/empty/corrupt/oversized file.
pub fn version_allowed(version: &str, running: &semver::Version, floor_file: &Path) -> bool {
    let Ok(parsed) = semver::Version::parse(version.trim()) else {
        return false;
    };
    let Ok(floor) = read_floor_strict(floor_file) else {
        return false;
    };
    parsed > *running && floor.is_none_or(|f| parsed >= f)
}

/// Returns `true` only when both versions parse as semver and `candidate` is strictly higher than `held`.
pub fn is_strictly_newer(candidate: &str, held: &str) -> bool {
    match (
        semver::Version::parse(candidate.trim()),
        semver::Version::parse(held.trim()),
    ) {
        (Ok(cand), Ok(cur)) => cand > cur,
        _ => false,
    }
}

pub fn is_local_archive(url: &Url, port: u16) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(port)
        && url.path() == format!("/{}", super::ARCHIVE)
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

/// Chooses which endpoints to query for a check: manual checks always include remote endpoints; background checks
/// include remote endpoints only when auto-check is enabled and 24h have elapsed. Validates symlink safety on
/// `last_check` before any remote request, while leaving timestamp recording to the caller after a successful check.
/// The local loopback feed endpoint is always included when configured.
pub fn check_endpoints(
    remote: &[String],
    local: Option<&str>,
    paths: &FeedPaths,
    manual: bool,
    now: u64,
) -> Result<CheckPlan, String> {
    let mut urls = Vec::new();
    let mut checked_remote = false;
    if !remote.is_empty() {
        let should_check = manual
            || (read_auto_check(&paths.auto_check)? && remote_check_due(&paths.last_check, now)?);
        if should_check {
            refuse_non_file(&paths.last_check)?;
            checked_remote = true;
            urls.extend(remote.iter().cloned());
        }
    }
    if let Some(local_url) = local {
        urls.push(local_url.to_string());
    }
    Ok(CheckPlan {
        urls,
        checked_remote,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rc_update::{
        ARCHIVE, FLOOR, Feed, MANIFEST, Updates, find_at, lock, raise_floor, serve,
        tests::{ARCHIVE_BYTES, Signer, counting_server, feed, remote_harness, scratch},
    };
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, TcpListener},
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };
    use tauri::async_runtime::Mutex;

    fn write_local_manifest(dir: &Path, key: &Signer, version: &str, notes: Option<&str>) {
        let sig = key.sign(ARCHIVE_BYTES, version);
        let platform = serde_json::json!({ "signature": sig, "url": "http://127.0.0.1:0/x" });
        let mut manifest = serde_json::json!({
            "version": version,
            "platforms": { "darwin-aarch64": platform, "darwin-x86_64": platform },
        });
        if let Some(n) = notes {
            manifest["notes"] = serde_json::json!(n);
        }
        fs::write(dir.join(MANIFEST), manifest.to_string()).unwrap();
    }

    #[test]
    fn lower_local_release_never_overwrites_higher_staged_remote_release() {
        let key = Signer::new();
        let (dir, app, updates, hits) =
            remote_harness("monotonic-guard", &key, "99.0.0", Some("Remote 99"), true);
        write_local_manifest(&dir, &key, "98.0.0", Some("Local 98"));
        let t0 = 1_700_000_000u64;

        // Tick 1 (remote check due): remote 99.0.0 answers first and is staged.
        let first = tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, t0));
        assert_eq!(first, Ok(Some("99.0.0".into())));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            lock(&updates.details).as_ref().map(|d| d.version.as_str()),
            Some("99.0.0")
        );

        // Tick 2 (10 min later, local-only): lower local 98.0.0 must NOT replace staged 99.0.0.
        let second =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, t0 + 600));
        assert_eq!(second, Ok(Some("99.0.0".into())));
        assert_eq!(
            lock(&updates.details).as_ref().map(|d| d.version.as_str()),
            Some("99.0.0")
        );
        assert_eq!(
            tauri::async_runtime::block_on(updates.ready.lock())
                .as_ref()
                .map(|r| r.update.version.as_str()),
            Some("99.0.0")
        );

        // Strictly higher local 100.0.0 DOES replace staged 99.0.0.
        write_local_manifest(&dir, &key, "100.0.0", Some("Local 100"));
        let third =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, t0 + 1200));
        assert_eq!(third, Ok(Some("100.0.0".into())));
        assert_eq!(
            lock(&updates.details).as_ref().map(|d| d.version.as_str()),
            Some("100.0.0")
        );

        // Mirror case: next daily remote tick returns lower 99.0.0 and must NOT replace 100.0.0.
        let fourth = tauri::async_runtime::block_on(find_at(
            app.handle(),
            &updates,
            false,
            t0 + DAILY_SECS + 1200,
        ));
        assert_eq!(fourth, Ok(Some("100.0.0".into())));
        assert_eq!(
            lock(&updates.details).as_ref().map(|d| d.version.as_str()),
            Some("100.0.0")
        );

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn auto_check_disabled_during_download_discards_remote_update() {
        let key = Signer::new();
        let dir = feed("auto-off-mid-download");
        let auto_flag = dir.join(AUTO_CHECK);
        let local_port = serve(dir.clone()).unwrap();

        // Separate remote archive server: flips auto-check OFF while the archive download is in flight.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let remote_archive_port = listener.local_addr().unwrap().port();
        assert_ne!(remote_archive_port, local_port);
        let download_hits = Arc::new(AtomicUsize::new(0));
        let seen_downloads = download_hits.clone();
        let flag_for_server = auto_flag.clone();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                seen_downloads.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0; 2048]);
                write_auto_check(&flag_for_server, false).unwrap();
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    ARCHIVE_BYTES.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(ARCHIVE_BYTES);
            }
        });

        let sig = key.sign(ARCHIVE_BYTES, "99.0.0");
        let archive_url = format!("http://127.0.0.1:{remote_archive_port}/{ARCHIVE}");
        let platform = serde_json::json!({ "signature": sig, "url": archive_url });
        let manifest = serde_json::json!({
            "version": "99.0.0",
            "notes": "Remote release",
            "platforms": { "darwin-aarch64": platform, "darwin-x86_64": platform },
        });
        let (remote_port, _) = counting_server(manifest.to_string());

        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            serde_json::json!({
                "pubkey": key.pubkey(),
                "endpoints": [],
                "dangerousInsecureTransportProtocol": true,
                "requireSignedVersion": true,
            }),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();

        let updates = Updates {
            exe: "/Applications/Nunchiro.app/Contents/MacOS/nunchiro-app".into(),
            cli: None,
            feed: Some(Feed {
                port: local_port,
                remote_endpoints: vec![format!("http://127.0.0.1:{remote_port}/{MANIFEST}")],
                local_endpoint: None,
                paths: FeedPaths {
                    floor: dir.join(FLOOR),
                    auto_check: auto_flag,
                    last_check: dir.join(LAST_CHECK),
                },
                test_remote_archive_port: Some(remote_archive_port),
            }),
            ready: Mutex::new(None),
            details: std::sync::Mutex::new(None),
            logged: std::sync::Mutex::new(None),
        };

        let found =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, 1_700_000_000));
        assert_eq!(download_hits.load(Ordering::SeqCst), 1);
        assert_eq!(found, Ok(None));
        assert!(tauri::async_runtime::block_on(updates.ready.lock()).is_none());
        assert!(lock(&updates.details).is_none());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rising_floor_invalidates_stale_staged_release_and_details() {
        let key = Signer::new();
        let (dir, app, updates, _) =
            remote_harness("stale-floor", &key, "99.0.0", Some("Release 99"), false);
        let t0 = 1_700_000_000u64;

        // Stage 99.0.0 while no floor is set.
        let first = tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, t0));
        assert_eq!(first, Ok(Some("99.0.0".into())));
        assert!(lock(&updates.details).is_some());

        // Floor rises above the staged release; next within-cadence check (no endpoints queried) must invalidate it.
        fs::write(dir.join(FLOOR), "100.0.0\n").unwrap();
        let idle = tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, t0 + 60));
        assert_eq!(idle, Ok(None));
        assert!(tauri::async_runtime::block_on(updates.ready.lock()).is_none());
        assert!(lock(&updates.details).is_none());

        // Re-stage 99.0.0, then raise floor and run a manual check where the feed still serves 99.0.0.
        fs::remove_file(dir.join(FLOOR)).unwrap();
        let restaged =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, true, t0 + 90));
        assert_eq!(restaged, Ok(Some("99.0.0".into())));
        fs::write(dir.join(FLOOR), "100.0.0\n").unwrap();
        let manual =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, true, t0 + 120));
        assert_eq!(manual, Ok(None));
        assert!(tauri::async_runtime::block_on(updates.ready.lock()).is_none());
        assert!(lock(&updates.details).is_none());

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn version_allowed_fails_closed_on_invalid_or_non_file_floor() {
        let dir = scratch("floor-fail-closed");
        let floor_file = dir.join(FLOOR);
        let running = semver::Version::parse("0.1.0").unwrap();

        // Missing floor file allows versions strictly newer than running.
        assert!(version_allowed("0.2.0", &running, &floor_file));

        // Empty floor file fails closed.
        fs::write(&floor_file, "").unwrap();
        assert!(!version_allowed("0.2.0", &running, &floor_file));

        // Corrupt floor file fails closed.
        fs::write(&floor_file, "junk\n").unwrap();
        assert!(!version_allowed("0.2.0", &running, &floor_file));

        // Oversized floor file (> 64 KiB) fails closed.
        let mut oversized = b"0.1.0\n".to_vec();
        oversized.extend(std::iter::repeat_n(b' ', 64 * 1024));
        fs::write(&floor_file, &oversized).unwrap();
        assert!(!version_allowed("0.2.0", &running, &floor_file));

        // FIFO fails closed without blocking.
        fs::remove_file(&floor_file).unwrap();
        let c = std::ffi::CString::new(floor_file.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(!version_allowed("0.2.0", &running, &floor_file));
        fs::remove_file(&floor_file).unwrap();

        // Symlink pointing to a low floor fails closed, and raise_floor refuses without writing target.
        let target = dir.join("low-floor");
        fs::write(&target, "0.1.0\n").unwrap();
        std::os::unix::fs::symlink(&target, &floor_file).unwrap();
        assert!(!version_allowed("0.2.0", &running, &floor_file));
        let err = raise_floor(&floor_file, &semver::Version::parse("0.3.0").unwrap()).unwrap_err();
        assert!(err.contains("is a link"), "{err}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "0.1.0\n");

        // End-to-end find_at also clears staged state and refuses offers on corrupt/symlinked floor.
        let key = Signer::new();
        let (fdir, app, updates, _) =
            remote_harness("floor-invalid-find", &key, "99.0.0", Some("Notes"), false);
        let t0 = 1_700_000_000u64;
        assert_eq!(
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, true, t0)),
            Ok(Some("99.0.0".into()))
        );
        fs::write(fdir.join(FLOOR), "corrupt\n").unwrap();
        assert_eq!(
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, true, t0 + 10)),
            Ok(None)
        );
        assert!(tauri::async_runtime::block_on(updates.ready.lock()).is_none());
        assert!(lock(&updates.details).is_none());

        fs::remove_dir_all(fdir).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_remote_check_does_not_burn_daily_cadence() {
        let key = Signer::new();
        let dir = feed("offline-cadence");
        let local_port = serve(dir.clone()).unwrap();
        // Bind and immediately drop a listener so connecting to this port fails deterministically.
        let dead_port = {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            l.local_addr().unwrap().port()
        };
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            serde_json::json!({
                "pubkey": key.pubkey(),
                "endpoints": [],
                "dangerousInsecureTransportProtocol": true,
                "requireSignedVersion": true,
            }),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap();
        let updates = Updates {
            exe: "/Applications/Nunchiro.app/Contents/MacOS/nunchiro-app".into(),
            cli: None,
            feed: Some(Feed {
                port: local_port,
                remote_endpoints: vec![format!("http://127.0.0.1:{dead_port}/{MANIFEST}")],
                local_endpoint: None,
                paths: FeedPaths {
                    floor: dir.join(FLOOR),
                    auto_check: dir.join(AUTO_CHECK),
                    last_check: dir.join(LAST_CHECK),
                },
                test_remote_archive_port: None,
            }),
            ready: Mutex::new(None),
            details: std::sync::Mutex::new(None),
            logged: std::sync::Mutex::new(None),
        };
        let res =
            tauri::async_runtime::block_on(find_at(app.handle(), &updates, false, 1_700_000_000));
        assert!(res.is_err(), "unreachable remote endpoint must error");
        assert!(
            !dir.join(LAST_CHECK).exists(),
            "failed remote check must not burn the 24h cadence"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sanitize_notes_strips_additional_bidi_and_invisible_chars() {
        let raw = "A\u{00AD}B\u{061C}C\u{2060}D\u{2064}E\u{206A}F\u{206F}G";
        assert_eq!(sanitize_notes(Some(raw)).as_deref(), Some("ABCDEFG"));
    }

    #[test]
    fn is_local_archive_rejects_query_fragment_and_userinfo() {
        let u = |s: &str| s.parse::<Url>().unwrap();
        assert!(is_local_archive(
            &u(&format!("http://127.0.0.1:4000/{ARCHIVE}")),
            4000
        ));
        for bad in [
            format!("http://127.0.0.1:4000/{ARCHIVE}?x=1"),
            format!("http://127.0.0.1:4000/{ARCHIVE}#frag"),
            format!("http://user@127.0.0.1:4000/{ARCHIVE}"),
            format!("http://user:pass@127.0.0.1:4000/{ARCHIVE}"),
        ] {
            assert!(!is_local_archive(&u(&bad), 4000), "{bad}");
        }
    }
}
