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
/// spending, a rule change or a new schedule an agent proposes, merges the rules ask about, a goal, a goal end).
pub fn group_of(o: &OwnerAsk) -> Option<&'static str> {
    match o {
        // Raised only after the core's one nudge (advance.rs `Act::Card`): the retry happened.
        OwnerAsk::Stall { .. } => Some("stalls"),
        // Raised only after one automatic retry (schedule `run_entry`).
        OwnerAsk::Schedule { change, .. } if change == "failed" => Some("schedules"),
        OwnerAsk::Tidy { .. } | OwnerAsk::Loop { .. } => Some("notes"),
        OwnerAsk::Bot { .. } | OwnerAsk::Role { .. } => Some("suggestions"),
        _ => None,
    }
}

/// Each group's mode from the stored setting: `digest` unless the user set `card`.
pub fn modes(stored: Option<&serde_json::Value>) -> BTreeMap<String, String> {
    GROUPS
        .iter()
        .map(|g| {
            let card = stored.and_then(|v| v.get(*g)).and_then(|v| v.as_str()) == Some("card");
            (g.to_string(), if card { "card" } else { "digest" }.into())
        })
        .collect()
}

/// Whether this owner item shows as a digest line (not a card) under these modes.
pub fn in_digest(d: &Decision, modes: &BTreeMap<String, String>) -> bool {
    d.owner
        .as_ref()
        .and_then(group_of)
        .is_some_and(|g| modes.get(g).map(String::as_str) != Some("card"))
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The owner item's kind (`stall`, `schedule`, `tidy`, `loop`, `bot`, `role`), for the line's press.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrong: bool,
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
}

/// What the core read for the page, gathered under the registry lock (`Sessions::digest_inputs`).
pub(crate) struct Inputs {
    pub owner: Vec<Decision>,
    pub modes: BTreeMap<String, String>,
    pub shows: String,
    pub runs: Vec<(PathBuf, String, crate::schedule::Last)>,
    pub brief: Option<Brief>,
}

/// The page for what happened since `since` (unix ms). Pure, so it is tested with no core.
pub(crate) fn build(tasks: &[Task], i: Inputs, since: u64) -> Daily {
    let mut lines = vec![];
    let mut counts = Counts::default();
    let on = |g: &str| i.modes.get(g).map(String::as_str) != Some("card");
    for t in tasks {
        let line = |at, group: &str, text: String| Line {
            at,
            group: group.into(),
            text,
            place: Some(t.place.clone()),
            task: Some(t.id.clone()),
            item: None,
            kind: None,
            wrong: false,
        };
        if let Some(m) = t.merge.as_ref().filter(|m| m.at >= since)
            && let Some(into) = &m.into
        {
            counts.merged += 1;
            let done = t.closed.as_ref().is_some_and(|c| c.how == "merged");
            let what = if done { "Merged by your rules" } else { "Cleared to merge by your rules" };
            lines.push(line(m.at, "merged", format!("{what}: {} into {into}", t.title)));
        }
        if let Some(r) = t.review.as_ref().filter(|r| r.at >= since && r.by != "user") {
            counts.reviews += 1;
            counts.passed += usize::from(r.pass);
            let text = if r.pass {
                format!("Reviewer passed {}", t.title)
            } else {
                format!("Reviewer sent {} back for changes", t.title)
            };
            lines.push(line(r.at, "reviews", text));
        }
    }
    for (place, label, last) in i.runs.into_iter().filter(|r| r.2.at >= since) {
        use crate::schedule::Outcome;
        if matches!(last.result, Some(Outcome::Finished | Outcome::NeedsYou)) {
            counts.schedules += 1;
            lines.push(Line {
                at: last.at,
                group: "schedules".into(),
                text: format!("Schedule ran: {label}"),
                place: Some(place),
                task: None,
                item: None,
                kind: None,
                wrong: false,
            });
        }
    }
    for d in &i.owner {
        let Some(group) = d.owner.as_ref().and_then(group_of).filter(|g| on(g)) else {
            continue;
        };
        let (place, task, kind) = match d.owner.as_ref() {
            Some(OwnerAsk::Stall { place, task, .. }) => (Some(place.clone()), Some(task.clone()), "stall"),
            Some(OwnerAsk::Schedule { place, .. }) => (Some(place.clone()), None, "schedule"),
            Some(OwnerAsk::Tidy { place, .. }) => (Some(place.clone()), None, "tidy"),
            Some(OwnerAsk::Bot { place, .. }) => (Some(place.clone()), None, "bot"),
            Some(OwnerAsk::Role { place, .. }) => (Some(place.clone()), None, "role"),
            _ => (None, None, "loop"),
        };
        let wrong = matches!(group, "stalls" | "schedules");
        counts.wrong += usize::from(wrong);
        lines.push(Line {
            at: d.observed_at,
            group: group.into(),
            text: d.text.clone(),
            place,
            task,
            item: Some(d.id.clone()),
            kind: Some(kind.into()),
            wrong,
        });
    }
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
    }
}
