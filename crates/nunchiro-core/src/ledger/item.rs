//! The ledger's data types: tasks, seats, reviews, places, the on-disk record, and read views.
use super::defaults::{budget_default, card, is_budget_default, is_card, is_on, on};
use super::package;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Task {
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seats: Vec<Seat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<Told>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// Slice h: lessons its seats proposed, at most `LEARNED_KEPT`. They are no notes: the user's yes on the merge
    /// card copies one to `notes.json`; a dropped task's lessons go with it.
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
}

/// Slice i: what a place (a project, or Home) decided for the work done in it. A role carries neither: the same
/// Builder asks before each edit in one project and edits freely in another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Place {
    /// The way of working: `solo` (build only), `team` (build, then a fresh review), `strict` (team plus a security
    /// review). The guide's `levels.md`.
    pub way: String,
    /// What a seat that writes may do without asking: `ask` (every edit and command asks the user) or `edits` (it
    /// edits files in its worktree without asking; commands still ask).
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
    /// The session that coordinates this place (`task coordinator <session>`), the user's choice alone. Absent: the
    /// place's lead bot, when it has one, coordinates (places from before the setting read so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator: Option<String>,
    /// The name of the coordinator session that closed, until the user names another (the window says so).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordinator_gone: Option<String>,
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
    /// Coordinator turns before a fresh session takes over with a checked handoff, one of `TURN_BUDGETS`; 0 is none.
    /// Read through `Ledger::coordinator_turn_budget`.
    #[serde(default = "budget_default", skip_serializing_if = "is_budget_default")]
    pub turn_budget: u32,
    /// Percent of its context at which a coordinator hands over the same way (`turnover::CONTEXT_HANDOVERS`; 0 off).
    #[serde(
        default = "crate::team::turnover::context_default",
        skip_serializing_if = "crate::team::turnover::is_context_default"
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
}

#[derive(Serialize, Deserialize)]
pub(super) struct Stored {
    pub(super) version: u32,
    pub(super) next: u32,
    pub(super) tasks: Vec<Task>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) places: std::collections::BTreeMap<PathBuf, Place>,
    /// The places the core has seen with a remote on a host (`Ledger::see_host`). The core's own memory, in its home:
    /// never read from the repository, and no request clears it. Such a place never merges locally by the rules again.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(super) hosted: std::collections::BTreeSet<PathBuf>,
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
}
fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}
