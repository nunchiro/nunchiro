//! Capture the road and live tasks together. Resolve older cards without holding locks.
use super::{Card, GATE, Road, encode, file, idea_key, key, load, read, save, storage, store};
use crate::ledger::{Closed, Ledger, LedgerLock, Task, archive};
use crate::machines::roads::{PeerCard, PeerEdge, PeerStage, hash};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(in crate::ledger) struct View {
    road: Road,
    tasks: BTreeMap<String, Task>,
    detail: Option<(usize, usize)>,
    warnings: Vec<String>,
    stream: Option<std::io::Result<archive::Stream>>,
    created: Option<String>,
    task: Option<String>,
}

fn idea_convert_target<'a>(words: &'a [&'a str]) -> Option<&'a str> {
    match words {
        ["idea", "convert", id] | ["--expect", _, "idea", "convert", id] => Some(id),
        _ => None,
    }
}

struct ConvertCtx<'a> {
    place: &'a Path,
    path: &'a Path,
    lead: Option<&'a str>,
    checkout_base: Option<String>,
}

fn convert_idea(
    lock: &mut LedgerLock<'_>,
    ctx: ConvertCtx<'_>,
    old: Option<&[u8]>,
    road: &mut Road,
    words: &[&str],
    idea_id: &str,
) -> Result<(String, String, bool), String> {
    if !idea_key(idea_id) {
        return Err("only an idea can be converted to a task".into());
    }
    let stored = lock.read()?;
    let req_id = super::convert::idea_request_id(idea_id);
    if road.find(idea_id).is_err() {
        for t in stored.tasks.iter().rev().filter(|t| {
            t.place == ctx.place && t.closed.is_none() && t.request_id.as_deref() == Some(&req_id)
        }) {
            if let Ok((s, i)) = road.find(&key(t)) {
                // A lost reply can be replayed only for the idea this caller saw.
                let card = &road.stages[s].cards[i];
                if let ["--expect", rev, ..] = words
                    && card.extra.get("converted_rev").and_then(Value::as_str) != Some(*rev)
                {
                    break;
                }
                return Ok((key(t), t.id.clone(), false));
            }
        }
    }
    road.expected(words)?;
    let (s, i) = road.find(idea_id)?;
    let title = road.stages[s].cards[i].title.clone();
    let note = road.stages[s].cards[i].note.clone();
    let now = crate::queue::now_ms();
    let existing = stored.tasks.iter().rev().find(|t| {
        t.place == ctx.place && t.closed.is_none() && t.request_id.as_deref() == Some(&req_id)
    });
    let placeholder = existing
        .map(key)
        .unwrap_or_else(|| format!("t{}@{now}", stored.next));
    let mut preview = road.clone();
    preview.replace_idea(idea_id, &placeholder)?;
    let tasks: Vec<&Task> = stored
        .tasks
        .iter()
        .filter(|t| t.place == ctx.place)
        .collect();
    preview.cycle_through(&placeholder, &tasks)?;
    encode(&preview)?;
    store::private_dir(ctx.path.parent().unwrap())?;
    if load(ctx.path)?.as_ref().map(|(b, _)| b.as_slice()) != old {
        return Err("road changed, read it again".into());
    }
    let (task, created_now) = lock.make_from_idea(
        ctx.place,
        ctx.lead,
        idea_id,
        &title,
        note.as_deref(),
        ctx.checkout_base,
        now,
    )?;
    let task_key = key(&task);
    road.replace_idea(idea_id, &task_key)?;
    if let Err(err) = save(ctx.path, old, road) {
        if created_now && read(ctx.path).ok().flatten().as_deref() == old {
            let _ = lock.rollback_idea_task(&task.id, idea_id);
        }
        return Err(err);
    }
    if let Err(e) = super::transfer::clear_notice(ctx.path) {
        eprintln!("road notice: {e}");
    }
    Ok((task_key, task.id, true))
}

