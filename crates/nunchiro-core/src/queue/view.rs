//! One projection of every waiting ask: each owner item (`OwnerAsk`, 25 kinds) and each session prompt becomes one
//! closed `AskView`, built for one device. A surface (the window, the CLI, later the phone) renders `AskView` and never
//! switches on a kind string; `kind` stays for metrics only. A projection, not a rewrite: the owner kinds keep their
//! stored form and their apply logic. A new `OwnerAsk` kind does not compile until `owner_shape` gives it a shape.
use super::*;

/// Who the projection is for. The filter runs here, before any byte leaves the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device {
    /// The owner's Mac (the window, the local CLI); `false` is a paired browser or phone.
    pub mac: bool,
    /// The device may act outward (a Step's evidence, a Confirm's yes). A paired device has no such scope today.
    pub outbox: bool,
}
impl Device {
    pub const MAC: Device = Device {
        mac: true,
        outbox: true,
    };
    pub const PAIRED: Device = Device {
        mac: false,
        outbox: false,
    };
}

/// How an ask is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// A question in the conversation: option chips and the owner's own words.
    Reply,
    /// One exact act the owner says yes or no to.
    Confirm,
    /// The owner's own hand acts (a sign-in, a link); the core does nothing.
    Handoff,
    /// Done already, or a row state: shown, maybe undone.
    Receipt,
    /// A newer core's shape: rendered read-only, cancel only.
    #[serde(other)]
    Unknown,
}

/// The gesture a yes needs, from the phone tier (`phone_tier`); a newer core's tier reads as `MacOnly`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Tap,
    Hold,
    StepUp,
    #[serde(other)]
    MacOnly,
}

/// What a surface may offer. An unknown action renders as nothing; the core refuses one sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Yes,
    No,
    /// Option `index`, labelled as the ask showed it.
    Choose {
        index: u8,
        label: String,
    },
    /// The owner's own words (`Answer::ChooseWith`), sent with `index` when the ask names the row that takes them.
    Words {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        index: Option<u8>,
    },
    Undo,
    Done,
    /// The Mac window only: retire the permit, give the owner the real page.
    TakeControl,
    /// A phone only: retire the permit, raise a Mac Handoff.
    HandleOnMac,
    OpenLink,
    #[serde(other)]
    Unknown,
}

/// One checkbox of a Checks block; the answer returns the checked ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Check {
    pub id: String,
    pub label: String,
    pub checked: bool,
}

/// The closed set of body blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Lines {
        lines: Vec<crate::outbox::Line>,
    },
    Text {
        text: String,
    },
    Diff {
        lines: Vec<String>,
    },
    Checks {
        checks: Vec<Check>,
    },
    Image {
        sha256: String,
    },
    /// A Step's witnessed page: never sent to a device without `outbox`.
    Witness {
        png_url: String,
        control: String,
        state: String,
    },
    /// A newer core's block: rendered as nothing; an ask that holds one is never answered yes here.
    #[serde(other)]
    Unknown,
}

/// Who an ask is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Who {
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PathBuf>,
}

/// One waiting ask, as one device may see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct AskView {
    pub v: u8,
    pub id: String,
    pub shape: Shape,
    pub tier: Tier,
    /// The core's own sentence.
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<Block>,
    /// The agent's words, shown apart from the core's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub foreign: bool,
    /// Hash of the subject and the state the ask is valid for.
    pub bound: String,
    /// Digest of the exact evidence the owner saw (an Outbox call's hash); never sent to a device without `outbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_ms: Option<u64>,
    pub actions: Vec<Action>,
    /// The seat that waits on it; `None` is the shelf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<String>,
    pub who: Who,
    /// Legacy tag: metrics only; a surface never switches on it.
    pub kind: String,
}

/// The phone tiers: T1 a tap with `answer`, T2 a hold with `outbox`, T3a Mac only unless the owner allows a
/// passkey for the class, T3b Mac only, always.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneTier {
    T1,
    T2,
    T3a,
    T3b,
}

