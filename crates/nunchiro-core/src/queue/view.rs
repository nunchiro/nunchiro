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
    /// The device of a window connection: `None` is the owner's Mac window, a browser role a paired device.
    pub(crate) fn of(role: Option<&crate::http::browser::Role>) -> Device {
        match role {
            None => Device::MAC,
            Some(_) => Device::PAIRED,
        }
    }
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
    /// What outside content the asking session read first (`Decision::after_reading`): a calm line, never a warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taint: Option<crate::team::Source>,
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
    /// A Mac app lease or sign-in on another device: the Mac whose own window alone can answer it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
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
    ("skill_install", PhoneTier::T3b),
    ("config_change", PhoneTier::T3b),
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
    // A witnessed browser Step, a Lease and a pay hand-off: the Mac's, until phone screens ship.
    ("step", PhoneTier::T3b),
    ("lease", PhoneTier::T3b),
    ("handoff", PhoneTier::T3b),
    ("hands_handoff", PhoneTier::T3b),
    ("hands_fill", PhoneTier::T3b),
    ("machine_policy", PhoneTier::T3b),
    ("effect_unknown", PhoneTier::T3b),
    ("lessons", PhoneTier::T3b),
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
        // Mac-app Hands Leases, Steps, and payment hand-offs are ALWAYS Mac-only (T3b).
        OwnerAsk::Step { hands: Some(_), .. }
        | OwnerAsk::Lease { hands: Some(_), .. }
        | OwnerAsk::Handoff { hands: Some(_), .. }
        | OwnerAsk::HandsHandoff { .. }
        | OwnerAsk::HandsFill { .. } => PhoneTier::T3b,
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
/// `after_reading`: the asking session read outside content, so an Install card starts with nothing ticked.
fn owner_shape(
    ask: &OwnerAsk,
    after_reading: bool,
) -> (Shape, Vec<Action>, Vec<Block>, Option<String>) {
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
        OwnerAsk::Stall { .. }
        | OwnerAsk::Loop { .. }
        | OwnerAsk::Tidy { .. }
        | OwnerAsk::Roadmap { .. } => (Shape::Receipt, vec![Done], vec![], None),
        OwnerAsk::Schedule { change, .. } if change == "failed" => {
            (Shape::Receipt, vec![Done], vec![], None)
        }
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
        OwnerAsk::SkillInstall { .. } | OwnerAsk::ConfigChange { .. } => {
            (Shape::Confirm, vec![No], vec![], None)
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
                    checked: p.checked && !after_reading,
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
        | OwnerAsk::NightTidy { .. }
        | OwnerAsk::SessionClose { .. }
        | OwnerAsk::Trigger { .. }
        | OwnerAsk::Bot { .. }
        | OwnerAsk::SealAgentBrowser => confirm(),
        OwnerAsk::Step { .. }
        | OwnerAsk::Lease { .. }
        | OwnerAsk::Handoff { .. }
        | OwnerAsk::HandsHandoff { .. }
        | OwnerAsk::HandsFill { .. }
        | OwnerAsk::MachinePolicy { .. }
        | OwnerAsk::EffectUnknown { .. }
        | OwnerAsk::Lessons { .. }
        | OwnerAsk::Unknown => owner_shape_tail(ask),
    }
}

