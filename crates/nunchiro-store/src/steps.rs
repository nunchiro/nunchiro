//! What a change of a record was: its fields before and after, how long its row stays, and the key steps that it shows. It
//! is read from the content, in one place, so no writer can forget to say it and none can say it wrongly.
use crate::{
    facts::{Fact, Mask, Words, clean},
    start::{self, USER, items, text},
    state::{Record, State},
};
use serde_json::{Map, Value, json};

/// A longer value stands in the history as its length only. Whole words have a table of their own.
const LONG: usize = 400;
/// What the app notes about a worker while it works. Every other field, also a new one, makes a new step.
const NOISE: [&str; 6] = [
    "briefed",
    "brief_delivery",
    "briefed_by",
    "keep_open",
    "kind",
    "verdict",
];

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

/// Who made a save, and when.
pub(crate) struct By<'a> {
    pub who: &'a str,
    pub at: i64,
    pub undo: bool,
    pub mask: Mask,
}
/// The `why` of a save that brings back what stood there before.
pub const UNDO: &str = "undo";
/// The row of one change, and the words and steps that are no record of their own. `now`: the state after the save.
pub(crate) fn of(
    (kind, key): (&str, &str),
    old: Option<&Record>,
    new: Option<&Record>,
    now: &State,
    by: &By,
) -> Result<(Step, Vec<Fact>), String> {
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
                    let mut v = v.clone();
                    clean(&mut v, by.mask);
                    v
                },
            )
        });
        Value::Object(all.collect()).to_string()
    };
    let ((old_words, old_briefs), (words, briefs)) = match kind {
        // Each text was said before, perhaps by somebody else.
        _ if by.undo => Default::default(),
        "package" => {
            let task = incarnation(now, key);
            (package(&task, &a, by), package(&task, &b, by))
        }
        "road" => (plan(key, &a, by), plan(key, &b, by)),
        "card" => (card(key, &a, by), card(key, &b, by)),
        _ => Default::default(),
    };
    let texts = |all: &[(String, Words)]| all.iter().map(|(_, w)| w.clone()).collect::<Vec<_>>();
    let told = texts(&old_words) != texts(&words) || old_briefs != briefs;
    let mut steps = if kind == "task" {
        steps(&a, &b)
    } else {
        vec![]
    };
    // A stage has only a name. Under a new name it is the one that is gone, so its goal is no new one.
    let has = |all: &[(String, Words)], of: &str| all.iter().any(|(name, _)| name == of);
    let known = |of: &str, w: &Words| {
        let new = !has(&old_words, of);
        let mut same = old_words.iter().filter(|(_, old)| old == w);
        same.any(|(name, _)| name == of || new && !has(&words, name))
    };
    for (_, w) in words.iter().filter(|(of, w)| !known(of, w)).cloned() {
        // A text without a time of its own was written now.
        let at = if w.at == 0 { by.at } else { w.at };
        if !w.text.is_empty() {
            steps.push(Fact::words(start::named(Words { at, ..w }))?);
        }
    }
    steps.extend(briefs.into_iter().filter(|b| !old_briefs.contains(b)));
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
        "card" => {
            let done = |all: &Fields| all.get("column").is_some_and(|c| c == "done");
            Some(whole || told || done(&a) != done(&b))
        }
        "package" | "road" => Some(told),
        // The user solved a decision. That the app forgets the mark later is no step.
        "resolved" => Some(new.is_some()),
        "place" => Some(any(&[
            "coordinator",
            "coordinator_gone",
            "handed",
            "direction",
        ])),
        "board" | "deleted" | "done_at" | "held" | "hosted" | "item_meta" | "ledger"
        | "road_previous" | "seen" | "take" => Some(false),
        _ => None,
    };
    let step = Step {
        was: old.map(|_| short(&a)),
        now: new.map(|_| short(&b)),
        stays,
    };
    Ok((step, steps))
}
/// The key of the words of a task. A package names only the id, which a later task can get again.
fn incarnation(now: &State, id: &str) -> String {
    let task = now.get("task", id);
    let old = || {
        let all = now.list("old_task").into_iter().rev();
        let mut all = all.filter(|(key, _)| key.rsplit_once('@').is_some_and(|(of, _)| of == id));
        all.next().map(|(key, _)| key.to_string())
    };
    let created = fields(task).get("created").and_then(Value::as_u64);
    let key = created.map(|created| format!("{id}@{created}"));
    key.or_else(old).unwrap_or_else(|| id.into())
}
/// The words, each with what it stands at in its record, and the briefs.
type Said = (Vec<(String, Words)>, Vec<Fact>);
/// The words of the user, and the briefs that workers got. The old and the new package are read by the same writer, so a
/// difference is a difference of the text.
fn package(task: &str, all: &Fields, by: &By) -> Said {
    let all = Value::Object(all.clone());
    let mut words = start::package(task, &all);
    if by.who == USER {
        let own = |part: &str, v: &Value| start::own(task, part, v);
        words.retain(|w| w.part != "background");
        words.push(own("background", &all["background"]));
        words.extend(items(all.get("see")).map(|see| own("see", see)));
    }
    let brief = |b: &Value| Fact::Event("brief".into(), task.into(), b.to_string());
    let words = words.into_iter().map(|w| (String::new(), w)).collect();
    (words, items(all.get("briefs")).map(brief).collect())
}
fn plan(project: &str, all: &Fields, by: &By) -> Said {
    let mut words = start::plan(project, &Value::Object(all.clone()));
    let agent = !matches!(by.who, USER | "core" | "unknown");
    words.retain(|_| !agent);
    for (_, w) in &mut words {
        w.heard = by.who == USER;
    }
    (words, vec![])
}
/// A card of the Board alone says nobody's name, so only a save of the user tells whose words they are.
fn card(id: &str, all: &Fields, by: &By) -> Said {
    let all = Value::Object(all.clone());
    let own = |part: &str| Words {
        kind: "card".into(),
        text: text(&all, part).into(),
        ..start::own(id, part, &Value::Null)
    };
    let user = by.who == USER;
    (
        ["title", "note"]
            .map(|part| (String::new(), own(part)))
            .into_iter()
            .filter(|_| user)
            .collect(),
        vec![],
    )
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
    all
}