/// Every owner kind's phone tier, listed by name. A kind not listed, a newer one included, is T3b (`phone_tier`).
pub const PHONE_TIERS: &[(&str, PhoneTier)] = &[
    // T1: a reply, or a no that only narrows.
    ("design", PhoneTier::T1),
    ("goal_end", PhoneTier::T1),
    ("item_ask", PhoneTier::T1),
    ("stall", PhoneTier::T1),
    // T2: one act that cannot be taken back.
    ("outward", PhoneTier::T2),
    ("merge", PhoneTier::T2),
    ("goal", PhoneTier::T2),
    ("codex_reset", PhoneTier::T2),
    ("session_close", PhoneTier::T2),
    // T3a: widens, passkey-eligible per class (off by default).
    ("install", PhoneTier::T3a),
    ("skill_diff", PhoneTier::T3a),
    // T3b: root grants and everything else that widens or rewrites what the core keeps.
    // A schedule's tier is its change's (`owner_tier`); listed here at the closed end.
    ("schedule", PhoneTier::T3b),
    ("approval", PhoneTier::T3b),
    ("permission_answers", PhoneTier::T3b),
    ("lead_accounts", PhoneTier::T3b),
    ("setup", PhoneTier::T3b),
    ("trigger", PhoneTier::T3b),
    ("playbook", PhoneTier::T3b),
    ("bot", PhoneTier::T3b),
    ("seal_agent_browser", PhoneTier::T3b),
    ("face_offer", PhoneTier::T3b),
    ("night_tidy", PhoneTier::T3b),
    // Reversible notes the owner keeps today by a yes; Mac only until they become receipts with an undo.
    ("loop", PhoneTier::T3b),
    ("roadmap", PhoneTier::T3b),
    ("tidy", PhoneTier::T3b),
];

/// The phone tier of owner kind `kind`; fail closed: a kind not in `PHONE_TIERS` is T3b.
pub fn phone_tier(kind: &str) -> PhoneTier {
    PHONE_TIERS
        .iter()
        .find(|(k, _)| *k == kind)
        .map_or(PhoneTier::T3b, |(_, t)| *t)
}

/// The phone tier of one owner ask: its kind's, except a schedule, whose change decides. Adding or resuming a schedule
/// widens (T3a), pausing one only narrows (T1); removing or editing one, a run's failure, a trigger and any change added
/// later are Mac only.
fn owner_tier(ask: &OwnerAsk, kind: &str) -> PhoneTier {
    match ask {
        OwnerAsk::Schedule { change, .. } => match change.as_str() {
            "add" | "resume" => PhoneTier::T3a,
            "pause" => PhoneTier::T1,
            _ => PhoneTier::T3b,
        },
        _ => phone_tier(kind),
    }
}

fn wire_tier(t: PhoneTier) -> Tier {
    match t {
        PhoneTier::T1 => Tier::Tap,
        PhoneTier::T2 => Tier::Hold,
        PhoneTier::T3a => Tier::StepUp,
        PhoneTier::T3b => Tier::MacOnly,
    }
}

/// The 10 s undo of an Outbox yes and the 24 h an unanswered Outbox card lives (`server` keeps the same numbers).
const OUTWARD_UNDO_MS: u64 = 10_000;
const OUTWARD_LIFE_MS: u64 = 24 * 60 * 60 * 1000;

/// Hash of what an ask is about and the state it was valid for: its kind, its payload and its text.
fn bound(d: &Decision) -> String {
    let subject = serde_json::json!([d.kind, d.owner, d.text, d.choices, d.session_id]);
    crate::team::face::sha256_hex(subject.to_string().as_bytes())
}

/// Option chips from labels: at most 255, as `Choose` carries a `u8`.
fn chips<'a>(labels: impl Iterator<Item = &'a String>) -> Vec<Action> {
    labels
        .take(u8::MAX as usize)
        .enumerate()
        .map(|(i, l)| Action::Choose {
            index: i as u8,
            label: l.clone(),
        })
        .collect()
}

/// A session prompt's rows as actions, each with its index in the whole `choices` (what the answer is read against): a
/// row that changes settings is not offered, and the free-text row takes the owner's words.
fn session_rows(choices: &[Choice]) -> Vec<Action> {
    choices
        .iter()
        .take(u8::MAX as usize)
        .enumerate()
        .filter(|(_, c)| !c.changes_settings)
        .map(|(i, c)| match c.takes_text() {
            true => Action::Words {
                index: Some(i as u8),
            },
            false => Action::Choose {
                index: i as u8,
                label: c.label.clone(),
            },
        })
        .collect()
}

