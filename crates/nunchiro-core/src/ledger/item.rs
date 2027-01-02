//! The ledger's data types: tasks, seats, reviews, places, the on-disk record, and read views.
use super::close;
use super::defaults::{
    budget_default, card, claim, is_budget_default, is_card, is_claim, is_on, on,
};
use super::links;
use super::package;
use super::redact;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Maximum characters stored in `Signal.note` (§3.1).
pub const SIGNAL_NOTE_MAX: usize = 200;
/// Maximum characters stored in `Wait.note` (§3.1; minimum is 1).
pub const WAIT_NOTE_MAX: usize = 200;
/// Maximum characters stored in an `Ask` option line.
const ASK_OPTION_MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProtectedSeen {
    pub revision: String,
    pub files: Vec<String>,
}

/// Unreviewed Auto triggers remain relevant after the project absorbs the commits.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct AutoRisk {
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub proof_inputs: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub tests_changed: BTreeSet<String>,
    pub binary: bool,
    /// Largest file count that triggered review by size or binary content.
    pub files: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Task {
    /// What was said in this change, whole. Never stored here: the save takes it into the history (`said`).
    #[serde(skip)]
    pub said: Vec<nunchiro_store::Words>,
    pub id: String,
    /// The project root, or the Home folder.
    pub place: PathBuf,
    /// The outcome, one line.
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accept: Vec<String>,
    /// The lead (team.rs teammate id) it was made for; a teammate id, so the task outlives the lead's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
    /// Made by the core for a lead's worktree that named no task: its title is the worktree's name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worktrees: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub departure: Option<super::OpenWork>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seats: Vec<Seat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Told>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// Project HEAD at creation for tasks that use the checkout directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Unreviewed protected changes survive a merge that empties the worktree diff.
    pub protected_seen: Option<ProtectedSeen>,
    /// Largest unreviewed diff observed before a merge can empty it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof_lines: Option<u32>,
    #[serde(default, skip_serializing_if = "AutoRisk::is_empty")]
    pub auto_risk: AutoRisk,
    /// In `ledger.json`: what an older core's `task learn` left here, never changed.
    /// In a reply: those, then the task's lessons that wait for the user (`notes.json`), oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub learned: Vec<Lesson>,
    /// Slice h: the user's yes to the merge, for the files at this revision only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<MergeOk>,
    /// Every commit the user's yes on a card let merge (and, in a ledger written before `granted_into`, a yes of the
    /// rules too), kept after the yes went: a goal run ends only on merges of these (`goal::reviewed`). Such a yes
    /// names no branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted: Vec<String>,
    /// Every commit a no-card yes of the user's rules let merge, with the branch that yes named (`MergeOk.into`), kept
    /// like `granted`. It is reviewed work on that branch only (`ops::granted_of`): a yes for the working branch has
    /// no judge behind it and lets nothing into main.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_into: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff_receipt: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writer_facts: Vec<super::WriterFact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub staffing: Vec<super::StaffingReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
    /// Ticket 1004: what its seats' check-ins found; absent until the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall: Option<Stall>,
    /// Ticket 1081: what the core's auto-advance (advance.rs) did for its seats; empty until it first acts.
    #[serde(default, skip_serializing_if = "Advance::is_empty")]
    pub advance: Advance,
    /// The tasks of the same place it waits for, at most `AFTER_MAX`. Whether it still waits is worked out at each read
    /// (`blockers`): one closed as merged or done holds it no more. A build without the field reads the file and drops
    /// it on its next write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// Who last changed `after`, so a lead's handover reads who ordered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordered: Option<Ordered>,
    /// The tasks of `after` whose landing or drop its lead was told (advance.rs `release`), so a restart tells it once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub released: Vec<String>,
    pub created: u64,
    pub updated: u64,
    /// Reviews that asked for changes and the sessions that gave them (`record::fixed`); what it touched (`kind_of`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fixes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Optional parent item id for item trees (Arena candidates, split work; §3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Deduplicated external links (PRs, files, URLs), capped at `LINKS_MAX` (64; §3.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Link>,
    /// Latest explicit outcome signal recorded by a seat (`task settle`; §3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<Signal>,
    /// Open external wait (`task wait`; §3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<Wait>,
    /// Open owner question (`task ask`; §3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    /// Who currently holds custody of the item (defaults to `Agent`; §3.1, §3.6).
    #[serde(default, skip_serializing_if = "Custody::is_default")]
    pub custody: Custody,
    /// Proof receipt from a seat claim or core sandboxed judge (`task prove`; §3.1, §3.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ItemReceipt>,
    /// Stall episode and 3-strike start breaker counters (§2.3, §2.5, §3.1).
    #[serde(default, skip_serializing_if = "Watch::is_default")]
    pub watch: Watch,
    /// Stored column id for manual (non-code) items (§3.1, §3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// Owner's board drag pin over a derived status (§3.1, §3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<Pin>,
    /// Monotonic change counter incremented on every write that touches this item (§3.1, §3.5).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub seq: u64,
    /// Sequence after a conversion-only refresh. Any later task edit invalidates it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idea_sync_seq: Option<u64>,
    /// Optional idempotency token passed via `task new --request <id>` (§3.1, §3.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Append-only item lifecycle history events (e.g. linked PR reopened after close; §3.3, §3.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<ItemEvent>,
    /// True once this item has ever held a seat, worktree, or PR link, locking it into derived-status mode (§3.3).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ever_code: bool,
    /// What the rows of an old work mode did on this item, as an older version stored it. Nothing reads it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<serde_json::Value>,
    /// The writer that an older version stopped and did not replace yet, until its wait is over (`policy::act`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacing: Option<crate::policy::PendingReplace>,
    /// Managed skills active during this task's runs as `(skill_name, hash8)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<super::work::Work>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<super::results::WorkResult>,
    /// Goal, now and next, as the Lead or the user wrote them (`card.rs`).
    #[serde(default, skip_serializing_if = "super::CardLines::is_empty")]
    pub lines: super::CardLines,
    /// The reasons of choices, oldest first (`task note`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<super::CardText>,
    /// Explicit Lead/Owner release making this task claimable by `task next`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
}

