//! Display metadata on the existing read-only peer stream. A key identifies a folder for
//! drawing only. It never grants access to the folder or becomes a start mapping.
use crate::{api::Session, tree::Tree};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static REVISION: AtomicU64 = AtomicU64::new(0);

/// Only the three lists from the same owner List reply that supplies the session rows.
pub const PEER_LIMIT: usize = 8 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PeerDecisions {
    pub asks: Vec<crate::queue::view::AskView>,
    pub owner_decisions: Vec<crate::queue::Decision>,
    pub board_decisions: Vec<crate::board::Decision>,
}

// A single field, including nested owner data, must fit the window's display budget.
fn bounded_text(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(s) => {
            s.len() <= 16 * 1024
                && !s
                    .chars()
                    .any(|c| c.is_control() || super::meta::is_hidden_unicode(c))
        }
        serde_json::Value::Array(values) => values.iter().all(bounded_text),
        serde_json::Value::Object(fields) => fields.values().all(bounded_text),
        _ => true,
    }
}

impl PeerDecisions {
    pub(super) fn read(mut value: serde_json::Value) -> Option<Self> {
        let mut total = 0;
        for name in ["asks", "owner_decisions", "board_decisions"] {
            let items = value.get_mut(name)?.as_array_mut()?;
            total += items.len();
            items.retain(bounded_text);
        }
        if total > 4096 {
            return None;
        }
        let mut lists: Self = serde_json::from_value(value).ok()?;
        let valid = |id: &str| !id.is_empty() && id.len() <= 1024;
        lists.owner_decisions.retain(|d| {
            valid(&d.id)
                && d.kind == crate::queue::Kind::Owner
                && d.owner.as_ref().is_some_and(|ask| {
                    ask.known_in_v010() && !crate::queue::receipt::is_receipt_ask(ask)
                })
        });
        lists.asks.retain(|a| {
            valid(&a.id)
                && a.v == 1
                && !matches!(
                    a.shape,
                    crate::queue::view::Shape::Unknown | crate::queue::view::Shape::Receipt
                )
                && (crate::queue::view::PHONE_TIERS
                    .iter()
                    .any(|(key, _)| *key == a.kind)
                    || matches!(a.kind.as_str(), "permission" | "question" | "dialog"))
        });
        lists.board_decisions.retain(|b| {
            valid(&b.id)
                && valid(&b.identity)
                && matches!(b.source.as_str(), "manual" | "integration" | "item")
        });
        Some(lists)
    }
}

#[derive(Serialize)]
pub(crate) struct WindowDecisions {
    pub machine: String,
    pub offline: bool,
    pub lists: Arc<PeerDecisions>,
}

pub(crate) fn decisions(state: &super::State) -> Vec<WindowDecisions> {
    state
        .decisions
        .iter()
        .map(|(machine, lists)| WindowDecisions {
            machine: machine.clone(),
            offline: state
                .channels
                .get(machine)
                .is_none_or(|c| c.state != super::ChannelState::Up),
            lists: lists.clone(),
        })
        .collect()
}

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
    rows: Option<Vec<TreeProject>>,
    roads: Option<Arc<super::roads::Roads>>,
    folders: BTreeSet<PathBuf>,
}

pub(super) fn cached(state: &super::State, alias: &str) -> Cached {
    let rows = state.trees.get(alias).cloned();
    let roads = state.roads.get(alias).map(|(_, roads)| roads.clone());
    let folders = state
        .cache
        .get(alias)
        .into_iter()
        .flatten()
        .map(|r| r.repo.as_ref().unwrap_or(&r.project).clone())
        .collect();
    Cached {
        rows,
        roads,
        folders,
    }
}

impl Cached {
    /// Off the registry lock, match keys only against session folders and links already
    /// visible to this owner. An unfamiliar key stays opaque, never a path from a peer.
    pub(super) fn for_owner(
        mut self,
        links: &BTreeMap<PathBuf, PathBuf>,
        notes: &BTreeMap<PathBuf, super::policy::FolderNote>,
    ) -> (Option<Vec<TreeProject>>, Option<super::roads::Roads>) {
        let known: BTreeMap<_, _> = self
            .folders
            .iter()
            .chain(links.values())
            .chain(notes.values().filter_map(|n| n.path.as_ref())) // the links of a read-only Mac
            .filter_map(|p| p.to_str())
            .map(|p| (key(p), p))
            .collect();
        for p in self.rows.iter_mut().flatten() {
            if let Some(path) = known.get(&p.key) {
                p.key = path.to_string();
            }
        }
        let roads = self.roads.map(|held| {
            let mut roads = Arc::unwrap_or_clone(held);
            roads.projects = std::mem::take(&mut roads.projects)
                .into_iter()
                .map(|(key, road)| (known.get(&key).map_or(key, |p| p.to_string()), road))
                .collect();
            roads
        });
        (self.rows, roads)
    }
}
