//! The app window opens at the size and place it had last. They are kept in `window-place.json` under the app's home, so each
//! Mac has its own and a test run with a home of its own never touches the owner's. All numbers are logical points from
//! the top left corner of the main display.
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager, Monitor, Window};

/// Not `window.json`: that one is the core's, which writes its port there at each start.
const FILE: &str = "window-place.json";
pub const DEFAULT: (f64, f64) = (1440.0, 900.0);
pub const MIN: (f64, f64) = (900.0, 560.0);
/// The part of the window that a hand can take to move it (`.title` in web/src/styles.css).
const TITLE_BAR: f64 = 36.0;
/// A zoom is animated: a frame counts only once it has rested this long.
const REST: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// `frame` is the last normal one; a zoomed or full screen window does not change it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub frame: Rect,
    pub zoomed: bool,
}

/// `None` for a file that is missing or cannot be read: the window opens as on the first start.
pub fn load(home: &Path) -> Option<Kept> {
    serde_json::from_slice(&std::fs::read(home.join(FILE)).ok()?).ok()
}

/// Each write has a temporary file of its own: two saves can meet, also from two apps with one home.
pub fn save(home: &Path, kept: &Kept) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let tmp = home.join(format!("{FILE}.{}.{n}.tmp", std::process::id()));
    let saved = std::fs::write(&tmp, serde_json::to_vec(kept)?)
        .and_then(|()| std::fs::rename(&tmp, home.join(FILE)));
    if saved.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    saved
}

/// What to keep after a rest; `None` leaves the file as it is.
pub fn next(last: Option<Kept>, frame: Rect, zoomed: bool, full_screen: bool) -> Option<Kept> {
    let kept = match (full_screen, zoomed) {
        (true, _) => return None,
        (false, true) => Kept { zoomed, ..last? },
        (false, false) => Kept { frame, zoomed },
    };
    (last != Some(kept)).then_some(kept)
}

/// Where a kept frame opens on the displays connected now (their areas without menu bar and Dock). When less than half
/// of its title bar is on them, it opens in the middle of `main`.
pub fn fit(kept: Rect, displays: &[Rect], main: Rect) -> Rect {
    let bar = |d: &Rect| {
        let w = (kept.x + kept.w).min(d.x + d.w) - kept.x.max(d.x);
        let h = (kept.y + TITLE_BAR).min(d.y + d.h) - kept.y.max(d.y);
        w.max(0.0) * h.max(0.0)
    };
    let size = |d: &Rect| (kept.w.min(d.w).max(MIN.0), kept.h.min(d.h).max(MIN.1));
    let seen: f64 = displays.iter().map(bar).sum();
    let home = displays.iter().max_by(|a, b| bar(a).total_cmp(&bar(b)));
    match home {
        Some(d) if seen * 2.0 >= kept.w * TITLE_BAR => {
            let (w, h) = size(d);
            let x = if w < kept.w { d.x } else { kept.x };
            let y = if h < kept.h { d.y } else { kept.y };
            Rect { x, y, w, h }
        }
        _ => {
            let (w, h) = size(&main);
            let x = main.x + (main.w - w) / 2.0;
            let y = main.y + (main.h - h) / 2.0;
            Rect { x, y, w, h }
        }
    }
}

fn area(m: &Monitor) -> Rect {
    let (at, size) = (m.work_area().position, m.work_area().size);
    let at = at.to_logical::<f64>(m.scale_factor());
    let size = size.to_logical::<f64>(m.scale_factor());
    Rect {
        x: at.x,
        y: at.y,
        w: size.width,
        h: size.height,
    }
}

/// The kept frame for a new window, and whether it was zoomed; `None` opens it as on the first start.
pub fn opening(app: &AppHandle) -> Option<Kept> {
    let kept = load(&crate::home().ok()?)?;
    let main = area(&app.primary_monitor().ok()??);
    let displays: Vec<Rect> = app.available_monitors().ok()?.iter().map(area).collect();
    Some(Kept {
        frame: fit(kept.frame, &displays, main),
        ..kept
    })
}

/// Keeps the frame that `window` has now.
pub fn keep(window: &Window) {
    let now = || -> Option<()> {
        let home = crate::home().ok()?;
        let scale = window.scale_factor().ok()?;
        let at = window.outer_position().ok()?.to_logical::<f64>(scale);
        let size = window.inner_size().ok()?.to_logical::<f64>(scale);
        let frame = Rect {
            x: at.x,
            y: at.y,
            w: size.width,
            h: size.height,
        };
        let (zoomed, full) = (window.is_maximized().ok()?, window.is_fullscreen().ok()?);
        save(&home, &next(load(&home), frame, zoomed, full)?).ok()
    };
    let _ = now(); // a size that cannot be kept is no reason to disturb anybody
}

/// The window moved or changed its size: kept once it rests.
pub fn changed(app: &AppHandle) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let mine = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(REST).await;
        if LAST.load(Ordering::Relaxed) == mine
            && let Some(window) = app.get_window("main")
        {
            keep(&window);
        }
    });
}
