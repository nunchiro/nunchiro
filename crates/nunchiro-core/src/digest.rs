//! Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest. A card is only for what
//! cannot be undone, goes outside or changes what the user allowed; the rest is a line the core writes into one page the
//! user reads once a day. The core builds it from its own records (the task ledger, the schedules, the decision queue,
//! the Home room), so it works with no bot. The user alone moves a group between Card and Digest (`set`); an agent is
//! refused (`ledger/ops.rs`), so no agent can move a kind out of the user's sight.
use crate::ledger::Task;
use crate::queue::{Decision, OwnerAsk};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
pub(crate) mod faults;

/// Settings > General > What comes to you: each group's mode (`card` or `digest`); absent is `digest`.
pub const GROUPS_KEY: &str = "digest.groups";
/// When the Digest opens by itself: `first` (the first open of the day), `morning` (the first open after 08:00), `off`.
pub const SHOWS_KEY: &str = "digest.shows";
/// The groups a user may switch, in the order Settings lists them.
pub const GROUPS: [&str; 6] = [
    "merged",
    "reviews",
    "schedules",
    "notes",
    "stalls",
    "suggestions",
];
pub const SHOWS: [&str; 3] = ["first", "morning", "off"];

/// The group of an owner item that may be a digest line; `None` is always a card (outward, permissions, deletes,
/// spending, a rule change or a new schedule an agent proposes, suggestions, merges the rules ask about, a goal, a goal end).
pub fn group_of(o: &OwnerAsk) -> Option<&'static str> {
    match o {
        // Raised only after the core's one nudge (advance.rs `Act::Card`): the retry happened.
        OwnerAsk::Stall { .. } => Some("stalls"),
        // Raised only after one automatic retry (schedule `run_entry`).
        OwnerAsk::Schedule { change, .. } if change == "failed" => Some("schedules"),
        OwnerAsk::Tidy { .. } | OwnerAsk::Loop { .. } | OwnerAsk::Roadmap { .. } => Some("notes"),
        _ => None,
    }
}

/// Each group's mode from the stored setting: `digest` unless the user set `card`.
/// Suggestions always show as a card in Decisions; a stored `"digest"` from an earlier version is ignored.
pub fn modes(stored: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    GROUPS
        .iter()
        .map(|g| {
            let card = *g == "suggestions"
                || stored.and_then(|v| v.get(*g)).and_then(|v| v.as_str()) == Some("card");
            (g.to_string(), if card { "card" } else { "digest" }.into())
        })
        .collect()
}

