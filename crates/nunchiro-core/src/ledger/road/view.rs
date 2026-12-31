//! Capture the road and live tasks together. Resolve older cards without holding locks.
use super::{Card, GATE, Road, file, key, save, storage};
use crate::ledger::{Ledger, Task, archive};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(in crate::ledger) struct View {
    road: Road,
    tasks: BTreeMap<String, Task>,
    detail: Option<(usize, usize)>,
    warnings: Vec<String>,
    stream: Option<std::io::Result<archive::Stream>>,
}

pub(in crate::ledger) fn operate(
    home: &Path,
    place: &Path,
    named: &Path,
    words: &[&str],
) -> Result<View, String> {
    let gate = GATE.lock().map_err(|_| "road unavailable")?;
    let path = file(home, place);
    let mut warnings: Vec<_> = gate.get(&path).cloned().into_iter().collect();
    let mut clean = false;
    let ledger = Ledger::open(home);
    let result = ledger.hold_still(|| {
        if super::road_project(home, named)? != place {
            return Err("project changed, read the road again".into());
        }
        let tasks: BTreeMap<_, _> = ledger
            .read()?
            .tasks
            .into_iter()
            .filter(|t| t.place == place)
            .map(|t| (key(&t), t))
            .collect();
        let snapshot = storage::open(&path, &mut warnings)?;
        clean = snapshot.is_some() && warnings.is_empty();
        let (old, mut road) = match snapshot {
            Some((bytes, r)) => (Some(bytes), r),
            None => (
                None,
                Road {
                    v: 1,
                    stages: vec![],
                    extra: BTreeMap::new(),
                },
            ),
        };
        let detail = match words {
            ["show"] => None,
            ["show", id] => Some(road.find(id)?),
            ["show", _, ..] => return Err("use task road show [ID]".into()),
            _ => {
                road.edit(words, &tasks.values().collect::<Vec<_>>())?;
                save(&path, old.as_deref(), &road)?;
                if let Err(e) = super::transfer::clear_notice(&path) {
                    eprintln!("road notice: {e}");
                }
                None
            }
        };
        warnings.extend(super::locate_error(home, place, clean));
        let stream = road
            .cards()
            .any(|c| c.id.starts_with('t') && !tasks.contains_key(&c.id))
            .then(|| archive::snapshot(home));
        Ok(View {
            road,
            tasks,
            detail,
            warnings: std::mem::take(&mut warnings),
            stream,
        })
    })?;
    result.map_err(|e: String| {
        warnings.extend(super::locate_error(home, place, clean));
        warnings.push(e);
        warnings.join(". ")
    })
}

fn linked_card(card: &Card, live: Option<&Task>, tasks: &[&Task]) -> Value {
    let mut row = json!(card);
    if let Some(id) = live.and_then(|t| t.parent.as_ref())
        && let Some(parent) = tasks.iter().find(|p| &p.id == id)
    {
        row["parent"] = json!(key(parent));
    }
    row
}

fn edges(card: &Card, live: Option<&Task>, tasks: &[&Task]) -> Value {
    let mut edges = json!({});
    for id in &card.needs {
        edges[id]["needs"] = json!(true);
    }
    if let Some(t) = live {
        for id in &t.after {
            if let Some(b) = tasks.iter().find(|b| b.id == *id) {
                edges[key(b)]["after"] = json!(true);
            } else {
                edges[id] = json!({"after":true,"missing":true});
            }
        }
    }
    edges
}

impl View {
    pub(in crate::ledger) fn show(self) -> Value {
        let Self {
            road,
            tasks: live,
            detail,
            mut warnings,
            stream,
        } = self;
        let history = stream
            .and_then(|file| {
                let wanted: BTreeSet<_> = road
                    .cards()
                    .filter(|c| c.id.starts_with('t') && !live.contains_key(&c.id))
                    .map(|c| c.id.as_str())
                    .collect();
                match file.and_then(|s| archive::lookup(s, &wanted)) {
                    Ok(rows) => Some(rows),
                    Err(e) => {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            warnings.push(format!("Task archive: {e}"));
                        }
                        None
                    }
                }
            })
            .unwrap_or_default();
        let tasks: Vec<_> = live.values().collect();
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut stages = vec![];
        let mut result = json!({"conflict":road.order(&tasks).err()});
        for (s, stage) in road.stages.iter().enumerate() {
            let mut cards = vec![];
            let mut landed = 0;
            for (i, c) in stage.cards.iter().enumerate() {
                let t = live.get(&c.id);
                let mut card = linked_card(c, t, &tasks);
                let source = t
                    .map(|t| (&t.title, &t.closed))
                    .or_else(|| history.get(&c.id).map(|r| (&r.title, &r.closed)));
                if let Some((title, _)) = source {
                    card["title"] = json!(title);
                }
                let state = match source.and_then(|(_, close)| close.as_ref()) {
                    Some(close) => {
                        let state = match close.how.as_str() {
                            "done" | "merged" if close.open_work => "outstanding",
                            k @ ("done" | "merged" | "dropped" | "removed") => k,
                            _ => "unknown",
                        };
                        if state != "unknown" {
                            card["end"] = json!(state);
                            card["ended_at"] = json!(close.at);
                        }
                        state
                    }
                    None if c.id.starts_with('i') => "idea",
                    None if t.is_some() => "open",
                    None => "unknown",
                };
                if matches!(state, "merged" | "done") {
                    landed += 1;
                    *counts.entry("landed").or_default() += 1;
                }
                *counts.entry(state).or_default() += 1;
                if c.not_now.is_some() {
                    *counts.entry("deferred").or_default() += 1;
                }
                let order = edges(c, t, &tasks);
                if detail == Some((s, i)) {
                    result["card"] = card;
                    result["stage"] = json!(stage.name);
                    result["state"] = json!(state);
                    result["edges"] = order;
                    result["rev"] = json!(stage.revision(i));
                    result["detail"] = match t {
                        Some(t) => json!({"lines":t.lines,"notes":t.notes,"links":t.links}),
                        None if c.id.starts_with('i') => json!(c.note),
                        None => json!("live task details unavailable"),
                    };
                } else if detail.is_none() {
                    cards.push(
                        json!({"card":card,"state":state,"edges":order,"rev":stage.revision(i)}),
                    );
                }
            }
            stages.push(
                json!({"name":stage.name,"goal":stage.goal,"kind":stage.kind,"rev":stage.stamp(),
            "landed":landed,"done":landed > 0 && landed == stage.cards.len(),"cards":cards}),
            );
        }
        result["counts"] = json!(counts);
        if detail.is_none() {
            result["stages"] = json!(stages);
        }
        if !warnings.is_empty() {
            result["repair_error"] = json!(warnings.join(". "));
        }
        result
    }
}