#[cfg(test)]
pub(in crate::ledger) fn operate(
    home: &Path,
    place: &Path,
    named: &Path,
    words: &[&str],
) -> Result<View, String> {
    operate_with_lead(home, place, named, None, words)
}

pub(in crate::ledger) fn operate_with_lead(
    home: &Path,
    place: &Path,
    named: &Path,
    lead: Option<&str>,
    words: &[&str],
) -> Result<View, String> {
    let ledger = Ledger::open(home);
    let checkout_base = idea_convert_target(words).and_then(|_| ledger.checkout_base(place));
    let gate = GATE.lock().map_err(|_| "road unavailable")?;
    let path = file(home, place);
    let mut warnings: Vec<_> = gate.get(&path).cloned().into_iter().collect();
    let mut clean = false;
    let out = ledger.hold_locked(|lock| {
        if super::road_project(home, named)? != place {
            return Err("project changed, read the road again".into());
        }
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
        let (mut detail, mut created, mut task, mut notify) = (None, None, None, false);
        if let Some(idea_id) = idea_convert_target(words) {
            let ctx = ConvertCtx {
                place,
                path: &path,
                lead,
                checkout_base,
            };
            let (id, tid, made) =
                convert_idea(lock, ctx, old.as_deref(), &mut road, words, idea_id)?;
            (created, task, notify) = (Some(id), Some(tid), made);
        } else {
            let tasks = live(lock, place)?;
            match words {
                ["show"] => {}
                ["show", id] => detail = Some(road.find(id)?),
                ["show", _, ..] => return Err("use task road show [ID]".into()),
                _ => {
                    created = road.edit(words, &tasks.values().collect::<Vec<_>>())?;
                    save(&path, old.as_deref(), &road)?;
                    if let Err(e) = super::transfer::clear_notice(&path) {
                        eprintln!("road notice: {e}");
                    }
                    notify = true;
                }
            }
        }
        let tasks = live(lock, place)?;
        warnings.extend(super::locate_error(home, place, clean));
        let stream = older(home, &road, &tasks);
        Ok((
            View {
                road,
                tasks,
                detail,
                warnings: std::mem::take(&mut warnings),
                stream,
                created,
                task,
            },
            notify,
        ))
    });
    drop(gate);
    match out {
        Ok((view, notify)) => {
            if notify {
                crate::events::tasks(place);
            }
            Ok(view)
        }
        Err(e) => {
            warnings.extend(super::locate_error(home, place, clean));
            warnings.push(e);
            Err(warnings.join(". "))
        }
    }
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

fn load_history(
    stream: Option<std::io::Result<archive::Stream>>,
    road: &Road,
    live: &BTreeMap<String, Task>,
    warnings: &mut Vec<String>,
) -> std::collections::HashMap<String, archive::ResultRow> {
    stream
        .and_then(|file| {
            let wanted: BTreeSet<_> = road
                .cards()
                .filter(|c| c.id.starts_with('t') && !live.contains_key(&c.id))
                .map(|c| c.id.as_str())
                .collect();
            match file.and_then(|s| archive::lookup(s, &wanted)) {
                Ok((rows, bad)) => {
                    if bad > 0 {
                        let lines = if bad == 1 { "line" } else { "lines" };
                        warnings.push(format!("Task archive: {bad} {lines} cannot be read"));
                    }
                    Some(rows)
                }
                Err(e) => {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        warnings.push(format!("Task archive: {e}"));
                    }
                    None
                }
            }
        })
        .unwrap_or_default()
}

