//! A crash leaves a report on disk. The app's own panic (message, place, backtrace) goes to `logs/app-panic.log`;
//! the window's crash screen sends what it shows under "Copy details" to `window_crash`, written to
//! `logs/window-crash.log`. Both files sit in the core home's `logs/` beside core.log. Each report is cut to `REPORT_MAX`,
//! long token-like runs are masked, a file past `FILE_MAX` starts over (the previous one kept as `.1`), and the window
//! may write once per `GAP` (a crash loop writes one report, not thousands).
use std::{
    fs,
    io::Write,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REPORT_MAX: usize = 8 << 10;
const FILE_MAX: u64 = 256 << 10;
const GAP: Duration = Duration::from_secs(10);
/// A run this long of letters, digits, `-` and `_` reads as a token or key, never as words of a message.
const TOKEN_RUN: usize = 24;

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Installed once at start, before any window: the previous hook still prints to stderr.
pub fn install() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Ok(home) = crate::home() {
            let place = info
                .location()
                .map_or_else(String::new, |l| format!(" at {}:{}", l.file(), l.line()));
            let payload = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_default();
            let thread = std::thread::current();
            let text = format!(
                "panic in thread {}{place}: {payload}\n{}",
                thread.name().unwrap_or("<unnamed>"),
                std::backtrace::Backtrace::force_capture()
            );
            let _ = write(&home, "app-panic.log", &text);
        }
        previous(info);
    }));
}

/// The crash screen's report (main window only). `Ok(false)`: dropped, another report was written under `GAP` ago.
#[tauri::command]
pub fn window_crash<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    details: String,
) -> Result<bool, String> {
    crate::cli_install::main_only(&webview)?;
    if !due(&LAST, Instant::now()) {
        return Ok(false);
    }
    let home = crate::home()?;
    write(&home, "window-crash.log", &details)
        .map_err(|e| format!("crash report not written: {e}"))?;
    Ok(true)
}

fn due(last: &Mutex<Option<Instant>>, now: Instant) -> bool {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| now.saturating_duration_since(at) < GAP) {
        return false;
    }
    *last = Some(now);
    true
}

/// One report: a time line, then the text cut and masked, appended to `<home>/logs/<name>`.
fn write(home: &Path, name: &str, text: &str) -> std::io::Result<()> {
    let dir = home.join("logs");
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    if fs::metadata(&path).is_ok_and(|m| m.len() > FILE_MAX) {
        fs::rename(&path, dir.join(format!("{name}.1")))?;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
    }
    writeln!(f, "--- {secs} (unix seconds)\n{}", report(text))
}

fn report(text: &str) -> String {
    let cut = match text.char_indices().nth(REPORT_MAX) {
        Some((i, _)) => format!("{} [cut]", &text[..i]),
        None => text.to_string(),
    };
    mask(&cut)
}

fn mask(text: &str) -> String {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        out.push_str(if run.len() >= TOKEN_RUN {
            "[masked]"
        } else {
            run
        });
        run.clear();
    };
    for c in text.chars() {
        if word(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_cut_and_its_tokens_masked() {
        let token = "a".repeat(TOKEN_RUN);
        assert_eq!(
            mask(&format!(
                "TypeError: x is undefined (ws://127.0.0.1:4000/?token={token})"
            )),
            "TypeError: x is undefined (ws://127.0.0.1:4000/?token=[masked])"
        );
        assert_eq!(mask("at render (App.tsx:12:3)"), "at render (App.tsx:12:3)");
        let long = "é ".repeat(REPORT_MAX);
        let r = report(&long);
        assert!(r.ends_with(" [cut]") && r.chars().count() == REPORT_MAX + 6);
    }

    #[test]
    fn the_window_writes_once_per_gap() {
        let last = Mutex::new(None);
        let t = Instant::now();
        assert!(due(&last, t));
        assert!(!due(&last, t + GAP - Duration::from_millis(1)));
        assert!(due(&last, t + GAP));
    }

    #[test]
    fn reports_append_and_a_full_file_starts_over() {
        let home = std::env::temp_dir().join(format!("nunchiro-crash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        write(&home, "window-crash.log", "first").unwrap();
        write(&home, "window-crash.log", "second").unwrap();
        let log = home.join("logs/window-crash.log");
        let text = fs::read_to_string(&log).unwrap();
        assert!(
            text.contains("\nfirst\n") && text.contains("\nsecond\n"),
            "{text}"
        );
        fs::write(&log, vec![b'x'; FILE_MAX as usize + 1]).unwrap();
        write(&home, "window-crash.log", "third").unwrap();
        assert!(fs::read_to_string(&log).unwrap().contains("\nthird\n"));
        assert!(home.join("logs/window-crash.log.1").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&log).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let _ = fs::remove_dir_all(&home);
    }
}
