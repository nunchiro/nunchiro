//! The Board stages that another Mac may draw. A goal, a note, the reason of "not now" and a path never leave this Mac.
use crate::ledger::road;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

// The bounds of a stored road (`ledger/road`), held again on what arrives.
const PROJECTS: usize = 256;
const STAGES: usize = 20;
const CARDS: usize = 100;
/// All roads of one Mac. The line also carries its tree and its decisions.
const LIMIT: usize = 2 * 1024 * 1024;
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
/// A task or a road of this Mac changed: the next ask makes the projection again.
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Road {
    Stages { stages: Vec<PeerStage> },
    Failed,
}

/// Only `Present` can say that a project has no stages: by leaving it out. The key is the one of `TreeProject`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Roads {
    Present { projects: BTreeMap<String, Road> },
    TooLarge,
    Failed,
}

fn hash(id: &str) -> String {
    crate::team::face::sha256_hex(id.as_bytes())
}
fn is_hash(id: &str) -> bool {
    crate::team::face::is_hex(id, 64)
}
fn words(text: &str, max: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !super::meta::is_hidden_unicode(*c))
        .take(max)
        .collect()
}

/// `plan`: what the owner's own Board reads (`task road show`). Every field that crosses is named here.
pub(crate) fn project(plan: &Value) -> Vec<PeerStage> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let stages = list(&plan["stages"]);
    let ids: BTreeSet<String> = stages
        .iter()
        .flat_map(|s| list(&s["cards"]))
        .map(|c| text(&c["card"]["id"]))
        .collect();
    stages
        .iter()
        .map(|s| PeerStage {
            name: words(&text(&s["name"]), 64),
            kind: s["kind"].as_str().map(str::to_owned),
            cards: list(&s["cards"])
                .iter()
                .map(|c| PeerCard {
                    id: hash(&text(&c["card"]["id"])),
                    title: words(&text(&c["card"]["title"]), 200),
                    state: text(&c["state"]),
                    not_now: !c["card"]["not_now"].is_null(),
                    parent: c["card"]["parent"]
                        .as_str()
                        .filter(|p| ids.contains(*p))
                        .map(hash),
                    edges: c["edges"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(id, _)| ids.contains(*id))
                        .map(|(id, e)| {
                            let on = |k: &str| e[k] == Value::Bool(true);
                            let edge = PeerEdge {
                                needs: on("needs"),
                                after: on("after"),
                            };
                            (hash(id), edge)
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

/// The roads of this Mac as the last ask left them.
#[derive(Default)]
pub(crate) struct Own {
    key: Option<(u64, BTreeSet<String>)>,
    roads: Option<Roads>,
}

/// Off the registry lock. `places`: the projects of this Mac. A failed read keeps no key, so the next ask reads again.
pub(crate) fn own(store: &Mutex<Own>, home: &Path, places: BTreeSet<String>) -> Roads {
    let Ok(mut own) = store.lock() else {
        return Roads::Failed;
    };
    // Taken before the read: a change during it makes the next ask read again.
    let key = (REVISION.load(Ordering::Acquire), places);
    if own.key.as_ref() == Some(&key)
        && let Some(roads) = &own.roads
    {
        return roads.clone();
    }
    let roads = collect(home, &key.1);
    let whole = match &roads {
        Roads::Present { projects } => !projects.values().any(|r| *r == Road::Failed),
        Roads::TooLarge => true,
        Roads::Failed => false,
    };
    *own = Own {
        key: whole.then_some(key),
        roads: Some(roads.clone()),
    };
    roads
}

fn collect(home: &Path, places: &BTreeSet<String>) -> Roads {
    let Ok(kept) = road::kept(home) else {
        return Roads::Failed;
    };
    let mut projects = BTreeMap::new();
    for place in places {
        let key = hash(place);
        if kept.contains(&key)
            && let Some(road) = road::share(home, Path::new(place))
        {
            projects.insert(key, road);
        }
    }
    let roads = Roads::Present { projects };
    match serde_json::to_vec(&roads) {
        Ok(bytes) if bytes.len() <= LIMIT => roads,
        Ok(_) => Roads::TooLarge,
        Err(_) => Roads::Failed,
    }
}

impl Roads {
    /// A frame that cannot be read is a failed read, never an empty one.
    pub(super) fn read(value: Value) -> Self {
        let Ok(mut roads) = serde_json::from_value(value) else {
            return Self::Failed;
        };
        if let Self::Present { projects } = &mut roads {
            projects.retain(|key, _| is_hash(key));
            if projects.len() > PROJECTS {
                return Self::TooLarge;
            }
            for road in projects.values_mut() {
                if let Road::Stages { stages } = road
                    && !bounded(stages)
                {
                    *road = Road::Failed;
                }
            }
        }
        roads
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

/// Why the stages shown are not the ones of now.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Old {
    Failed,
    TooLarge,
    /// That core does not send stages.
    Unsupported,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HeldRoad {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<Old>,
    pub stages: Vec<PeerStage>,
}

/// What the owner of this Mac sees of another one: the last good stages, and whether they are old.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct HeldRoads {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<Old>,
    pub projects: BTreeMap<String, HeldRoad>,
    /// The Mac behind the alias. Stages of a former one are dropped.
    #[serde(skip)]
    machine: String,
}

/// `new` is absent from an older core.
pub(super) fn merge(
    held: Option<&Arc<HeldRoads>>,
    machine: &str,
    new: Option<Roads>,
) -> Option<Arc<HeldRoads>> {
    let mut last = held
        .filter(|h| h.machine == machine)
        .map(|h| HeldRoads::clone(h));
    if last.is_none() && new.is_none() {
        return None;
    }
    let mut next = last.take().unwrap_or_default();
    next.machine = machine.into();
    next.old = match new {
        None => Some(Old::Unsupported),
        Some(Roads::TooLarge) => Some(Old::TooLarge),
        Some(Roads::Failed) => Some(Old::Failed),
        Some(Roads::Present { projects }) => {
            let mut before = std::mem::take(&mut next.projects);
            next.projects = projects
                .into_iter()
                .map(|(key, road)| {
                    let held = match road {
                        Road::Stages { stages } => HeldRoad { old: None, stages },
                        Road::Failed => HeldRoad {
                            old: Some(Old::Failed),
                            stages: before.remove(&key).unwrap_or_default().stages,
                        },
                    };
                    (key, held)
                })
                .collect();
            None
        }
    };
    Some(Arc::new(next))
}