/// Explicit release record for `task next` (never collides with `Task.released` for `after`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Ready {
    pub at: u64,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
}

/// One monotonic `board next --request <n>` record per builder session, removed with the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct TakeState {
    pub(super) seq: u64,
    pub(super) task_id: String,
    pub(super) created: u64,
    pub(super) outside: Option<crate::team::Source>,
    pub(super) skills: Option<crate::library::role_skills::RoleSeat>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) brief_kept: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) briefed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) note_sent: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) event_sent: bool,
}

impl Task {
    /// The role `session` has its seat in; empty without a seat.
    pub(crate) fn role_of(&self, session: &str) -> &str {
        (self.seats.iter().find(|s| s.session == session)).map_or("", |s| &s.role)
    }

    /// True when this item is a code item (has, or ever had, a seat, worktree, or PR link; §3.3).
    pub fn is_code_item(&self) -> bool {
        self.ever_code
            || self.departure.is_some()
            || self.auto
            || !self.seats.is_empty()
            || !self.worktrees.is_empty()
            || self.links.iter().any(|l| matches!(l, Link::Pr { .. }))
            || self.review.is_some()
            || self.merge.is_some()
    }

    /// True when this item is a non-code board manual item (carries a stored board column and has
    /// never held a seat, worktree, PR link, review, or merge). Excluded from `OPEN_MAX` and
    /// `CLOSED_KEPT` so manual cards never block code tasks or evict closed code-task history.
    pub fn is_board_manual(&self) -> bool {
        !self.is_code_item() && self.column.is_some()
    }

    /// Increments the monotonic item change counter (`seq`) on mutation (§3.1, §3.5).
    pub fn bump_seq(&mut self) {
        self.seq = self.seq.saturating_add(1);
    }

    /// Adds or updates a link (redacting URL secrets, deduped by target, capped at `LINKS_MAX`)
    /// and bumps `seq` if changed.
    pub fn add_link(&mut self, mut link: Link) -> Result<bool, String> {
        link.redact();
        let changed = links::add_link(&mut self.links, link)?;
        if changed {
            self.bump_seq();
        }
        Ok(changed)
    }

    /// Records `signal` after redacting secrets and capping `note` to `SIGNAL_NOTE_MAX`, then bumps `seq`.
    pub fn set_signal(&mut self, mut signal: Signal) {
        signal.note = redact::sanitize_line(&signal.note, SIGNAL_NOTE_MAX);
        self.signal = Some(signal);
        self.bump_seq();
    }