/// An owner kind's shape, its offered actions, its body and the agent's words. Exhaustive: no wildcard arm.
fn owner_shape(ask: &OwnerAsk) -> (Shape, Vec<Action>, Vec<Block>, Option<String>) {
    use Action::{Done, No, Yes};
    let confirm = || (Shape::Confirm, vec![Yes, No], vec![], None);
    match ask {
        OwnerAsk::ItemAsk { text, options, .. } => {
            let mut acts = chips(options.iter());
            acts.push(Action::Words { index: None });
            (Shape::Reply, acts, vec![], Some(text.clone()))
        }
        OwnerAsk::Design {
            question, options, ..
        } => {
            let mut acts = chips(options.iter());
            acts.push(No);
            (Shape::Reply, acts, vec![], Some(question.clone()))
        }
        OwnerAsk::GoalEnd { goal, .. } => (Shape::Reply, vec![Yes, No], vec![], Some(goal.clone())),
        OwnerAsk::Stall { .. } => (Shape::Receipt, vec![Done], vec![], None),
        OwnerAsk::Approval { .. } | OwnerAsk::Setup { .. } => {
            (Shape::Confirm, vec![No], vec![], None)
        }
        OwnerAsk::Outward { lines, .. } => {
            let body = if lines.is_empty() {
                vec![]
            } else {
                vec![Block::Lines {
                    lines: lines.clone(),
                }]
            };
            (Shape::Confirm, vec![Yes, No], body, None)
        }
        OwnerAsk::SkillDiff { hunks, .. } => {
            let body = vec![Block::Diff {
                lines: hunks.clone(),
            }];
            (Shape::Confirm, vec![Yes, No], body, None)
        }
        OwnerAsk::Playbook { full, .. } => {
            let body = vec![Block::Diff {
                lines: full.clone(),
            }];
            (Shape::Confirm, vec![Yes, No], body, None)
        }
        OwnerAsk::Install { parts, .. } => {
            let checks = parts
                .iter()
                .map(|p| Check {
                    id: p.id.clone(),
                    label: p.label.clone(),
                    checked: p.checked,
                })
                .collect();
            (
                Shape::Confirm,
                vec![Yes, No],
                vec![Block::Checks { checks }],
                None,
            )
        }
        OwnerAsk::FaceOffer { sha256, .. } => {
            let body = sha256
                .iter()
                .map(|s| Block::Image { sha256: s.clone() })
                .collect();
            (Shape::Confirm, vec![Yes, No], body, None)
        }
        OwnerAsk::PermissionAnswers { .. }
        | OwnerAsk::LeadAccounts
        | OwnerAsk::CodexReset { .. }
        | OwnerAsk::Merge { .. }
        | OwnerAsk::Goal { .. }
        | OwnerAsk::Schedule { .. }
        | OwnerAsk::Loop { .. }
        | OwnerAsk::Tidy { .. }
        | OwnerAsk::NightTidy { .. }
        | OwnerAsk::SessionClose { .. }
        | OwnerAsk::Trigger { .. }
        | OwnerAsk::Roadmap { .. }
        | OwnerAsk::Bot { .. }
        | OwnerAsk::SealAgentBrowser => confirm(),
        OwnerAsk::Unknown => (Shape::Unknown, vec![No], vec![], None),
    }
}

