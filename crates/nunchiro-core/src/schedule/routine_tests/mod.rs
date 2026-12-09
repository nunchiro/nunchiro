mod auth;
mod dst;
mod engine;
mod recovery;
mod sidecar;

use super::routine::{AlongsideConfig, InputSource, KeyedItem, RoutineMode, SourceFetcher};
use super::{AgentKind, Run};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub(super) fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nunchiro-routine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

pub(super) fn make_run(dir: &Path) -> Run {
    Run {
        kind: AgentKind::Claude,
        project: dir.to_path_buf(),
        label: "morning".into(),
        model: None,
        effort: None,
        task: Some("Summarize changes.".into()),
        teammate: None,
        level: None,
    }
}

pub(super) fn known(dir: &Path) -> BTreeSet<String> {
    BTreeSet::from([dir.to_string_lossy().into_owned()])
}

pub(super) fn sample_cfg(entry_id: &str, inputs: Vec<InputSource>) -> AlongsideConfig {
    AlongsideConfig {
        entry_id: entry_id.into(),
        mode: RoutineMode::Alongside,
        inputs,
        page: Some("daily_brief".into()),
        min_force_hours: Some(24),
        seal: String::new(),
    }
}

pub(super) struct MapFetcher {
    pub results: BTreeMap<InputSource, Result<Vec<KeyedItem>, String>>,
}

impl MapFetcher {
    pub(super) fn new() -> Self {
        Self {
            results: BTreeMap::new(),
        }
    }

    pub(super) fn ok(mut self, source: InputSource, items: Vec<KeyedItem>) -> Self {
        self.results.insert(source, Ok(items));
        self
    }

    pub(super) fn err(mut self, source: InputSource, reason: &str) -> Self {
        self.results.insert(source, Err(reason.into()));
        self
    }
}

impl SourceFetcher for MapFetcher {
    fn fetch(&self, source: InputSource) -> Result<Vec<KeyedItem>, String> {
        self.results
            .get(&source)
            .cloned()
            .unwrap_or_else(|| Err(format!("missing stub for {}", source.as_str())))
    }
}