    /// Records `wait` after redacting secrets and enforcing `1..=WAIT_NOTE_MAX` chars on `note`, then bumps `seq`.
    pub fn set_wait(&mut self, mut wait: Wait) -> Result<(), String> {
        wait.note = redact::sanitize_line(&wait.note, WAIT_NOTE_MAX);
        if wait.note.is_empty() {
            return Err("a wait note is required (1..=200 chars)".into());
        }
        self.wait = Some(wait);
        self.bump_seq();
        Ok(())
    }

    /// Records `ask`, cleaned as `Ask::new` cleans one, then bumps `seq`.
    pub fn set_ask(&mut self, ask: Ask) -> Result<(), String> {
        self.ask = Some(Ask::new(ask.id, &ask.text, ask.options, ask.by, ask.at)?);
        self.bump_seq();
        Ok(())
    }

    /// Defense-in-depth pre-write redaction of agent-authored free-text fields (`ORCH-1b` Amendment 2).
    pub(super) fn redact_text(&mut self) {
        if let Some(signal) = &mut self.signal {
            signal.note = redact::sanitize_line(&signal.note, SIGNAL_NOTE_MAX);
        }
        if let Some(wait) = &mut self.wait {
            wait.note = redact::sanitize_line(&wait.note, WAIT_NOTE_MAX);
        }
        if let Some(ask) = &mut self.ask {
            ask.text = redact::redact_secrets(&ask.text).trim().to_string();
            for opt in &mut ask.options {
                *opt = redact::sanitize_line(opt, ASK_OPTION_MAX);
            }
        }
        let lines = &mut self.lines;
        let lines = [&mut lines.goal, &mut lines.now, &mut lines.next];
        for line in lines.into_iter().flatten() {
            line.text = super::card::clean(&line.text, super::card::LINE_BYTES);
        }
        let from_idea = self
            .request_id
            .as_deref()
            .is_some_and(|id| id.starts_with(super::road::IDEA_REQ_PREFIX));
        for note in &mut self.notes {
            let mut clean = super::card::clean(&note.text, super::card::NOTE_BYTES);
            // Conversion splits an already normalized line. A space at a piece boundary is inside the original line.
            if from_idea && note.by == "user" && note.role == "owner" && !clean.is_empty() {
                if note.text.starts_with(' ')
                    && super::card::json_bytes(&clean) < super::card::NOTE_BYTES
                {
                    clean.insert(0, ' ');
                }
                if note.text.ends_with(' ')
                    && super::card::json_bytes(&clean) < super::card::NOTE_BYTES
                {
                    clean.push(' ');
                }
            }
            note.text = clean;
        }
        for lesson in &mut self.learned {
            lesson.text = redact::sanitize_line(&lesson.text, crate::notes::TEXT_MAX);
        }
        if let Some(receipt) = &mut self.receipt {
            receipt.command = redact::redact_secrets(&receipt.command);
            receipt.result = redact::redact_secrets(&receipt.result);
        }
        for link in &mut self.links {
            link.redact();
        }
    }
}

/// Last observed state of a linked pull request (§3.1, §3.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PrSeen {
    Open,
    Draft,
    Merged,
    Closed,
    #[default]
    Unknown,
}

/// External artifact linked to a Work Item (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "ItemLink"))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Link {
    Pr {
        repo: String,
        number: u32,
        #[serde(default)]
        seen: PrSeen,
        #[serde(default)]
        seen_at: u64,
    },
    File {
        path: PathBuf,
    },
    Url {
        url: String,
    },
}

impl Link {
    /// True when two links refer to the same underlying PR, file, or URL.
    pub fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Pr {
                    repo: r1,
                    number: n1,
                    ..
                },
                Self::Pr {
                    repo: r2,
                    number: n2,
                    ..
                },
            ) => r1 == r2 && n1 == n2,
            (Self::File { path: p1 }, Self::File { path: p2 }) => p1 == p2,
            (Self::Url { url: u1 }, Self::Url { url: u2 }) => u1 == u2,
            _ => false,
        }
    }

    /// Redacts secrets embedded inside a `Link::Url` without corrupting normal URLs.
    pub(super) fn redact(&mut self) {
        if let Self::Url { url } = self {
            *url = redact::redact_url(url);
        }
    }
}

/// Outcome reported by `task settle` (§3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SignalOutcome {
    Done,
    Failed,
    Blocked,
}