/// What another Mac may draw of this plan; none: no stages here. Every field that crosses is named here. Reads only: a
/// repair, and the warning that goes with it, belong to the owner's own read.
pub(crate) fn share(home: &Path, place: &Path) -> Result<Vec<PeerStage>, String> {
    let gate = GATE.lock().map_err(|_| "road unavailable")?;
    if super::road_project(home, place)? != place {
        return Ok(vec![]); // a worktree: the road is its project's
    }
    let (road, live, stream) = Ledger::open(home).hold_locked(|lock| {
        // Something of this plan is kept, so no active file means that it was lost.
        let (_, road) =
            load(&file(home, place))?.ok_or("road missing, retry for automatic recovery")?;
        let live = live(lock, place)?;
        let stream = older(home, &road, &live);
        Ok((road, live, stream))
    })?;
    drop(gate);
    let mut failed = vec![];
    let history = load_history(stream, &road, &live, &mut failed);
    let lost = |c: &Card| {
        c.id.starts_with('t') && !live.contains_key(&c.id) && !history.contains_key(&c.id)
    };
    if let Some(e) = failed.pop()
        && road.cards().any(lost)
    {
        return Err(e); // that card would say "unknown"
    }
    let tasks: Vec<_> = live.values().collect();
    let here = |id: &str| road.cards().any(|c| c.id == id);
    let card = |c: &Card| {
        let t = live.get(&c.id);
        let old = history.get(&c.id);
        let close = t.map_or_else(
            || old.and_then(|r| r.closed.as_ref()),
            |t| t.closed.as_ref(),
        );
        let title = t.map(|t| &t.title).or(old.map(|r| &r.title));
        PeerCard {
            id: hash(&c.id),
            title: title.unwrap_or(&c.title).clone(),
            state: standing(c, t, close).into(),
            not_now: c.not_now.is_some(),
            parent: linked_card(c, t, &tasks)["parent"]
                .as_str()
                .filter(|p| here(p))
                .map(hash),
            edges: edges(c, t, &tasks)
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(id, _)| here(id))
                .map(|(id, e)| {
                    let edge = PeerEdge {
                        needs: e["needs"] == true,
                        after: e["after"] == true,
                    };
                    (hash(id), edge)
                })
                .collect(),
        }
    };
    let stages = road.stages.iter().map(|s| PeerStage {
        name: s.name.clone(),
        kind: s.kind.clone(),
        cards: s.cards.iter().map(card).collect(),
    });
    Ok(stages.collect())
}

fn live(lock: &LedgerLock<'_>, place: &Path) -> Result<BTreeMap<String, Task>, String> {
    let tasks = lock.read()?.tasks.into_iter();
    Ok(tasks
        .filter(|t| t.place == place)
        .map(|t| (key(&t), t))
        .collect())
}

/// The archive, when a card names a task that left the ledger.
fn older(
    home: &Path,
    road: &Road,
    live: &BTreeMap<String, Task>,
) -> Option<std::io::Result<archive::Stream>> {
    road.cards()
        .any(|c| c.id.starts_with('t') && !live.contains_key(&c.id))
        .then(|| archive::snapshot(home))
}

fn standing<'a>(card: &Card, live: Option<&Task>, close: Option<&'a Closed>) -> &'a str {
    match close {
        Some(close) => match close.how.as_str() {
            "done" | "merged" if close.open_work => "outstanding",
            k @ ("done" | "merged" | "dropped" | "removed") => k,
            _ => "unknown",
        },
        None if card.id.starts_with('i') => "idea",
        None if live.is_some() => "open",
        None => "unknown",
    }
}

impl View {
    pub(in crate::ledger) fn show(self) -> Value {
        let Self {
            road,
            tasks: live,
            detail,
            mut warnings,
            stream,
            created,
            task,
        } = self;
        let history = load_history(stream, &road, &live, &mut warnings);
        let tasks: Vec<_> = live.values().collect();
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut stages = vec![];
        let mut result = json!({"conflict":road.order(&tasks).err()});
        if let Some(id) = created {
            result["id"] = json!(id);
        }
        if let Some(task_id) = task {
            result["task"] = json!(task_id);
        }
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
                let close = source.and_then(|(_, close)| close.as_ref());
                let state = standing(c, t, close);
                if let Some(close) = close
                    && state != "unknown"
                {
                    card["end"] = json!(state);
                    card["ended_at"] = json!(close.at);
                }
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
            "order_rev":stage.order_stamp(),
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