/// Whether this owner item shows as a digest line (not a card) under these modes.
/// Receipt kinds (`Loop`, `Roadmap`, `Tidy`, `Stall`, failed `Schedule`) always stay out of the Decisions card list.
pub fn in_digest(d: &Decision, modes: &BTreeMap<String, String>) -> bool {
    d.owner.as_ref().is_some_and(|o| {
        crate::queue::receipt::is_receipt_ask(o)
            || group_of(o).is_some_and(|g| modes.get(g).map(String::as_str) != Some("card"))
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Counts {
    pub merged: usize,
    pub reviews: usize,
    pub passed: usize,
    pub schedules: usize,
    pub wrong: usize,
}

/// One line. `item` is the owner item it stands for (a press answers it as its card's yes or no); `wrong` puts it under
/// Went wrong; `place` is the project it is about (absent: Home).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "DigestLine"))]
pub struct Line {
    pub at: u64,
    pub group: String,
    pub text: String,
    /// The muted detail after the text ("review passed", the review's first words).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The owner item's kind (`stall`, `schedule`, `tidy`, `loop`, `loop_overdue`, `bot`, `role`), for the line's press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// A failed run's schedule, for its Pause.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrong: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Fault {
    pub place: faults::Place,
    pub count: u64,
}

/// The Home lead's last words to the user since the Digest's start: its morning brief, as a part of the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Brief {
    pub from: String,
    pub at: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Daily {
    pub since: u64,
    pub modes: BTreeMap<String, String>,
    pub shows: String,
    pub counts: Counts,
    pub lines: Vec<Line>,
    /// Owner items still shown as cards: the page's "N cards wait for you".
    pub cards: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
    /// Quiet Receipts recorded by core (`Loop`, `Roadmap`, `Tidy`, `Stall`, failed `Schedule`), with 24h Undo when reversible.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub receipts: Vec<crate::queue::receipt::ReceiptView>,
}

/// What the core read for the page, gathered under the registry lock (`Sessions::digest_inputs`).
#[derive(Default)]
pub(crate) struct Inputs {
    pub owner: Vec<Decision>,
    pub modes: BTreeMap<String, String>,
    pub shows: String,
    pub runs: Vec<(PathBuf, String, crate::schedule::Last)>,
    pub brief: Option<Brief>,
    pub retired_budget: Option<(u64, usize)>,
    pub machine_notices: Vec<crate::machines::meta::CleanupNotice>,
    pub faults: faults::Counts,
    pub receipts: Vec<crate::queue::receipt::ReceiptView>,
}

/// An owner item of a group in the Digest, as its line: what its card said, the detail the card showed, and what a
/// press acts on.
fn owner_line(d: &Decision, group: &str) -> Line {
    let mut line = Line {
        at: d.observed_at,
        group: group.into(),
        text: d.text.clone(),
        detail: None,
        place: None,
        task: None,
        item: Some(d.id.clone()),
        kind: None,
        entry: None,
        wrong: matches!(group, "stalls" | "schedules"),
        fault: None,
    };
    let (place, kind) = match d.owner.as_ref() {
        Some(OwnerAsk::Stall {
            place,
            task,
            seat,
            error,
            ..
        }) => {
            line.task = Some(task.clone());
            line.detail = Some(match error {
                Some(e) => format!("{seat}: {e}"),
                None => format!("{seat} was nudged once"),
            });
            (Some(place), "stall")
        }
        Some(OwnerAsk::Schedule {
            place, id, reason, ..
        }) => {
            line.entry = id.clone();
            line.detail = reason.clone();
            (Some(place), "schedule")
        }
        Some(OwnerAsk::Tidy { place, .. }) => (Some(place), "tidy"),
        Some(OwnerAsk::Roadmap { place, .. }) => (Some(place), "roadmap"),
        Some(OwnerAsk::Loop { change, .. }) if change == "overdue" => (None, "loop_overdue"),
        _ => (None, "loop"),
    };
    line.place = place.cloned();
    line.kind = Some(kind.into());
    line
}

/// A task's lines since `since`: a merge the user's rules allowed, its latest review, a Reviewer of the writer's own
/// family where the other agent has not been trusted in the folder.
fn task_lines(t: &Task, since: u64, counts: &mut Counts, lines: &mut Vec<Line>) {
    let line = |at, group: &str, text: String, detail: Option<String>| Line {
        at,
        group: group.into(),
        text,
        detail,
        place: Some(t.place.clone()),
        task: Some(t.id.clone()),
        item: None,
        kind: None,
        entry: None,
        wrong: false,
        fault: None,
    };
    if let Some(m) = t.merge.as_ref().filter(|m| m.at >= since)
        && let Some(into) = &m.into
    {
        counts.merged += 1;
        let done = t.closed.as_ref().is_some_and(|c| c.how == "merged");
        let what = if done {
            "Merged by your rules"
        } else {
            "Cleared to merge by your rules"
        };
        let passed = t
            .review
            .as_ref()
            .is_some_and(|r| r.pass)
            .then(|| "review passed".into());
        lines.push(line(
            m.at,
            "merged",
            format!("{what}: {} into {into}", t.title),
            passed,
        ));
    }
    if let Some(r) = t
        .review
        .as_ref()
        .filter(|r| r.at >= since && r.by != "user")
    {
        counts.reviews += 1;
        counts.passed += usize::from(r.pass);
        let text = if r.pass {
            format!("Reviewer passed {}", t.title)
        } else {
            format!("Reviewer sent {} back for changes", t.title)
        };
        let note = r
            .note
            .lines()
            .next()
            .map(|l| l.chars().take(80).collect::<String>());
        lines.push(line(r.at, "reviews", text, note.filter(|n| !n.is_empty())));
    }
    // Its Reviewer ran on the writer's own family: the other agent has not been trusted in the folder.
    if let Some((agent, at)) = t.advance.untrusted.as_ref().filter(|u| u.1 >= since) {
        let (text, detail) = crate::folder_trust::digest(&t.title, agent);
        lines.push(line(*at, "reviews", text, Some(detail)));
    }
    // ORCH-2 §2.5 (O2-10): A3 stall escalation and Held(Unknown) > 5 min write Digest lines, never owner cards.
    for ev in t.history.iter().filter(|h| h.at >= since) {
        match ev.kind.as_str() {
            "watch_digest" => {
                counts.wrong += 1;
                let mut l = line(
                    ev.at,
                    "stalls",
                    format!("Task {} needs attention: {}", t.id, t.title),
                    Some(ev.note.clone()),
                );
                l.wrong = true;
                lines.push(l);
            }
            "hold_digest" => {
                lines.push(line(
                    ev.at,
                    "notes",
                    format!("Delivery held on task {}: {}", t.id, t.title),
                    Some(ev.note.clone()),
                ));
            }
            _ => {}
        }
    }
}

fn filter_receipts(
    receipts: Vec<crate::queue::receipt::ReceiptView>,
    since: u64,
    counts: &mut Counts,
) -> Vec<crate::queue::receipt::ReceiptView> {
    let mut out: Vec<_> = receipts
        .into_iter()
        .filter(|r| r.at >= since || r.undoable)
        .collect();
    for r in &out {
        if r.wrong && r.at >= since {
            counts.wrong += 1;
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.at));
    out
}

fn machine_lines(
    notices: &[crate::machines::meta::CleanupNotice],
    since: u64,
    lines: &mut Vec<Line>,
) {
    for notice in notices {
        if notice.at_ms >= since && !notice.projects.is_empty() {
            let list = notice.projects.join(", ");
            lines.push(Line {
                at: notice.at_ms,
                group: "notes".into(),
                text: format!(
                    "Removed environment {}: default machine reset to This Mac for {}",
                    notice.machine, list
                ),
                detail: Some(
                    "Projects that defaulted to the removed environment now run on This Mac."
                        .into(),
                ),
                place: None,
                task: None,
                item: None,
                kind: None,
                entry: None,
                wrong: false,
                fault: None,
            });
        }
    }
}

fn fault_line((place, row): (faults::Place, faults::Count)) -> Line {
    Line {
        at: row.at,
        group: "faults".into(),
        text: format!("{} ({})", place.message(), row.count),
        detail: None,
        place: None,
        task: None,
        item: None,
        kind: None,
        entry: None,
        wrong: true,
        fault: Some(Fault {
            place,
            count: row.count,
        }),
    }
}

/// The page for what happened since `since` (unix ms). Pure, so it is tested with no core.
pub(crate) fn build(tasks: &[Task], i: Inputs, since: u64) -> Daily {
    let mut lines = vec![];
    let mut counts = Counts::default();
    let on = |g: &str| i.modes.get(g).map(String::as_str) != Some("card");
    for t in tasks {
        task_lines(t, since, &mut counts, &mut lines);
    }
    for (place, label, last) in i.runs.into_iter().filter(|r| r.2.at >= since) {
        use crate::schedule::Outcome;
        if matches!(last.result, Some(Outcome::Finished | Outcome::NeedsYou)) {
            counts.schedules += 1;
            lines.push(Line {
                at: last.at,
                group: "schedules".into(),
                text: format!("Schedule ran: {label}"),
                detail: None,
                place: Some(place),
                task: None,
                item: None,
                kind: None,
                entry: None,
                wrong: false,
                fault: None,
            });
        }
    }
    for d in &i.owner {
        let Some(owner) = d.owner.as_ref() else {
            continue;
        };
        let Some(group) = group_of(owner) else {
            continue;
        };
        // Receipt-kind legacy pre-upgrade owner items stay out of Decisions and always show in Digest regardless of mode.
        if !crate::queue::receipt::is_receipt_ask(owner) && !on(group) {
            continue;
        }
        let line = owner_line(d, group);
        counts.wrong += usize::from(line.wrong);
        lines.push(line);
    }
    if let Some((at, count)) = i.retired_budget
        && count > 0
        && at >= since
    {
        let text = if count == 1 {
            "Retired 1 budget cap card from before the upgrade".into()
        } else {
            format!("Retired {count} budget cap cards from before the upgrade")
        };
        lines.push(Line {
            at,
            group: "notes".into(),
            text,
            detail: Some("Run and daily spending caps were removed.".into()),
            place: None,
            task: None,
            item: None,
            kind: None,
            entry: None,
            wrong: false,
            fault: None,
        });
    }
    machine_lines(&i.machine_notices, since, &mut lines);
    // A background request's day boundary is not an acknowledgement.
    counts.wrong += i.faults.len();
    lines.extend(i.faults.into_iter().map(fault_line));
    let receipts = filter_receipts(i.receipts, since, &mut counts);
    // An owner item of a group set to Card is a card, not a line (above). A line with no item stays in every mode:
    // under Card the window shows it in Decisions until it is read (`DecisionsWidget`).
    lines.sort_by_key(|l| l.at);
    let cards = i.owner.iter().filter(|d| !in_digest(d, &i.modes)).count();
    Daily {
        since,
        modes: i.modes,
        shows: i.shows,
        counts,
        lines,
        cards,
        brief: i.brief.filter(|b| b.at >= since),
        receipts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(id: &str, text: &str, owner: serde_json::Value) -> Decision {
        serde_json::from_value(json!({
            "id": id, "session_id": "s", "scope": "owner", "kind": "owner", "text": text, "choices": [],
            "sources": ["owner"], "observed_at": 50, "actionable": true, "reconciled": false,
            "hook_event_id": null, "owner": owner,
        }))
        .unwrap()
    }
    fn inputs(owner: Vec<Decision>, modes: BTreeMap<String, String>) -> Inputs {
        Inputs {
            owner,
            modes,
            shows: "first".into(),
            ..Inputs::default()
        }
    }
    fn bot() -> Decision {
        item(
            "i-bot",
            "make the bot Notes: release notes came back 3 times",
            json!({"type":"bot","name":"Notes","job":"j","why":"w","from":"Dalsu","place":"/p"}),
        )
    }
    fn session_close() -> Decision {
        item(
            "i-close",
            "Close x · p: done",
            json!({"type":"session_close","from":"","target":"t","label":"x","place":"/p","why":"done"}),
        )
    }

    /// The page is the core's own: tasks and owner items make it, with no bot and no brief.
    #[test]
    fn the_digest_is_built_with_no_bot() {
        let task: Task = serde_json::from_value(json!({
            "id": "t1", "place": "/p", "title": "Keyboard map", "created": 1, "updated": 60,
            "merge": {"revision": "r", "at": 40, "into": "settings-search"},
            "closed": {"at": 41, "how": "merged"},
            "review": {"revision": "r", "pass": true, "by": "s9", "name": "Reviewer", "at": 30},
        }))
        .unwrap();
        let old: Task = serde_json::from_value(json!({
            "id": "t2", "place": "/p", "title": "Old", "created": 1, "updated": 2,
            "review": {"revision": "r", "pass": false, "by": "s9", "name": "Reviewer", "at": 5},
        }))
        .unwrap();
        let d = build(&[task, old], inputs(vec![], modes(None)), 10);
        assert_eq!(
            d.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
            [
                "Reviewer passed Keyboard map",
                "Merged by your rules: Keyboard map into settings-search"
            ]
        );
        assert_eq!(
            (d.counts.merged, d.counts.reviews, d.counts.passed),
            (1, 1, 1)
        );
        assert_eq!(d.lines[1].detail.as_deref(), Some("review passed"));
        assert!(d.brief.is_none());
        assert_eq!(d.shows, "first");
    }

    /// Suggestions and kinds that cannot be undone or go outside are always cards, even with a stored
    /// `"suggestions": "digest"`; merged and reviews keep their stored modes.
    #[test]
    fn suggestions_always_show_as_cards_even_when_stored_digest() {
        let legacy = modes(Some(&json!({"suggestions": "digest", "merged": "card"})));
        assert_eq!(legacy.get("suggestions").map(String::as_str), Some("card"));
        assert_eq!(legacy.get("merged").map(String::as_str), Some("card"));
        assert_eq!(legacy.get("reviews").map(String::as_str), Some("digest"));
        let raw_digest = BTreeMap::from([("suggestions".into(), "digest".into())]);
        assert!(!in_digest(&bot(), &legacy) && !in_digest(&bot(), &raw_digest));
        let d = build(&[], inputs(vec![bot(), session_close()], raw_digest), 0);
        assert!(d.lines.is_empty());
        assert_eq!(d.cards, 2);
        // A new schedule an agent proposes is always a card; only a failed run is a line (under Went wrong).
        let add = item(
            "i-add",
            "add",
            json!({"type":"schedule","change":"add","run":{"kind":"claude","project":"/p","label":"x"},
                   "when":{"at":"09:00","daily":true},"place":"/p","line":"x"}),
        );
        let failed = item(
            "i-failed",
            "run the schedule again",
            json!({"type":"schedule","change":"failed","id":"e1","run":{"kind":"claude","project":"/p","label":"x"},
                   "when":{"at":"09:00","daily":true},"place":"/p","line":"x","reason":"no"}),
        );
        assert!(!in_digest(&add, &modes(None)));
        let d = build(&[], inputs(vec![add, failed], modes(None)), 0);
        assert_eq!((d.cards, d.lines.len(), d.counts.wrong), (1, 1, 1));
        assert!(d.lines[0].wrong);
    }

    /// A line keeps what its card showed: a failed run's reason and its schedule (for Pause).
    #[test]
    fn a_line_keeps_what_its_card_said() {
        let failed = item(
            "i-failed",
            "run the schedule again",
            json!({"type":"schedule","change":"failed","id":"e1","run":{"kind":"claude","project":"/p","label":"x"},
                   "when":{"at":"09:00","daily":true},"place":"/p","line":"x","reason":"no such teammate"}),
        );
        let l = owner_line(&failed, "schedules");
        assert_eq!(
            (l.entry.as_deref(), l.detail.as_deref(), l.wrong),
            (Some("e1"), Some("no such teammate"), true)
        );
    }
}