/// Explicit seat outcome signal on a Work Item (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Signal {
    pub by: String,
    pub outcome: SignalOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub at: u64,
    /// Optional idempotency token passed via `task settle --request <id>` (§3.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl Signal {
    /// Constructs a `Signal` with secrets redacted and `note` capped at `SIGNAL_NOTE_MAX` chars.
    pub fn new(
        by: impl Into<String>,
        outcome: SignalOutcome,
        revision: Option<String>,
        note: &str,
        at: u64,
    ) -> Self {
        Self {
            by: by.into(),
            outcome,
            revision,
            note: redact::sanitize_line(note, SIGNAL_NOTE_MAX),
            at,
            request_id: None,
        }
    }
}

/// What a Work Item is explicitly waiting on (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum WaitOn {
    Pr(u32),
    Item(String),
    Until(u64),
    Other,
}

/// Open external wait recorded on a Work Item (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Wait {
    pub on: WaitOn,
    pub note: String,
    pub by: String,
    pub since: u64,
}

impl Wait {
    /// Constructs a `Wait` with secrets redacted and `note` validated to `1..=WAIT_NOTE_MAX` chars.
    pub fn new(on: WaitOn, note: &str, by: impl Into<String>, since: u64) -> Result<Self, String> {
        let note = redact::sanitize_line(note, WAIT_NOTE_MAX);
        if note.is_empty() {
            return Err("a wait note is required (1..=200 chars)".into());
        }
        Ok(Self {
            on,
            note,
            by: by.into(),
            since,
        })
    }
}

/// Open owner question raised by an agent on a Work Item (§3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Ask {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    pub by: String,
    pub at: u64,
}

impl Ask {
    fn shown(text: &str) -> String {
        text.chars()
            .filter(|c| !crate::board::rights::hidden(*c) && (*c == '\n' || !c.is_control()))
            .collect()
    }
    pub(crate) fn clean(text: &str) -> String {
        redact::redact_secrets(&Self::shown(&redact::redact_secrets(text)))
            .trim()
            .to_string()
    }
    /// Constructs an `Ask` with secrets redacted from `text` and `options`, and their hidden characters (zero-width,
    /// bidi and tag marks, `board::rights::hidden`) and control characters other than a line break dropped: the owner
    /// reads what the agent asked, nothing more.
    pub fn new(
        id: impl Into<String>,
        text: &str,
        options: Vec<String>,
        by: impl Into<String>,
        at: u64,
    ) -> Result<Self, String> {
        let text = Self::clean(text);
        if text.is_empty() {
            return Err("an ask needs question text".into());
        }
        let options = options
            .into_iter()
            .map(|o| redact::sanitize_line(&Self::shown(&o), ASK_OPTION_MAX))
            .filter(|o| !o.is_empty())
            .collect();
        Ok(Self {
            conversation: None,
            id: id.into(),
            text,
            options,
            by: by.into(),
            at,
        })
    }
}

/// Who currently holds custody of a Work Item (§3.1, §3.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CustodyHolder {
    #[default]
    Agent,
    Owner,
}

/// Workspace custody record on a Work Item (§3.1, §3.6).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Custody {
    pub holder: CustodyHolder,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub since: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
}

impl Custody {
    pub fn is_default(&self) -> bool {
        self.holder == CustodyHolder::Agent && self.since == 0 && self.by.is_empty()
    }
}

/// Provenance of an item's proof receipt (§3.1, §3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReceiptBy {
    Seat,
    Core,
}

/// Proof receipt recorded on a Work Item (§3.1, §3.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ItemReceipt {
    pub sha: String,
    pub command: String,
    pub result: String,
    pub by: ReceiptBy,
}

impl ItemReceipt {
    /// Constructs an `ItemReceipt`, redacting any secrets in `command` or `result`.
    pub fn new(sha: impl Into<String>, command: &str, result: &str, by: ReceiptBy) -> Self {
        Self {
            sha: sha.into(),
            command: redact::redact_secrets(command),
            result: redact::redact_secrets(result),
            by,
        }
    }
}

/// Stall-watch episode and 3-strike breaker state on a Work Item (§2.3, §2.5, §3.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Watch {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub episode: String,
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub alerts: u8,
    #[serde(skip_serializing_if = "is_zero_u8")]
    pub breaker: u8,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub breaker_open: bool,
    /// True once one non-owner account failover reset an open breaker; cleared by a completed turn in the tripped lineage or owner reset (§2.3).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub breaker_failover_used: bool,
    /// Lineage root whose open breaker consumed the one permitted non-owner failover reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breaker_failover_root: Option<String>,
    /// Per-lineage (`follows` root) consecutive failed starts or crashes without a completed turn (K7).
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub breaker_roots: std::collections::BTreeMap<String, u8>,
    /// Crashed seat session IDs already counted against `breaker_roots` (idempotent across ticks/restarts).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breaker_seen: Vec<String>,
}

