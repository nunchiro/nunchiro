//! What a change of a record was: its fields before and after, how long its row stays, and the key steps that it shows. It
//! is read from the content, in one place, so no writer can forget to say it and none can say it wrongly.
use crate::{facts::Fact, state::Record};
use serde_json::{Map, Value, json};

/// A longer value stands in the history as its length only. Whole words have a table of their own.
const LONG: usize = 400;
/// What the app notes about a worker while it works. Every other field, also a new one, makes a new step.
const NOISE: [&str; 4] = ["briefed", "brief_delivery", "briefed_by", "keep_open"];

#[derive(Debug, PartialEq)]
pub(crate) struct Step {
    pub was: Option<String>,
    pub now: Option<String>,
    /// For good, or it may go by the limits. None: nobody has decided it for this kind, so it is kept.
    pub stays: Option<bool>,
}
type Fields = Map<String, Value>;
fn fields(r: Option<&Record>) -> Fields {
    match r.map(|r| serde_json::from_str(&r.body)) {
        Some(Ok(Value::Object(all))) => all,
        Some(Ok(value)) => Map::from_iter([("value".to_string(), value)]),
        _ => Map::new(),
    }
}

/// The row of one change, and the steps that are no record of their own.
pub(crate) fn of(kind: &str, old: Option<&Record>, new: Option<&Record>) -> (Step, Vec<Fact>) {
    let (a, b) = (fields(old), fields(new));
    let differ = |name: &str| a.get(name) != b.get(name);
    let short = |all: &Fields| {
        let all = all.iter().filter(|(name, _)| differ(name));
        let all = all.map(|(name, v)| {
            let bytes = v.to_string().len();
            let long = bytes > LONG;
            (
                name.clone(),
                if long {
                    json!({"bytes": bytes})
                } else {
                    v.clone()
                },
            )
        });
        Value::Object(all.collect()).to_string()
    };
    let steps = if kind == "task" {
        steps(&a, &b)
    } else {
        vec![]
    };
    let whole = old.is_none() || new.is_none();
    let any = |names: &[&str]| names.iter().any(|name| differ(name));
    let stays = match kind {
        // Made, given to a worker, review result, merge or its refusal, close or its undo, proof, and who leads it.
        "task" => {
            let verdict = differ("review") && b.get("review").is_some_and(Value::is_object);
            let gone = workers(&a) != workers(&b);
            let key = [
                "closed",
                "merge",
                "granted",
                "granted_into",
                "lead",
                "receipt",
            ];
            Some(whole || verdict || gone || !steps.is_empty() || any(&key))
        }
        "old_task" => Some(true),
        "card" => Some(whole),
        // The user solved a decision. That the app forgets the mark later is no step.
        "resolved" => Some(new.is_some()),
        "place" => Some(any(&[
            "coordinator",
            "coordinator_gone",
            "handed",
            "direction",
        ])),
        "board" | "deleted" | "done_at" | "held" | "hosted" | "item_meta" | "ledger"
        | "package" | "road" | "road_previous" | "seen" | "take" => Some(false),
        _ => None,
    };
    let step = Step {
        was: old.map(|_| short(&a)),
        now: new.map(|_| short(&b)),
        stays,
    };
    (step, steps)
}
fn list<'a>(task: &'a Fields, name: &str) -> impl Iterator<Item = &'a Value> {
    let all = task.get(name).and_then(Value::as_array);
    all.into_iter().flatten()
}
fn workers(task: &Fields) -> Vec<Value> {
    let known = |seat: &Value| {
        let mut seat = seat.clone();
        if let Some(seat) = seat.as_object_mut() {
            seat.retain(|name, _| !NOISE.contains(&name.as_str()));
        }
        seat
    };
    list(task, "seats").map(known).collect()
}
fn steps(a: &Fields, b: &Fields) -> Vec<Fact> {
    let (Some(id), Some(created)) = (
        b.get("id").and_then(Value::as_str),
        b.get("created").and_then(Value::as_u64),
    ) else {
        return vec![];
    };
    let event = |kind: &str, v: &Value| {
        let key = format!("{id}@{created}");
        Fact::Event(kind.into(), key, v.to_string())
    };
    let before = workers(a);
    let now = workers(b).into_iter().filter(|seat| !before.contains(seat));
    let mut all: Vec<Fact> = now.map(|seat| event("worker", &seat)).collect();
    if let Some(review) = b.get("review").filter(|r| r.is_object())
        && a.get("review") != Some(review)
    {
        all.push(event("review", review));
    }
    // The real merge, as GitHub tells it. Later looks at the same pull request say nothing new.
    let merged = |l: &Value| {
        l["merged"]
            .is_object()
            .then(|| (l["repo"].clone(), l["number"].clone()))
    };
    let before: Vec<_> = list(a, "links").filter_map(merged).collect();
    for link in list(b, "links") {
        if merged(link).is_some_and(|pr| !before.contains(&pr)) {
            all.push(event("merge", link));
        }
    }
    all
}
