//! Display metadata on the existing read-only peer stream. A key identifies a folder for
//! drawing only. It never grants access to the folder or becomes a start mapping.
use crate::{api::Session, tree::Tree};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static REVISION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn changed() {
    REVISION.fetch_add(1, Ordering::Release);
    crate::pty::wake_windows();
}

pub(crate) fn revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct TreeProject {
    key: String,
    name: String,
    named: bool,
    added: Option<usize>,
    pinned: bool,
    /// Group name, group position and position within the group.
    group: Option<(String, usize, usize)>,
}

fn key(path: &str) -> String {
    crate::team::face::sha256_hex(path.as_bytes())
}

fn label(text: &str) -> String {
    if !text.starts_with(['/', '~']) {
        return text.to_owned();
    }
    text.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("/")
        .chars()
        .filter(|c| !c.is_control())
        .take(255)
        .collect()
}

fn row<'a>(rows: &'a mut BTreeMap<String, TreeProject>, path: &str) -> &'a mut TreeProject {
    rows.entry(key(path)).or_insert_with_key(|id| TreeProject {
        key: id.clone(),
        name: label(path),
        named: false,
        added: None,
        pinned: false,
        group: None,
    })
}

/// Include filings of session projects too. Sessions themselves travel on the row stream.
pub fn share(tree: &Tree, sessions: &[Session]) -> Vec<TreeProject> {
    let repos: BTreeMap<_, _> = sessions
        .iter()
        .filter(|s| s.machine.is_none())
        .filter_map(|s| Some((s.project.to_str()?, s.repo.as_ref()?.to_str()?)))
        .collect();
    let mut rows = BTreeMap::new();
    for (i, path) in tree.added.iter().enumerate() {
        let path = repos.get(path.as_str()).copied().unwrap_or(path);
        row(&mut rows, path).added.get_or_insert(i);
    }
    for path in &tree.pins {
        row(&mut rows, path).pinned = true;
    }
    for (path, name) in &tree.names {
        let p = row(&mut rows, path);
        p.named = true;
        p.name = label(name);
    }
    for (i, group) in tree.groups.iter().enumerate() {
        for (j, path) in group.projects.iter().enumerate() {
            row(&mut rows, path).group = Some((label(&group.name), i, j));
        }
    }
    rows.into_values().collect()
}

pub(super) fn validate(rows: &mut Vec<TreeProject>) {
    let mut seen = BTreeSet::new();
    rows.retain(|p| {
        crate::team::face::is_hex(&p.key, 64)
            && seen.insert(p.key.clone())
            && !p.name.is_empty()
            && p.name.len() <= 1024
            && !p.name.chars().any(char::is_control)
            && p.group.as_ref().is_none_or(|(g, _, _)| {
                !g.is_empty() && g.len() <= 1024 && !g.chars().any(char::is_control)
            })
    });
}

pub(super) struct Cached {
    rows: Vec<TreeProject>,
    folders: BTreeSet<PathBuf>,
}

pub(super) fn cached(state: &super::State, alias: &str) -> Option<Cached> {
    let rows = state.trees.get(alias)?.clone();
    let folders = state
        .cache
        .get(alias)
        .into_iter()
        .flatten()
        .map(|r| r.repo.as_ref().unwrap_or(&r.project).clone())
        .collect();
    Some(Cached { rows, folders })
}

impl Cached {
    /// Off the registry lock, match keys only against session folders and links already
    /// visible to this owner. An unfamiliar key stays opaque, never a path from a peer.
    pub(super) fn for_owner(mut self, links: &BTreeMap<PathBuf, PathBuf>) -> Vec<TreeProject> {
        let known: BTreeMap<_, _> = self
            .folders
            .iter()
            .chain(links.values())
            .filter_map(|p| p.to_str())
            .map(|p| (key(p), p))
            .collect();
        for p in &mut self.rows {
            if let Some(path) = known.get(&p.key) {
                p.key = path.to_string();
            }
        }
        self.rows
    }
}