impl Watch {
    pub fn is_default(&self) -> bool {
        self.episode.is_empty()
            && self.alerts == 0
            && self.breaker == 0
            && !self.breaker_open
            && !self.breaker_failover_used
            && self.breaker_failover_root.is_none()
            && self.breaker_roots.is_empty()
            && self.breaker_seen.is_empty()
    }
}

/// Owner board-column drag pin over a derived status (§3.1, §3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Pin {
    pub column: String,
    pub over: String,
}

/// Who authored the initial brief of a seat (used by K5 verdict authority; §2.1, §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BriefBy {
    Owner,
    Core,
    Session(String),
}

/// One append-only lifecycle event on a Work Item (e.g. PR reopened after close; §3.3, §3.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ItemEvent {
    pub at: u64,
    pub kind: String,
    pub note: String,
}

/// Durable wake line committed atomically alongside an item mutation (K10; §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct OwedWake {
    pub id: String,
    pub to: String,
    pub line: String,
    pub at: u64,
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// Ticket 1004: a task's check-ins. A check-in is a seat's turn that ended and was told to its lead (sessions/wake.rs).
/// Progress is what the core records itself: the task's record (`updated`: a seat, a review, a worktree, the user's
/// words) and its worktrees' files (`revision`). Never what an agent wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Stall {
    /// `updated` and the revision at the last check-in; empty when the task has no worktree that could be read.
    pub mark: String,
    /// Check-ins in a row that found `mark` as the one before left it.
    pub quiet: u32,
    /// The last check-in's error (a failed seat's cause; empty: none), and how many in a row said the same.
    pub error: String,
    pub same: u32,
    /// Its card was raised. One per stall: a card the user dismissed does not come back until the task moved.
    pub card: bool,
}
/// Ticket 1081: the core's auto-advance record of a task. Kept so a restart repeats no nudge and no card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Advance {
    /// What was done once, as `nudge:<session>:<n>` and `card:<session>:<n>` (`n`: the stall's start), newest last.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    /// The seats seen stalled and not moved since.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stalled: Vec<Stalled>,
    /// Part B: the review rounds whose findings the core forwarded to the Builder.
    #[serde(skip_serializing_if = "is_zero")]
    pub round: u32,
    /// Part B: `waits` (its Reviewer waits for a free seat) or `started` (the core started it), for the task's row.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub review: String,
    /// The core's latest Reviewer ran on the writer's own family because this agent ("Claude", "Codex") has not been
    /// trusted in the seat's folder, and when it started (unix ms): the task's Digest line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untrusted: Option<(String, u64)>,
}
fn is_zero(n: &u32) -> bool {
    *n == 0
}
impl Advance {
    pub fn is_empty(&self) -> bool {
        self.done.is_empty()
            && self.stalled.is_empty()
            && self.round == 0
            && self.review.is_empty()
            && self.untrusted.is_none()
    }
}
/// One stalled seat: `why` is a plain line ("quiet for 20 min"), `at` the nudge's time, `n` the stall's start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Stalled {
    pub session: String,
    pub name: String,
    pub why: String,
    pub n: u64,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card: bool,
}

/// A task stalls at this many quiet check-ins in a row, or at this many in a row with the same error.
pub const STALL_QUIET: u32 = 2;
pub const STALL_SAME: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Lesson {
    /// Of a lesson that waits (`lessons::Entry`), on a card or in a view. One that stands on its task has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub text: String,
    /// Who proposed it, as the card shows it ("Reviewer · review-tax").
    pub name: String,
    /// The proposer's role, the default when the user keeps it as a role note.
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cites: Option<String>,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Ordered {
    /// `the user`, or the lead's seat name.
    pub by: String,
    pub at: u64,
}

impl Ordered {
    pub(super) fn new(by: &str, at: u64) -> Self {
        Self { by: by.into(), at }
    }
}

/// A task this one waits for, as a reader gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Blocker {
    pub id: String,
    pub title: String,
    /// `plan`, `build`, `review`, `gate` (`stage`), or how it closed when that was not a landing (`dropped`).
    pub stage: String,
    /// It closed without landing (dropped, or its worktree removed): the waiting task asks instead of waiting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct MergeOk {
    pub revision: String,
    pub at: u64,
    /// A yes the user's rules gave with no card: the branch it is for (absent: the user's own yes on a card).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// With `into`: that branch changes only through a pull request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pr: bool,
    /// The owner reopened the task from Done (move or undo): auto-close skips this merge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reopened: bool,
}