fn owner_shape_tail(ask: &OwnerAsk) -> (Shape, Vec<Action>, Vec<Block>, Option<String>) {
    use Action::{No, Yes};
    match ask {
        OwnerAsk::Step { hands: Some(_), .. } => (Shape::Confirm, vec![Yes, No], vec![], None),
        OwnerAsk::Step { .. } => (
            Shape::Confirm,
            vec![Yes, No, Action::TakeControl],
            vec![],
            None,
        ),
        OwnerAsk::Lease { hands, note, .. } => (
            Shape::Confirm,
            vec![Yes, No],
            vec![],
            hands.as_ref().and(note.clone()),
        ),
        OwnerAsk::Handoff { link, .. } => {
            let mut acts = vec![No];
            if link.is_some() {
                acts.insert(0, Action::OpenLink);
            }
            (Shape::Handoff, acts, vec![], None)
        }
        OwnerAsk::HandsHandoff { note, .. } | OwnerAsk::HandsFill { note, .. } => {
            (Shape::Handoff, vec![No], vec![], note.clone())
        }
        OwnerAsk::MachinePolicy {
            summary, reason, ..
        } => (
            Shape::Confirm,
            vec![Yes, No],
            vec![Block::Text {
                text: summary.clone(),
            }],
            Some(reason.clone()),
        ),
        // Each lesson is answered by its own id, in the window only.
        OwnerAsk::Lessons { .. } => (Shape::Confirm, vec![], vec![], None),
        // Its no settles it too ("It did not"), so a plain No is never offered for it: its card has both words.
        OwnerAsk::EffectUnknown { .. } => (Shape::Confirm, vec![], vec![], None),
        _ => (Shape::Unknown, vec![No], vec![], None),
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
        Kind::Unknown => (
            Shape::Receipt,
            Tier::MacOnly,
            crate::queue::owner::UNKNOWN_ASK,
            vec![],
        ),
    }
}

/// Item `d` as `dev` may see it.
pub fn view(d: &Decision, dev: &Device) -> AskView {
    let (shape, tier, title, mut actions, mut body, says, kind) = match &d.owner {
        Some(ask) => {
            let (shape, actions, body, says) = owner_shape(ask, d.after_reading.is_some());
            let kind = owner_kind(ask);
            let tier = wire_tier(owner_tier(ask, &kind));
            let title = match ask {
                OwnerAsk::ItemAsk { task, title, .. } => {
                    format!("{} asks you:", super::owner::item_name(task, title))
                }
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
        // The page state a Step's yes is good for.
        Some(OwnerAsk::Step { state, .. }) => Some(state.clone()),
        _ => None,
    };
    if !dev.outbox {
        // A device without `outbox` receives no evidence digest, no witness and no yes, whatever the shape.
        evidence = None;
        body.retain(|b| !matches!(b, Block::Witness { .. }));
        actions.retain(|a| *a != Action::Yes);
    }
    if !dev.mac {
        // A paired device answers no owner item today (`http::browser::Role::check`): it is sent to the Mac. It may
        // refuse a Mac app lease, which gives nobody anything.
        if d.owner.is_some() || tier == Tier::MacOnly {
            actions = vec![Action::HandleOnMac];
            if mac_app_ask(d) {
                actions.insert(0, Action::No);
            }
            evidence = None;
            body.retain(|b| !matches!(b, Block::Witness { .. }));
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
        taint: d.after_reading,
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
        mac: (!dev.mac && mac_app_ask(d)).then(crate::probe::host_display_name),
    }
}

/// A request to use a Mac app or to sign in to one: any of the owner's devices may refuse it, and only the window of
/// this Mac can do it.
pub(crate) fn mac_app_ask(d: &Decision) -> bool {
    matches!(
        d.owner,
        Some(
            OwnerAsk::Lease { hands: Some(_), .. }
                | OwnerAsk::HandsHandoff { .. }
                | OwnerAsk::HandsFill { .. }
        )
    )
}

/// Every waiting ask, as `dev` may see it: the owner items, then each session's prompts.
pub fn all(sessions: &[crate::api::Session], owner: &[Decision], dev: &Device) -> Vec<AskView> {
    owner
        .iter()
        .chain(sessions.iter().flat_map(|s| s.pending.iter()))
        .map(|d| view(d, dev))
        .collect()
}

/// The raw owner items (the legacy `owner_decisions`) as `dev` may read them: only the Mac with outbox scope reads them. A paired device
/// reads `asks`, the filtered projection; a raw item would carry an Outbox call's exact tool and arguments, from which
/// its hash can be computed.
pub fn legacy_for(owner: Vec<Decision>, dev: &Device) -> Vec<Decision> {
    if dev.mac && dev.outbox { owner } else { vec![] }
}
