//! One count per place, scoped to this core home. Only fixed labels, counts and times reach the Digest.
//! The error and any filenames stay in the usual redacted log. A failed write never needs another write.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Place {
    History,
    Sessions,
    Tasks,
    Room,
    Notes,
    Schedules,
    Team,
    Settings,
    Receipts,
    Libraries,
    Core,
    App,
    Window,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Count {
    pub at: u64,
    pub count: u64,
}

pub(crate) type Counts = BTreeMap<Place, Count>;
static FAULTS: Mutex<BTreeMap<PathBuf, Counts>> = Mutex::new(BTreeMap::new());

fn locked() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Counts>> {
    FAULTS.lock().unwrap_or_else(|e| e.into_inner())
}

fn add(counts: &mut Counts, place: Place, at: u64) {
    let row = counts.entry(place).or_default();
    row.at = row.at.max(at);
    row.count = row.count.saturating_add(1);
}

pub(crate) fn record(home: &Path, place: Place, message: fmt::Arguments<'_>) {
    eprintln!("{message}");
    add(
        locked().entry(home.to_owned()).or_default(),
        place,
        crate::queue::now_ms(),
    );
}

pub(crate) fn snapshot(home: &Path) -> Counts {
    locked().get(home).cloned().unwrap_or_default()
}

/// Only the timestamp headers of the app's bounded reports matter. The previous file can hold
/// reports written since the last start. A saved timestamp prevents counting either file twice.
fn app_reports(home: &Path, counts: &mut Counts, now: u64) {
    for (place, name) in [
        (Place::App, "app-panic.log"),
        (Place::Window, "window-crash.log"),
    ] {
        let seen = counts.get(&place).map_or(0, |row| row.at);
        for file in [format!("{name}.1"), name.to_string()] {
            let Ok(bytes) = crate::store::read_regular(&home.join("logs").join(file)) else {
                continue;
            };
            for line in bytes.split(|b| *b == b'\n') {
                let Some(seconds) = line
                    .strip_prefix(b"--- ")
                    .and_then(|s| s.strip_suffix(b" (unix seconds)"))
                else {
                    continue;
                };
                let Some(at) = std::str::from_utf8(seconds)
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .and_then(|s| s.checked_mul(1000))
                else {
                    continue;
                };
                if at > seen && at <= now {
                    add(counts, place, at);
                }
            }
        }
    }
}

/// The app can reopen while its core keeps running. Read its reports when the window obtains
/// its token, without a new timer or any disk access under the fault lock.
pub(crate) fn window_opened(home: &Path) {
    let mut reports = snapshot(home);
    app_reports(home, &mut reports, crate::queue::now_ms());
    let mut all = locked();
    let counts = all.entry(home.to_owned()).or_default();
    for place in [Place::App, Place::Window] {
        if let Some(row) = reports.get(&place)
            && row.at > counts.get(&place).map_or(0, |previous| previous.at)
        {
            counts.insert(place, *row);
        }
    }
}

/// Called under core.lock before the previous socket is removed. A normal stop or restart removes it.
pub(crate) fn start(home: &Path, interrupted: bool) {
    let now = crate::queue::now_ms();
    let mut counts = crate::store::read_regular(&home.join(crate::record::FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<crate::record::Record>(&bytes).ok())
        .unwrap_or_default()
        .faults;
    app_reports(home, &mut counts, now);
    if interrupted {
        add(&mut counts, Place::Core, now);
    }
    locked().insert(home.to_owned(), counts);
    crate::record::checkpoint_faults(home);
}

impl Place {
    pub(super) fn message(self) -> &'static str {
        match self {
            Self::History => "Terminal history could not be saved",
            Self::Sessions => "Session details could not be saved",
            Self::Tasks => "Task records could not be saved",
            Self::Room => "Room messages could not be saved",
            Self::Notes => "Project notes could not be saved",
            Self::Schedules => "Schedule records could not be saved",
            Self::Team => "Team records could not be saved",
            Self::Settings => "Settings could not be saved",
            Self::Receipts => "Activity records could not be saved",
            Self::Libraries => "Library settings could not be saved",
            Self::Core => "The core stopped unexpectedly",
            Self::App => "The app crashed",
            Self::Window => "The window crashed",
        }
    }
}

#[cfg(test)]
mod tests;