/// One session of a role on this task. Never reused: a second builder after the first ended is a second seat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "LedgerSeat"))]
pub struct Seat {
    pub session: String,
    pub name: String,
    pub role: String,
    /// Whether this seat changes files. One live writer per worktree.
    pub writes: bool,
    /// Slice h: its first prompt from the lead carried the notes it reads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub briefed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    pub at: u64,
    /// The bot and model family the core knew the session as when it sat (`seated_as`), never the seat's own word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The seat's agent when it started (`seat_kind`); absent on a seat recorded before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::api::AgentKind>,
    /// Prior session id this seat continues/replaces for retry/failover lineage (§2.1, §3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// Receipt for a revision-specific independent review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_delivery: Option<BriefDelivery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Who authored this seat's brief.
    pub briefed_by: Option<BriefBy>,
    /// Opt-out of auto-close when the seat was started with `--keep-open` (§2.4, §3.7).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_open: bool,
    /// Recorded capabilities for this seat; absent on older seats, and older `Caps` without `reach` default cleanly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<crate::caps::Caps>,
    /// Whether this seat may record a review verdict (`Some(true)` only for `!writes && role.verdict` or core
    /// `task review`; `Some(false)` for Scout and non-verdict read-only seats; `None` only on legacy pre-upgrade
    /// seats, which fall back to `!writes && role.eq_ignore_ascii_case("reviewer")` via `counts_as_verdict`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<nunchiro_vocab::RouteStamp>,
}

/// Delivery is credited only for this exact send on this reviewer session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BriefDelivery {
    pub revision: Option<String>,
    pub send: Option<String>,
    pub acked: bool,
}

impl Seat {
    /// True when this seat holds review verdict authority: never a writer, and either explicitly marked
    /// `verdict: Some(true)` or a legacy persisted `reviewer` seat without the `verdict` field.
    pub fn counts_as_verdict(&self) -> bool {
        !self.writes
            && self
                .verdict
                .unwrap_or_else(|| self.role.eq_ignore_ascii_case("reviewer"))
    }
}

/// What the user said to a seat directly, in the user's words (masked and cut by the caller).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Told {
    pub at: u64,
    pub session: String,
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Review {
    /// What was reviewed: `revision` of every worktree of the task at that moment, in the task's order.
    pub revision: String,
    pub pass: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The reviewing seat's session, or `user`.
    pub by: String,
    pub name: String,
    pub at: u64,
    /// Its reviewer was the place's coordinator or the task's lead when it passed: it counts for no merge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lead: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Closed {
    pub at: u64,
    /// `done` (the lead or the user said so), `merged` (its last worktree went with nothing left outside the project),
    /// `removed` (an unnamed task's worktree went with its branch kept), `dropped`.
    pub how: String,
    /// A done close left work open. Older closes retain their landing semantics.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open_work: bool,
}

/// A change of a place's Lead, stored in the one write that moves the role and the tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Handed {
    /// The sessions that led before. Kept after everybody followed: a late task that names one goes to `to`.
    pub from: Vec<String>,
    /// The present Lead's key. None: the place has no Lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The takeover that is not saved whole yet (`wake::follow`): the old Lead and the new one, whoever leads by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<(String, String)>,
    /// The workers of that takeover: they go to the new one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<String>,
}