/// The owner kind's tag, as stored.
fn owner_kind(ask: &OwnerAsk) -> String {
    serde_json::to_value(ask)
        .ok()
        .and_then(|v| v["type"].as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

/// The place an owner ask is about, when it names one.
fn owner_place(ask: &OwnerAsk) -> Option<PathBuf> {
    serde_json::to_value(ask)
        .ok()
        .and_then(|v| v["place"].as_str().map(PathBuf::from))
}

/// A session prompt's shape, tier, title, actions and whether it holds its seat.
fn session_shape(d: &Decision) -> (Shape, Tier, &'static str, Vec<Action>) {
    use Action::{No, Yes};
    let offered = || session_rows(&d.choices);
    match d.kind {
        Kind::Question => {
            let mut acts = offered();
            acts.push(No);
            (
                Shape::Reply,
                Tier::Tap,
                "A session asks you a question.",
                acts,
            )
        }
        Kind::Permission if d.risky => (
            Shape::Confirm,
            Tier::Hold,
            "A session asks to do something risky.",
            vec![Yes, No],
        ),
        Kind::Permission => (
            Shape::Confirm,
            Tier::Tap,
            "A session asks for permission.",
            vec![Yes, No],
        ),
        Kind::Dialog => {
            let mut acts = offered();
            acts.push(No);
            (
                Shape::Confirm,
                Tier::MacOnly,
                "A session shows a dialog.",
                acts,
            )
        }
        Kind::Background | Kind::Stale | Kind::Owner => (
            Shape::Receipt,
            Tier::Tap,
            "A session changed state.",
            vec![],
        ),
    }
}

/// Item `d` as `dev` may see it.
pub fn view(d: &Decision, dev: &Device) -> AskView {
    let (shape, tier, title, mut actions, mut body, says, kind) = match &d.owner {
        Some(ask) => {
            let (shape, actions, body, says) = owner_shape(ask);
            let kind = owner_kind(ask);
            let tier = wire_tier(owner_tier(ask, &kind));
            let title = match ask {
                OwnerAsk::ItemAsk { task, title, .. } => format!("Task {task} ({title}) asks you:"),
                OwnerAsk::Design { .. } => "The coordinator asks you:".to_string(),
                _ if shape == Shape::Unknown => super::owner::UNKNOWN_ASK.to_string(),
                _ => d.text.clone(),
            };
            (shape, tier, title, actions, body, says, kind)
        }
        None => {
            let (shape, tier, title, actions) = session_shape(d);
            let kind = serde_json::to_value(&d.kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            (
                shape,
                tier,
                title.to_string(),
                actions,
                vec![],
                Some(d.text.clone()),
                kind,
            )
        }
    };
    let outward = matches!(d.owner, Some(OwnerAsk::Outward { .. }));
    let mut evidence = match &d.owner {
        Some(OwnerAsk::Outward { hash, .. }) => Some(hash.clone()),
        _ => None,
    };
    if !dev.outbox {
        // A device without `outbox` receives no evidence digest, no witness and no yes, whatever the shape.
        evidence = None;
        body.retain(|b| !matches!(b, Block::Witness { .. }));
        actions.retain(|a| *a != Action::Yes);
    }
    if !dev.mac {
        // A paired device answers no owner item today (`http::browser::Role::check`): it is sent to the Mac.
        if d.owner.is_some() || tier == Tier::MacOnly {
            actions = vec![Action::HandleOnMac];
        }
        actions.retain(|a| *a != Action::TakeControl);
    }
    AskView {
        v: 1,
        id: d.id.clone(),
        shape,
        tier,
        title,
        body,
        says,
        taint: None,
        foreign: false,
        bound: bound(d),
        evidence,
        expires_ms: outward.then(|| d.observed_at + OUTWARD_LIFE_MS),
        undo_ms: outward.then_some(OUTWARD_UNDO_MS),
        actions,
        blocks: (d.owner.is_none() || matches!(shape, Shape::Reply)).then(|| d.session_id.clone()),
        who: Who {
            session: d.session_id.clone(),
            place: d.owner.as_ref().and_then(owner_place),
        },
        kind,
    }
}

/// Every waiting ask, as `dev` may see it: the owner items, then each session's prompts.
pub fn all(sessions: &[crate::api::Session], owner: &[Decision], dev: &Device) -> Vec<AskView> {
    owner
        .iter()
        .chain(sessions.iter().flat_map(|s| s.pending.iter()))
        .map(|d| view(d, dev))
        .collect()
}

/// The raw owner items (the legacy `owner_decisions`) as `dev` may read them: a device without `outbox` gets an Outbox
/// card without its exact call's hash, as its `AskView` has no `evidence`.
pub fn legacy_for(mut owner: Vec<Decision>, dev: &Device) -> Vec<Decision> {
    if !dev.outbox {
        for d in &mut owner {
            if let Some(OwnerAsk::Outward { hash, .. }) = &mut d.owner {
                hash.clear();
            }
        }
    }
    owner
}

/// One websocket reply frame (`{"id", "response"}`) as a paired device may read it: a snapshot's `asks` and legacy owner
/// items are rebuilt for `Device::PAIRED`. A snapshot that does not read is refused, never sent as it was.
pub fn paired_frame(mut out: Value) -> Value {
    if out["response"]["Ok"]["type"] != "snapshot" {
        return out;
    }
    let filtered = serde_json::from_value::<crate::api::Reply>(out["response"]["Ok"].take())
        .and_then(|reply| serde_json::to_value(reply_for(reply, &Device::PAIRED)));
    out["response"] = match filtered {
        Ok(reply) => serde_json::json!({ "Ok": reply }),
        Err(_) => serde_json::json!({ "Err": "snapshot unavailable" }),
    };
    out
}

/// A reply as `dev` may read it: a snapshot's `asks` and legacy owner items are rebuilt for the device.
pub fn reply_for(reply: crate::api::Reply, dev: &Device) -> crate::api::Reply {
    match reply {
        crate::api::Reply::Snapshot {
            sessions,
            keep_awake_held,
            board_decisions,
            owner_decisions,
            problem,
            ..
        } => crate::api::Reply::Snapshot {
            asks: all(&sessions, &owner_decisions, dev),
            owner_decisions: legacy_for(owner_decisions, dev),
            sessions,
            keep_awake_held,
            board_decisions,
            problem,
        },
        other => other,
    }
}
