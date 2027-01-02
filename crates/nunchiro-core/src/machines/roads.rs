//! The Board stages that another Mac may draw. A goal, a note, the reason of "not now" and a path never leave this Mac.
use crate::ledger::road;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

// The bounds of a stored road (`ledger/road`), held again on what arrives.
const STAGES: usize = 20;
const CARDS: usize = 100;
const STATES: [&str; 7] = [
    "idea",
    "open",
    "outstanding",
    "done",
    "merged",
    "dropped",
    "removed",
];

static REVISION: AtomicU64 = AtomicU64::new(0);
/// A task or a road of this Mac was saved: the next ask makes the projection again.
pub(crate) fn touch() {
    REVISION.fetch_add(1, Ordering::Release);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PeerStage {
    pub name: String,
    #[serde(default)]
    pub kind: Option<String>,
    pub cards: Vec<PeerCard>,
}

/// `id`, `parent` and the keys of `edges` are hashes. They only tell the cards of one road apart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PeerCard {
    pub id: String,
    pub title: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_now: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub edges: BTreeMap<String, PeerEdge>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PeerEdge {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after: bool,
}

/// Why the stages are not the ones of now.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Old {
    Failed,
    TooLarge,
    /// That core does not send stages.
    Unsupported,
}

/// One project. With `old`, the stages are the last good ones, or none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Road {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<Old>,
    pub stages: Vec<PeerStage>,
}

/// One Mac. Without `old`, a project that is left out has no stages. The key is the one of `TreeProject`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Roads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<Old>,
    pub projects: BTreeMap<String, Road>,
}

pub(crate) fn hash(id: &str) -> String {
    crate::team::face::sha256_hex(id.as_bytes())
}
fn is_hash(id: &str) -> bool {
    crate::team::face::is_hex(id, 64)
}

/// The roads of this Mac as the last ask left them, and what they were made from.
#[derive(Default)]
pub(crate) struct Own {
    key: Option<(u64, Option<BTreeSet<String>>)>,
    roads: Roads,
}

/// Off the registry lock. `places`: every project of this Mac; none when that list is not complete. Without a change,
/// only a project that could not be read is read again.
pub(crate) fn own(store: &Mutex<Own>, home: &Path, places: Option<BTreeSet<String>>) -> Roads {
    let Ok(mut own) = store.lock() else {
        return Roads::none(Old::Failed);
    };
    // Taken before the read: a change during it makes the next ask read again.
    let key = (REVISION.load(Ordering::Acquire), places);
    let same = own.key.as_ref() == Some(&key);
    if same && own.roads.projects.values().all(|r| r.old.is_none()) {
        return own.roads.clone();
    }
    let (Some(places), Ok(kept)) = (&key.1, road::kept(home)) else {
        own.key = None;
        own.roads.old = Some(Old::Failed);
        return own.roads.clone();
    };
    let mut last = std::mem::take(&mut own.roads.projects);
    own.roads.old = None;
    for place in places {
        let id = hash(place);
        let before = last.remove(&id).unwrap_or_default();
        let road = if same && before.old.is_none() {
            before
        } else if !kept.contains(&id) {
            continue;
        } else {
            match road::share(home, Path::new(place)) {
                Ok(stages) => Road { old: None, stages },
                Err(_) => Road {
                    old: Some(Old::Failed),
                    ..before
                },
            }
        };
        if road != Road::default() {
            own.roads.projects.insert(id, road);
        }
    }
    own.key = Some(key);
    own.roads.clone()
}

impl Roads {
    pub fn none(old: Old) -> Self {
        Self {
            old: Some(old),
            projects: BTreeMap::new(),
        }
    }

    /// What cannot be read, or not all of it, is a failed read and never an empty one.
    pub(super) fn read(value: Value) -> Self {
        match serde_json::from_value::<Self>(value) {
            Ok(mut roads) if roads.projects.keys().all(|k| is_hash(k)) => {
                for road in roads.projects.values_mut() {
                    if !bounded(&mut road.stages) {
                        *road = Road {
                            old: Some(Old::Failed),
                            stages: vec![],
                        };
                    }
                }
                roads
            }
            _ => Self::none(Old::Failed),
        }
    }
}

fn bounded(stages: &mut [PeerStage]) -> bool {
    let ids: BTreeSet<String> = stages
        .iter()
        .flat_map(|s| &s.cards)
        .map(|c| c.id.clone())
        .collect();
    let count: usize = stages.iter().map(|s| s.cards.len()).sum();
    if stages.len() > STAGES
        || count > CARDS
        || ids.len() != count
        || !ids.iter().all(|i| is_hash(i))
    {
        return false;
    }
    let mut names = BTreeSet::new();
    stages.iter_mut().all(|s| {
        s.name = words(&s.name, 64);
        s.kind
            .take_if(|k| !matches!(k.as_str(), "safety" | "later"));
        for c in &mut s.cards {
            c.title = words(&c.title, 200);
            if !STATES.contains(&c.state.as_str()) {
                c.state = "unknown".into();
            }
            c.parent.take_if(|p| !ids.contains(p));
            c.edges.retain(|id, _| ids.contains(id));
        }
        !s.name.is_empty() && names.insert(s.name.clone())
    })
}

fn words(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !super::meta::is_hidden_unicode(*c))
        .take(max)
        .collect()
}

/// Puts the last good stages where the new read has none. `new` is absent from an older core.
pub(super) fn merge(last: Option<&Roads>, new: Option<Roads>) -> Option<Roads> {
    let Some(mut new) = new else {
        let mut last = last?.clone();
        last.old = Some(Old::Unsupported);
        return Some(last);
    };
    let Some(last) = last else { return Some(new) };
    if new.old.is_some() && new.projects.is_empty() {
        new.projects.clone_from(&last.projects);
    }
    for (key, road) in &mut new.projects {
        if road.old.is_some()
            && road.stages.is_empty()
            && let Some(last) = last.projects.get(key)
        {
            road.stages.clone_from(&last.stages);
        }
    }
    Some(new)
}