/// Slice i: what a place (a project, or Home) decided for the work done in it. A role carries neither: the same
/// Builder asks before each edit in one project and edits freely in another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Place {
    /// Review policy: auto, team (Always, also legacy strict), or solo (Manual).
    #[serde(default = "super::defaults::auto_way")]
    pub way: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub pins: std::collections::BTreeMap<String, crate::api::AgentKind>,
    /// What a seat that writes may do without asking: `ask` (every edit and command asks the user), `edits` (it
    /// edits files in its worktree without asking; commands still ask), or `auto` (default for new places; safe
    /// auto mode, never full access).
    pub seats: String,
    /// Ticket 1081: the core nudges stalled seats, raises their card and wakes the lead (advance.rs). Off: it does nothing.
    /// Left out while on, so a place reads as before the setting (tests/ledger.rs).
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub auto: bool,
    /// Ticket 1120: the agent account (a label of accounts.toml) the seats of this place start on (`task account`).
    /// The user's choice only: ACCOUNTPICK lets a session of this place start seats on it as on its own account.
    /// Absent: the lead's own account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The user's "Task work: ask me" (`task merge-ask on|off`). Off (the default): the coordinator merges reviewed
    /// task work into its working branch with no merge card (`ops::merge_route`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask_merge: bool,
    /// The user's "Into main: ask me" (`task main-ask on|off`), on by default: every merge into the default branch
    /// waits for the user's card. Off: it merges after the review and the judge pass (no judge: the card stays),
    /// through a pull request where the repository has a remote on a host, never by a direct push, and locally where
    /// it has none or only a folder on this Mac (`ops::route_here`).
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub ask_main: bool,
    /// The project's default branch as the user named it (`task default-branch <name>`), the user's alone: nothing git
    /// says sets or replaces it. Absent: every branch counts as the default one (`checkout::checkout_branch`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// SET-2: default target machine alias for delegated/staffed agent workers in this place (`None` = This Mac).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_machine: Option<String>,
    /// Project placement override (`"this"` | `"any"`; `None` = follow fleet default, or `default_machine` when pinned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_on: Option<String>,
    /// Required machine capabilities (all must appear in a machine's `provides` list).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// The session that coordinates this place (`task coordinator <session>`), the user's choice alone. Absent: the
    /// place's lead bot, when it has one, coordinates (places from before the setting read so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator: Option<String>,
    /// The name of the coordinator session that closed, until the user names another (the window says so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator_gone: Option<String>,
    /// The last change of the named Lead (`Ledger::lead_change`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handed: Option<Handed>,
    /// The judge: the command a goal run must pass. Absent: the project's test command (`judge_default`); empty: none.
    /// Agents cannot change it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<String>,
    /// Paths (prefixes, relative to the project) where a Reviewer must pass every change, whatever the way.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_paths: Vec<String>,
    /// Before an unattended run: `card` (the coordinator shows a direction card first, the default) or `act` (act,
    /// then report). Stored here; the goal run reads it.
    #[serde(default = "card", skip_serializing_if = "is_card")]
    pub unattended: String,
    /// The coordinator makes small fixes itself, on its own branch (on by default).
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub small_fixes: bool,
    /// "Heavy work on this Mac: One at a time" (`task heavy one|auto`, auto): one heavy job of this place at a time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_heavy: bool,
    /// A Reviewer the core starts runs on another model family than the task's writer (on by default).
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub reviewer_family: bool,
    /// Nothing acts on this and the next: an older version's limits for its automatic handovers (turns, percent of the
    /// context; 0 none), kept as stored for that version. No request changes them.
    #[serde(default = "budget_default", skip_serializing_if = "is_budget_default")]
    pub turn_budget: u32,
    #[serde(
        default = "super::defaults::context_default",
        skip_serializing_if = "super::defaults::is_context_default"
    )]
    pub context_handover: u32,
    /// The goal run's direction (`goal.rs`): drafted by the coordinator, started by the user's Start alone (or at once
    /// with "Act, then report"), ended when the judge passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<crate::ledger::goal::Direction>,
    /// The checkout commit the user last accepted (naming the coordinator, a goal run's Start): a run's end checks every
    /// commit after it (`goal::reviewed`). Only the user's requests move it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted: Option<String>,
    /// The project's own test command (`judge_default`), for Settings' Judge row. Reply only: never stored or read.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub judge_found: Option<String>,
    /// The owner's old work mode (`classic`, `unattended`; absent = `interactive`). It starts nothing; two limits of
    /// `unattended` still hold (`policy::core_proof`, `policy::deny_after_ms`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Owner-ordered failover account labels for quota recovery (§2.6, §3.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failover: Vec<String>,
    /// Proof requirement for agent closes: `claim` (default) or `core` (`Receipt { by: Core }` required; §3.5).
    #[serde(default = "claim", skip_serializing_if = "is_claim")]
    pub proof: String,
    /// The rows of an old work mode, as an older version stored them. Nothing reads them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<serde_json::Value>,
    /// U3: minutes until an unanswered request is refused, in every profile; absent: 10 in `unattended`, else none (§4.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny_after_min: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Stored {
    /// A close pruned inside the mutation, before the ordinary retention pass.
    #[serde(skip)]
    pub(super) pruned: Option<Task>,
    pub(super) version: u32,
    pub(super) next: u32,
    pub(super) tasks: Vec<Task>,
    // Read the old ledger once. Only the task mark survives the next save.
    #[serde(default, skip_serializing)]
    pub(super) pending_heads: std::collections::BTreeMap<String, Vec<(PathBuf, String)>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) places: std::collections::BTreeMap<PathBuf, Place>,
    /// The places the core has seen with a remote on a host (`Ledger::see_host`). The core's own memory, in its home:
    /// never read from the repository, and no request clears it. Such a place never merges locally by the rules again.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(super) hosted: std::collections::BTreeSet<PathBuf>,
    /// Durable wakes committed atomically with item mutations; drained on delivery and surviving restart (K10; §3.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) owed: Vec<OwedWake>,
    /// One last-take record per builder session; cleared when the session is removed.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) take_state: std::collections::BTreeMap<String, TakeState>,
    /// The places of this file were seeded once (`Ledger::read`). Every file with a place, a task or a hosted mark this
    /// build writes has it, so an older version that reads the file never marks a place `classic` again. A file with none
    /// of them has nothing to seed and is written without it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) classic_migrated: bool,
    /// ORCH-2 Phase 3 (O2-11): existing places from Phase 2 ledgers (`classic_migrated: true`) were seeded with
    /// `seats: "ask"` once before the new-place default flip (`seats: "auto"`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) defaults_v3_migrated: bool,
}

/// A task as a reader gets it: the record, and what the core worked out now.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "LedgerView"))]
pub struct View {
    #[serde(flatten)]
    pub task: Task,
    /// `needs` (a seat waits for the user), `working`, `review` (a reviewer runs, or the files changed after the
    /// review), `changes` (the review asked for changes), `approved` (the review passed and nothing changed since),
    /// `merge` (approved, and the user said yes to merging these files), `asked` (no seat works and one of its room asks
    /// is open), `idle`, or how it closed.
    pub state: String,
    /// A review exists and the worktrees are no longer at its revision.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// The seats whose session runs now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live: Vec<String>,
    /// Open room asks of its seats, as "from → to: words".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<String>,
    /// The seats (session ids) with an open ask: they wait for the answer, also while their turn runs the wait. The
    /// window reads the state from the seats again with it (look 1117 v11 B N11-S2-3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asking: Vec<String>,
    /// Ticket 1055 rule 2: a seat that does not write runs its role's own model, so the floor of its Builder's level
    /// could not apply. One plain line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_row: Option<String>,
    /// Ticket 1081: each seat's last activity (ms), for "N min ago".
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub seen: std::collections::BTreeMap<String, u64>,
    /// Ticket 1081: what waits on the lead: `review` (a done report newer than the last review, no seat at work) or
    /// `merge` (approved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<String>,
    /// Ticket 1095: the task's work package, read for `show` and the package verbs only (its own file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<package::Package>,
    /// Where the last writer stopped (`resume`), read for `show` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_point: Option<String>,
    /// Ticket 1120: each seat's account label (session id to label); a seat on its lead's own default is not listed.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub accounts: std::collections::BTreeMap<String, String>,
    /// The tasks of `after` that have not landed (`blockers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<Blocker>,
    /// How many open tasks wait for this one.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub waiters: usize,
    /// A task it waits for was dropped: what the user is asked (the state is then `needs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<String>,
    /// A seat that writes sat on it before it waited: `started before "<title>" landed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early: Option<String>,
    /// Derived M2 Work Item status (`planned`, `working`, `review`, `waiting`, `needs_you`, `done`, `dropped`; §3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// One-line explanation for `status` (§3.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Who acts next (`owner`, `external`, `writer`, `coordinator`, `none`; §2.5, §3.7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_actor: Option<String>,
    /// What it waits for, one word: `owner`, `lead`, `writer`, `reviewer`, `task`, `event`; `none` once closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<String>,
    /// Seats collapsed by `follows` retry/failover lineage (`links::workers`; §3.1, §3.7).
    #[serde(default)]
    pub workers: Vec<links::Worker>,
    /// Open-work close-guard blockers currently active on this item (§3.5, §3.7 `task show --json`). Empty: none.
    /// Absent: not looked for, as in every list, because it runs git in each of the item's worktrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_work: Option<Vec<close::OpenWork>>,
    /// One-line confirmation note when the owner closes an item with open work (§3.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_warning: Option<String>,
}
fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}
