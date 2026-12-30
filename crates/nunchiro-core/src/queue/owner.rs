//! v1a-23: owner items: what a session asks the owner to do, and the queue's owner and Outbox calls.
use super::*;
use crate::hands::lease::lease_sentence as mac_lease_sentence;
use crate::hands::signin::card_text;

/// Details for a 1-click model adoption card proposed via `ConfigProposal::ModelAdopt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ModelAdoptAsk {
    pub role: String,
    pub harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_model: Option<String>,
    pub model: String,
}

/// v1a-23: what an owner item asks the owner to do, with what the core saw when the session asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OwnerAsk {
    SkillInstall {
        name: String,
        bundle: String,
        source: PathBuf,
        expected: String,
        findings: Vec<String>,
        ceiling: String,
    },
    ConfigChange {
        before: nunchiro_wire::staffing::Style,
        after: nunchiro_wire::staffing::Style,
        why: String,
        expected: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_adopt: Option<ModelAdoptAsk>,
    },
    /// Approve a widget or integration source folder at the hash shown when it was asked.
    Approval {
        subject: crate::approval::SubjectKind,
        name: String,
        level: crate::approval::Level,
        hash: String,
    },
    /// Turn the verified-yes option (`permission_answers`) on for this canonical project.
    PermissionAnswers { project: PathBuf },
    /// Owner 2026-11-25: turn "Leads may use any of my accounts" on (`accounts::LEADS_ANY`), asked by a session.
    LeadAccounts,
    /// Ticket 259: approve the repo setup script of this new worktree at the hash read when it was made.
    Setup { path: PathBuf, hash: String },
    /// Needs 225: spend one Codex reset ticket of this account (`folder` `None` = "Your own"; `account` its label)
    /// for the asking session, which gave `reason` (cleaned and capped by `codex_reset`).
    CodexReset {
        folder: Option<PathBuf>,
        account: String,
        reason: String,
    },
    /// A lead asks the owner to merge the exact commits in `revision`. The owner can keep up to two
    /// proposed lessons (`learned`) as notes before approving. Stored with those that stand on the task; the snapshot
    /// adds the newest two that wait, each with its `id`. Older cards may omit `reason`.
    /// On an ordinary card, `reviewed` means a reviewer passed the revision, `proved` means the core
    /// verified it with the judge, and `manual` means it was neither reviewed nor verified.
    /// A fallback card asks because the destination has no judge (`no_judge` after review or
    /// `proved_no_judge` after core proof) or the hosted remote is gone (`host_gone` after review or
    /// `proved_host_gone` after core proof).
    Merge {
        task: String,
        title: String,
        place: PathBuf,
        revision: String,
        #[serde(default)]
        learned: Vec<crate::ledger::Lesson>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Home view change 4 (11-17): the Home lead asks to give a project's lead a goal. Nothing reaches the project
    /// until the user's yes: then the core writes it into that project's room and wakes its lead (`lead`, a teammate
    /// id). `from` is the Home lead's name.
    Goal {
        place: PathBuf,
        lead: String,
        from: String,
        text: String,
    },
    /// Ticket 1004: the core's own card for a task that stalled (`ledger::Stall`): two check-ins of its seats in a
    /// row found nothing moved, or three in a row the same `error`. `seat` is the name of the seat that checked in
    /// last (the item's `session_id` is its session); `error` its error, when it had one. A no dismisses it; the
    /// core takes it away when the task moves again or closes.
    Stall {
        task: String,
        title: String,
        place: PathBuf,
        seat: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// Ticket 993: a lead proposes a schedule (`change` "add": `run` and `when` are what a yes adds) or a change to
    /// one (`change` "pause", "resume" or "remove" of entry `id`; `run` and `when` are that entry's, for the card).
    /// `line` is the card's one sentence ("Lister · Every day 9:00 PM · Light: sort the mail"). Nothing is stored in
    /// the schedules before the yes. `place` is where it was proposed, so the lead there hears the answer.
    /// Look 11-17 v8 (Home S2-B): `change` "failed" is the core's own card for entry `id` whose last run failed
    /// (`reason`, as the entry's `last.reason`; `place` is the entry's place): a yes runs it again now, a no dismisses
    /// the card. No session asked for it: the item's `session_id` is the entry's id.
    Schedule {
        change: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        run: crate::schedule::Run,
        when: crate::schedule::When,
        place: PathBuf,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Ticket 1002 lane 2: the Home lead stages one outward tool call (`nunchiro outbox stage`): `tool` is the exact
    /// tool name and `args` the exact arguments it will call with, every one of them shown on the card
    /// (`outbox::check`). `hash` is `approval::outward_call_hash(tool, args)`. A yes sets `yes_at`; 10 s later, not
    /// undone, the card leaves the owner list as approved to spend once (`Queue::outbox_spend`). The card's second
    /// button opens a new message or event from the same arguments instead. `source` is the lead's own word for what it
    /// answers; `new_domains` the recipient domains the user never said yes to; `from` the Home lead's name. Unanswered
    /// for 24 h, the card expires as No.
    Outward {
        tool: String,
        args: serde_json::Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        new_domains: Vec<String>,
        from: String,
        hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        yes_at: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lines: Vec<crate::outbox::Line>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect: Option<crate::outbox::Effect>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect_id: Option<String>,
    },
    /// Ticket 1003: a card about one open loop (`loops::Row`). `change` "add": the Home lead (`from`) heard a promise
    /// or a waiting-for item, and a yes keeps `row` (nothing is stored before it). "close": the lead says `row` is done
    /// (`why`: the reply it found), and a yes closes it. "overdue" is the core's own card for a row whose due date
    /// passed, raised once per row: a yes closes it, a no keeps it open and dismisses the card.
    Loop {
        change: String,
        row: crate::loops::Row,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        from: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// Ticket 1005: the core's own card for teammate `teammate`'s memory `file` (`MEMORY.md` or the shared `USER.md`),
    /// past the 6 KB its brief quotes when its seat started. A yes asks the seat (`name`) to tidy it; a no dismisses.
    /// `place` is the teammate's place (the Home folder for a Home teammate).
    Tidy {
        teammate: String,
        name: String,
        file: String,
        place: PathBuf,
    },
    /// Night tidy (team/memory/tidy.rs): the bots whose tidy or proposals wait for the owner's look, in the Chief's
    /// chat (each bot's own without a Chief). The lines are read with `memory_tidy`; Apply goes through it too.
    NightTidy { bots: Vec<String>, place: PathBuf },
    /// Ticket 1113: an owner-only request to close one foreign session.
    SessionClose {
        #[serde(default)]
        from: String,
        target: String,
        label: String,
        place: PathBuf,
        why: String,
    },
    /// A project's lead proposes a trigger (`line` says it). Nothing is added before the yes, which adds it, asking
    /// first, in the lead's `place`.
    Trigger {
        name: String,
        on: crate::schedule::triggers::Source,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        github: Option<crate::schedule::triggers::Github>,
        run: crate::schedule::Run,
        line: String,
        place: PathBuf,
    },
    /// The place's playbook.toml changed outside Settings (`playbook::edited`). The old rules hold until the yes, which
    /// sets the rules of `text` (the file as the card read it). `changes` says what it changes, or why it does not
    /// read; a no writes the file back from the rules in force.
    Playbook {
        place: PathBuf,
        text: String,
        /// `playbook::hash` of `text`: the yes applies these bytes only while the file still holds them.
        #[serde(default)]
        hash: String,
        changes: String,
        /// Every change, full values (`changes` is the card's bounded line of them).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        full: Vec<String>,
        /// `changes` hides or cuts some of `full`: the window offers Apply only after "Review all changes".
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unreadable: bool,
    },
    /// The coordinator proposes the place's roadmap (project_notes.rs): `text`, one `N. Title · status` a line. The yes
    /// writes `.nunchiro/notes/roadmap.md`; a no leaves it as it is.
    Roadmap { place: PathBuf, text: String },
    /// Design first (project_notes.rs): the coordinator's one question at a time. The answer (an option, by index) goes
    /// to the project's decisions with "your card" as its source and to the coordinator; "Tell me more" (a deny with
    /// words) goes to the coordinator only.
    Design {
        place: PathBuf,
        question: String,
        options: Vec<String>,
    },
    /// A goal run with no judge: the coordinator said done, and only the user's yes ends the run it read (`at`,
    /// `started`). A no leaves the run going.
    GoalEnd {
        place: PathBuf,
        goal: String,
        at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started: Option<u64>,
    },
    /// A bot (`from`) offers a new bot for work it saw come back (`why`). Nothing is made before the yes, which makes
    /// the bot in the offering bot's `place` (`team::Team::make`).
    Bot {
        name: String,
        job: String,
        why: String,
        from: String,
        place: PathBuf,
    },
    /// M2 §3.1 (`task ask`): an agent's question on a Work Item that raises one Decision item for the owner.
    ItemAsk {
        /// Conversation means captured clean. Older cards have no capture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<crate::team::Source>,
        task: String,
        title: String,
        place: PathBuf,
        ask_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        options: Vec<String>,
        by: String,
    },
    /// One-time migration card for existing installs whose agent spaces default to the shared built-in store.
    SealAgentBrowser,
    /// A bot proposes a custom portrait (staged image or closed drawn words) for a bot.
    /// Nothing is written to `team/<bot>/face.{png,json}` before the owner's yes.
    FaceOffer {
        bot: String,
        bot_name: String,
        from: String,
        place: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extra: Option<String>,
    },
    /// A proposed diff (or measured-regression revert) for a managed skill's `SKILL.md` (`team/skills.rs`).
    /// Nothing is written to the live skill until the owner approves on this card; apply enforces CAS on `base`.
    SkillDiff {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        next: String,
        hunks: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        outside: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        revert: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        staged: String,
    },
    /// Declarative bot template install card: nothing is written before the owner answers Yes on this Mac card.
    Install {
        key: String,
        name: String,
        job: String,
        /// Written as a word that an older core knows: one it does not know makes it refuse all of queue.json.
        #[serde(serialize_with = "crate::templates::old_group_word")]
        #[cfg_attr(test, schemars(with = "String"))]
        group: crate::templates::TemplateGroup,
        /// The group as it is; none on a card that waits since before the six subjects.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<crate::templates::TemplateGroup>,
        place: PathBuf,
        hash: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_dir: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        parts: Vec<crate::templates::InstallPart>,
        reach: crate::caps::Reach,
        #[serde(default)]
        staged_by_owner: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        staged_by_label: Option<String>,
        #[serde(default)]
        details: crate::templates::InstallDetails,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        imported: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        dropped: Vec<String>,
    },
    /// A witnessed Step (`browser::step`): the app saw that the seat's `verb` in its browser `space` would commit
    /// (send, post, delete, confirm) and pressed nothing. What the card shows was read from the live page by the app,
    /// never taken from the agent: the control's `label`, up to 20 plain `fields` (no password, no payment field), the
    /// page `url`, a PNG crop (`shot`, its SHA-256 under the core's `browser-steps/`) and the page's `state` hash. The
    /// agent's own line is `note`, shown apart. A yes lets the same verb run once while `state` still matches.
    Step {
        space: String,
        verb: crate::browser::Verb,
        label: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fields: Vec<crate::browser::step::Field>,
        url: String,
        shot: String,
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hands: Option<crate::hands::step::HandsStepWitness>,
    },
    /// A Lease (`browser::step` or `hands::lease`): non-commit acting on `host` (or a Mac app when `hands` is set);
    /// the card says the core's own sentence. `note` is the agent's line.
    Lease {
        space: String,
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hands: Option<crate::hands::step::HandsLeaseTarget>,
    },
    /// The owner's hand is on the real page or Mac app (`reason` pay: a control that can move money). No yes exists
    /// for it on any surface; the card is a row the owner closes. `link` is the page's https address only (no query,
    /// no fragment), and only when its host is on the bound profile's list, for a paired phone to open in its browser.
    Handoff {
        space: String,
        reason: crate::browser::step::HandoffReason,
        label: String,
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hands: Option<crate::hands::step::HandsLeaseTarget>,
    },
    /// The owner does one thing in a lent Mac app by hand, such as a sign-in (`hands::signin`). `place` is what Nunchiro
    /// itself read of the app and its page, never what the agent says; `note` is the agent's line, shown apart. A kind of
    /// its own, so that an older core sets the card aside and keeps the rest of its store.
    HandsHandoff {
        space: String,
        /// One of `hands::signin::KINDS`.
        kind: String,
        place: nunchiro_vocab::VerifiedPlace,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// A session asks for a saved password or a one-time code in one field of a lent Mac app (`hands::fill`). `place` and
    /// `field` are what Nunchiro read. It has no plain Yes: the window names the sign-in the owner picked.
    HandsFill {
        space: String,
        kind: nunchiro_vocab::FillKind,
        place: nunchiro_vocab::VerifiedPlace,
        /// What the app calls the field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        /// The field shows what is in it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        plain: bool,
        /// Names the one field this card is for.
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// A session proposes a machine policy change (`nunchiro machines propose`).
    /// Nothing is written until the owner approves this card; the reason is shown apart.
    MachinePolicy {
        target: crate::machines::meta::MetaTarget,
        patch: crate::machines::policy::PolicyPatch,
        reason: String,
        summary: String,
        from: String,
        place: PathBuf,
    },
    /// The core's own card for an outward action whose result it never saw (a crash or a timeout in the middle of it):
    /// a yes says that it happened, a no that it did not, as `nunchiro life reconcile` does. Until then the same `target`
    /// waits. `at` is when the action was sent off. Both answers settle, so both come from the card only (`confirmed`).
    EffectUnknown {
        effect_id: String,
        op: String,
        target: String,
        at: u64,
    },
    /// A kind this build does not know: a newer core's, read by an older CLI or window. Never stored (the store sets
    /// such an item aside on load, `OWNER_KINDS`), never answered with a yes: it reads as "answer this on a supported
    /// Mac", so a reader keeps the rest of the snapshot instead of failing on it.
    #[serde(other)]
    #[cfg_attr(test, schemars(skip))]
    Unknown,
}
/// What `Queue::ask_owner_as` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) id: String,
    pub(crate) how: AskedHow,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AskedHow {
    Created,
    /// The same card already waits.
    Reused,
    /// The new card took the place of these.
    Replaced(Vec<String>),
}
impl OwnerAsk {
    pub(crate) fn merge_title<'a>(reason: Option<&str>, title: &'a str) -> &'a str {
        if matches!(reason, None | Some("manual")) {
            title
                .strip_prefix("Not reviewed. Not verified. ")
                .unwrap_or(title)
        } else {
            title
        }
    }

    /// Older cards used the route reason alone, or a warning in the Manual title.
    pub(crate) fn merge_evidence(reason: Option<&str>, title: &str) -> &'static str {
        match reason {
            Some("manual") => "not reviewed, not verified",
            Some("proved" | "proved_host_gone" | "proved_no_judge") => "verified",
            None if title.starts_with("Not reviewed. Not verified. ") => {
                "not reviewed, not verified"
            }
            _ => "reviewed",
        }
    }

    /// Whether this kind's yes may come from outside its card (the answer strip, a tree row, a key), where one cut
    /// line is all the user saw. Every kind not named here, and a kind added later, takes its yes only with
    /// `confirmed` (`Sessions::answer`): the card shows all of what the yes applies and its request says so.
    /// Named: the two setting asks, which have no card and say the core's own sentence; the memory tidy and the
    /// Codex reset, whose yes applies no text an agent wrote; and the kinds the answer op never approves (a widget,
    /// a source and a setup script go through the permission sheet, a night tidy through `memory_tidy`), which keep
    /// their own refusals.
    pub(crate) fn yes_off_card(&self) -> bool {
        matches!(
            self,
            OwnerAsk::PermissionAnswers { .. }
                | OwnerAsk::LeadAccounts
                | OwnerAsk::SealAgentBrowser
                | OwnerAsk::CodexReset { .. }
                | OwnerAsk::Approval { .. }
                | OwnerAsk::Setup { .. }
                | OwnerAsk::NightTidy { .. }
        )
    }
    /// Whether `v0.1.0` (`b2cccee3b`) defines this `OwnerAsk` variant and can deserialize it in a
    /// typed `Reply::Snapshot` (`v0.1.0` had no `#[serde(other)] Unknown`). Exhaustive so every
    /// newly added variant must be classified explicitly as `false`.
    pub(crate) fn known_in_v010(&self) -> bool {
        match self {
            OwnerAsk::Approval { .. }
            | OwnerAsk::PermissionAnswers { .. }
            | OwnerAsk::LeadAccounts
            | OwnerAsk::Setup { .. }
            | OwnerAsk::CodexReset { .. }
            | OwnerAsk::Merge { .. }
            | OwnerAsk::Goal { .. }
            | OwnerAsk::Stall { .. }
            | OwnerAsk::Schedule { .. }
            | OwnerAsk::Outward { .. }
            | OwnerAsk::Loop { .. }
            | OwnerAsk::Tidy { .. }
            | OwnerAsk::NightTidy { .. }
            | OwnerAsk::SessionClose { .. }
            | OwnerAsk::Trigger { .. }
            | OwnerAsk::Playbook { .. }
            | OwnerAsk::Roadmap { .. }
            | OwnerAsk::Design { .. }
            | OwnerAsk::GoalEnd { .. }
            | OwnerAsk::Bot { .. } => true,
            OwnerAsk::ItemAsk { .. }
            | OwnerAsk::SealAgentBrowser
            | OwnerAsk::FaceOffer { .. }
            | OwnerAsk::SkillInstall { .. }
            | OwnerAsk::ConfigChange { .. }
            | OwnerAsk::SkillDiff { .. }
            | OwnerAsk::Install { .. }
            | OwnerAsk::Step { .. }
            | OwnerAsk::Lease { .. }
            | OwnerAsk::Handoff { .. }
            | OwnerAsk::HandsHandoff { .. }
            | OwnerAsk::HandsFill { .. }
            | OwnerAsk::MachinePolicy { .. }
            | OwnerAsk::EffectUnknown { .. }
            | OwnerAsk::Unknown => false,
        }
    }
}
/// The sentence an owner item says, from what it asks.
fn owner_text(ask: &OwnerAsk) -> String {
    match ask {
        OwnerAsk::Approval {
            subject,
            name,
            level,
            ..
        } => match crate::plugins::split(name) {
            // "approve plugin quiet-hours", not "approve widget plugin:quiet-hours for read"
            Some((id, _)) => format!("approve plugin {id}"),
            None => format!(
                "approve {} {name} for {}",
                subject.label(),
                format!("{level:?}").to_lowercase()
            ),
        },
        OwnerAsk::Setup { path, .. } => {
            format!("approve the setup script of worktree {}", path.display())
        }
        OwnerAsk::PermissionAnswers { project } => format!(
            "turn on verified yes (answer permission prompts with allow once) for {}",
            project.display()
        ),
        OwnerAsk::LeadAccounts => {
            "let your team leads start sessions on any of your accounts and move themselves \
             (each start or move is a line in the room)"
                .into()
        }
        OwnerAsk::CodexReset {
            account, reason, ..
        } => format!("use one Codex reset ticket of {account}: {reason}"),
        OwnerAsk::Goal {
            place, from, text, ..
        } => format!(
            "{from} wants to give {}'s lead this goal: {text}",
            place
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ),
        OwnerAsk::Schedule {
            change,
            line,
            reason,
            ..
        } if change == "failed" => format!(
            "run the schedule again (it failed: {}): {line}",
            reason.as_deref().unwrap_or("no reason given")
        ),
        OwnerAsk::Schedule { change, line, .. } => format!("{change} the schedule: {line}"),
        OwnerAsk::Outward { tool, args, .. } => {
            let shown = crate::outbox::check(tool, args).unwrap_or_default();
            let words: String = crate::outbox::words(&shown).chars().take(1000).collect();
            format!("let the Home lead make {words}")
        }
        OwnerAsk::Merge {
            task,
            title,
            revision,
            reason,
            ..
        } => format!(
            "merge task {task} ({}), {} at {}{}",
            OwnerAsk::merge_title(reason.as_deref(), title),
            OwnerAsk::merge_evidence(reason.as_deref(), title),
            revision.chars().take(7).collect::<String>(),
            match reason.as_deref() {
                Some("no_judge" | "proved_no_judge") => MERGE_NO_JUDGE,
                Some("host_gone" | "proved_host_gone") => MERGE_HOST_GONE,
                _ => "",
            }
        ),
        OwnerAsk::Stall {
            task,
            title,
            seat,
            error,
            ..
        } => match error {
            Some(error) => {
                format!("task {task} ({title}) is stuck: {seat} stopped on: {error}")
            }
            None => format!(
                "task {task} ({title}) is stuck: nothing changed in the last two check-ins of {seat}"
            ),
        },
        OwnerAsk::EffectUnknown { .. } => effect_unknown_text(ask),
        OwnerAsk::SkillInstall { name, .. } => format!("Install skill {name}?"),
        OwnerAsk::ConfigChange {
            model_adopt: Some(m),
            ..
        } => format!("Adopt {} ({}) for {}?", m.model, m.harness, m.role),
        OwnerAsk::ConfigChange {
            model_adopt: None, ..
        } => "Change staffing style?".into(),
        _ => owner_text_more(ask),
    }
}

/// What an owner ask of a kind this build does not know says (`OwnerAsk::Unknown`).
pub const UNKNOWN_ASK: &str =
    "Answer this on a supported Mac: this version does not know this kind of ask.";
/// Why a merge card is asked though the merge rule does not ask, and how to set a judge.
const MERGE_NO_JUDGE: &str = " (\"Ask me before a merge\" does not ask here, but no test command is set for this place, so the merge still asks you; set one with `nunchiro task judge \"<command>\" --project DIR` or as \"Test command\" in Settings > Projects > Lead and rules)";
/// Why a merge card is asked though the merge rule does not ask: the project's remote on a host is gone.
const MERGE_HOST_GONE: &str = " (\"Ask me before a merge\" does not ask here, but this project's remote on a host is gone, so the merge asks you: its way into main was a pull request)";

/// `owner_text`'s other kinds.
fn owner_text_more(ask: &OwnerAsk) -> String {
    match ask {
        OwnerAsk::Loop { change, row, .. } => {
            let words = crate::loops::words(row);
            match change.as_str() {
                "add" => format!("keep this open loop: {words}"),
                "close" => format!("close this open loop: {words}"),
                _ => format!("overdue: {words}"),
            }
        }
        OwnerAsk::SessionClose {
            label, place, why, ..
        } => format!(
            "Close {label} · {}: {why}",
            place.file_name().unwrap_or_default().to_string_lossy()
        ),
        OwnerAsk::Bot {
            name,
            job,
            why,
            from,
            ..
        } => format!("{from} offers a new bot, {name} ({job}): {why}"),
        OwnerAsk::FaceOffer { bot_name, from, .. } => {
            format!("{from} offers a custom portrait for {bot_name}")
        }
        OwnerAsk::NightTidy { bots, .. } => night_tidy_text(bots.len()),
        OwnerAsk::Trigger { line, .. } => format!("add the trigger: {line}"),
        OwnerAsk::Playbook {
            place,
            changes,
            unreadable,
            ..
        } => {
            let name = place.file_name().unwrap_or_default().to_string_lossy();
            if *unreadable {
                format!(
                    "{name}'s playbook.toml was changed outside Settings and does not read ({changes}); the old rules hold. Write it back from your rules?"
                )
            } else {
                format!(
                    "{name}'s playbook.toml was changed outside Settings: {changes}. Apply? Until you say yes the old rules hold."
                )
            }
        }
        OwnerAsk::GoalEnd { place, goal, .. } => format!(
            "The coordinator says the goal run of {} is done (\"{goal}\"). No test command is set for it: end the run?",
            place.file_name().unwrap_or_default().to_string_lossy()
        ),
        OwnerAsk::Tidy { name, file, .. } => format!(
            "{name}'s {file} is over the 6 KB its brief quotes, so the rest does not reach {name}: let {name} tidy it?"
        ),
        OwnerAsk::Roadmap { .. } | OwnerAsk::Design { .. } => crate::project_notes::card_text(ask),
        OwnerAsk::ItemAsk {
            task, title, text, ..
        } => format!("{}: {text}", item_name(task, title)),
        OwnerAsk::SealAgentBrowser => "Agent browsers share your logins today. Seal them?".into(),
        OwnerAsk::SkillDiff { name, revert, .. } => {
            if *revert {
                format!("Revert skill {name} to its saved backup?")
            } else {
                format!("Apply proposed diff to skill {name}?")
            }
        }
        OwnerAsk::Install {
            name,
            job,
            imported,
            ..
        } => {
            if *imported {
                format!("Import bot {name} from SOUL.md ({job})?")
            } else {
                format!("Install template {name} ({job})?")
            }
        }
        // The core's words only: other agents read this text, so the page's label stays in the card's evidence.
        OwnerAsk::Step { verb, hands, .. } => match hands {
            Some(h) => crate::hands::step::step_text(h),
            None => format!(
                "let the bot {} on this page",
                crate::browser::step::verb_words(verb)
            ),
        },
        OwnerAsk::Lease { host, hands, .. } => match hands {
            Some(h) => format!("let the bot {}", mac_lease_sentence(h, h.profile)),
            None => format!("let the bot {}", crate::browser::step::lease_sentence(host)),
        },
        OwnerAsk::Handoff { host, hands, .. } => match hands {
            Some(h) => format!(
                "pay by hand in {}: the bot reached a payment control and pressed nothing",
                h.display_name()
            ),
            None => format!("pay by hand on {host}: the bot reached a payment and pressed nothing"),
        },
        OwnerAsk::HandsHandoff { kind, place, .. } => card_text(kind, &place.app_name),
        OwnerAsk::HandsFill { kind, place, .. } => crate::hands::fill::card_text(*kind, place),
        OwnerAsk::MachinePolicy { from, summary, .. } => {
            format!("{from} proposes a machine policy change: {summary}")
        }
        OwnerAsk::Unknown => UNKNOWN_ASK.into(),
        _ => unreachable!("owner_text says the other kinds"),
    }
}
fn effect_unknown_text(ask: &OwnerAsk) -> String {
    let OwnerAsk::EffectUnknown {
        effect_id,
        op,
        target,
        ..
    } = ask
    else {
        return String::new();
    };
    format!("say whether {op} on {target} happened: its result is unknown ({effect_id})")
}
/// Ticket 1002 lane 2: every `OwnerAsk` tag this core reads. A stored owner item of another tag (a newer core's kind)
/// is left out at load, so a downgrade keeps the rest of the store.
pub(super) const OWNER_KINDS: &[&str] = &[
    "approval",
    "permission_answers",
    "setup",
    "codex_reset",
    "merge",
    // "role": retired (m5 F2). A stored role proposal card is set aside on load, kept on disk and never shown.
    "goal",
    "schedule",
    "outward",
    // Ticket 1004 (fable/w31-stall) adds `OwnerAsk::Stall`; listed early so whichever lands second shows stall cards.
    "stall",
    "loop",          // ticket 1003
    "tidy",          // ticket 1005
    "session_close", // ticket 1113
    "bot",
    "roadmap",
    "design",
    "night_tidy", // bot memory night tidy
    "trigger",
    "playbook",
    "goal_end",
    "item_ask",
    "seal_agent_browser",
    "face_offer",
    "skill_install",
    "config_change",
    "skill_diff",
    "install",
    "step",
    "lease",
    "handoff",
    "hands_handoff",
    "hands_fill",
    "machine_policy",
    "effect_unknown",
    // "budget": retired (Q6). Pending budget cards are retired on load and reported once in the Digest.
];

pub(super) fn item_name(task: &str, title: &str) -> String {
    match task {
        "" => title.into(),
        _ => format!("Task {task} ({title})"),
    }
}

fn same_item_ask((task, id): (&str, &str), (t, a): (&str, &str)) -> bool {
    let alone = [id, a]
        .iter()
        .any(|id| id.starts_with(crate::room::LEAD_FIRST));
    task == t && (!alone || id == a)
}

fn same_owner_ask(i: &Decision, ask: &OwnerAsk, session: &str) -> bool {
    match (&i.owner, ask) {
        (Some(OwnerAsk::ConfigChange { .. }), OwnerAsk::ConfigChange { .. }) => {
            i.session_id == session
        }
        (
            Some(OwnerAsk::Approval { subject, name, .. }),
            OwnerAsk::Approval {
                subject: s,
                name: n,
                ..
            },
        ) => subject == s && name == n,
        (
            Some(OwnerAsk::PermissionAnswers { project }),
            OwnerAsk::PermissionAnswers { project: p },
        ) => project == p,
        (Some(OwnerAsk::LeadAccounts), OwnerAsk::LeadAccounts)
        | (Some(OwnerAsk::SealAgentBrowser), OwnerAsk::SealAgentBrowser) => true,
        (Some(OwnerAsk::Setup { path, .. }), OwnerAsk::Setup { path: p, .. }) => path == p,
        (Some(OwnerAsk::CodexReset { folder, .. }), OwnerAsk::CodexReset { folder: f, .. }) => {
            i.session_id == session && folder == f
        }
        (Some(OwnerAsk::Merge { task, .. }), OwnerAsk::Merge { task: t, .. })
        | (Some(OwnerAsk::Stall { task, .. }), OwnerAsk::Stall { task: t, .. }) => task == t,
        (
            Some(OwnerAsk::ItemAsk { task, ask_id, .. }),
            OwnerAsk::ItemAsk {
                task: t, ask_id: a, ..
            },
        ) => same_item_ask((task, ask_id), (t, a)),
        (Some(OwnerAsk::Goal { place, .. }), OwnerAsk::Goal { place: p, .. }) => place == p,
        (Some(OwnerAsk::Outward { hash, .. }), OwnerAsk::Outward { hash: h, .. }) => {
            i.session_id == session && hash == h
        }
        (
            Some(OwnerAsk::Schedule {
                id,
                run,
                when,
                change,
                reason,
                ..
            }),
            OwnerAsk::Schedule {
                id: i,
                run: r,
                when: w,
                change: c,
                reason: why,
                ..
            },
        ) => {
            id == i
                && (change == "failed") == (c == "failed")
                && (change != "trigger" || reason == why)
                && (id.is_some() || (run.teammate == r.teammate && when == w))
        }
        (
            Some(OwnerAsk::Loop { change, row, .. }),
            OwnerAsk::Loop {
                change: c, row: r, ..
            },
        ) => {
            change == c
                && if c == "add" {
                    crate::loops::same(row, r)
                } else {
                    row.id == r.id
                }
        }
        (Some(a), b) if once_per_place(a).is_some() => once_per_place(a) == once_per_place(b),
        (
            Some(OwnerAsk::Trigger { name, place, .. }),
            OwnerAsk::Trigger {
                name: n, place: p, ..
            },
        ) => place == p && name == n,
        (
            Some(OwnerAsk::Bot { name, place, .. }),
            OwnerAsk::Bot {
                name: n, place: p, ..
            },
        ) => place == p && name.to_lowercase() == n.to_lowercase(),
        (Some(OwnerAsk::FaceOffer { bot, .. }), OwnerAsk::FaceOffer { bot: b, .. }) => bot == b,
        (Some(OwnerAsk::SessionClose { target, .. }), OwnerAsk::SessionClose { target: t, .. }) => {
            target == t
        }
        (
            Some(OwnerAsk::SkillDiff { name, revert, .. }),
            OwnerAsk::SkillDiff {
                name: n, revert: r, ..
            },
        ) => name == n && revert == r,
        (Some(a), b) => same_install_ask(a, b) || same_step_ask(a, b) || same_tidy_ask(a, b),
        _ => false,
    }
}

fn same_tidy_ask(a: &OwnerAsk, b: &OwnerAsk) -> bool {
    match (a, b) {
        (
            OwnerAsk::Tidy { teammate, file, .. },
            OwnerAsk::Tidy {
                teammate: m,
                file: f,
                ..
            },
        ) => teammate == m && file == f,
        _ => false,
    }
}

fn same_install_ask(a: &OwnerAsk, b: &OwnerAsk) -> bool {
    matches!(
        (a, b),
        (
            OwnerAsk::Install { key, place, staged_by_owner, source_dir, imported, .. },
            OwnerAsk::Install { key: k, place: p, staged_by_owner: o, source_dir: d, imported: imp, .. },
        ) if place == p && key == k && staged_by_owner == o && source_dir == d && imported == imp
    )
}

/// One Step, Lease, pay, or machine-policy card per subject: a newer one replaces it.
fn same_step_ask(a: &OwnerAsk, b: &OwnerAsk) -> bool {
    match (a, b) {
        (
            OwnerAsk::Step { space, hands, .. },
            OwnerAsk::Step {
                space: s, hands: h, ..
            },
        ) => {
            space == s
                && hands.as_ref().map(|x| x.bundle_id.to_ascii_lowercase())
                    == h.as_ref().map(|x| x.bundle_id.to_ascii_lowercase())
        }
        (
            OwnerAsk::Lease { space, hands, .. },
            OwnerAsk::Lease {
                space: s, hands: h, ..
            },
        )
        | (
            OwnerAsk::Handoff { space, hands, .. },
            OwnerAsk::Handoff {
                space: s, hands: h, ..
            },
        ) => {
            space == s
                && hands.as_ref().map(|x| x.bundle_id.to_ascii_lowercase())
                    == h.as_ref().map(|x| x.bundle_id.to_ascii_lowercase())
        }
        (
            OwnerAsk::HandsHandoff { space, place, .. },
            OwnerAsk::HandsHandoff {
                space: s, place: p, ..
            },
        )
        | (
            OwnerAsk::HandsFill { space, place, .. },
            OwnerAsk::HandsFill {
                space: s, place: p, ..
            },
        ) => space == s && place.bundle_id.eq_ignore_ascii_case(&p.bundle_id),
        (
            OwnerAsk::MachinePolicy { target, place, .. },
            OwnerAsk::MachinePolicy {
                target: t,
                place: p,
                ..
            },
        ) => target == t && place == p,
        (
            OwnerAsk::EffectUnknown { effect_id, .. },
            OwnerAsk::EffectUnknown { effect_id: e, .. },
        ) => effect_id == e,
        _ => false,
    }
}

fn owner_item(session: &str, ask: OwnerAsk) -> Result<Decision, String> {
    Ok(Decision {
        id: store::new_id()?,
        session_id: session.into(),
        scope: "owner".into(),
        kind: Kind::Owner,
        text: owner_text(&ask),
        choices: vec![],
        sources: BTreeSet::from(["owner".into()]),
        observed_at: now_ms(),
        actionable: true,
        reconciled: false,
        hook_event_id: None,
        screen_text: None,
        owner: Some(ask),
        risky: true,
        deny_note: false,
        allow_always: None,
        allow_scope: None,
        tool: None,
        outward: None,
        after_reading: None,
        terminal_only: false,
    })
}

pub(crate) fn card_fits(ask: &OwnerAsk) -> bool {
    owner_text(ask).len() <= super::OWNER_TEXT
}

impl Queue {
    /// The core home this queue is stored in.
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }
    // v1a-23: owner items. One per subject (a new hash replaces the old ask) or per project; never a session item,
    // so `decision` (the only lookup session callers reach) cannot find them.
    pub(crate) fn card_of_ask(&self, task: &str, ask: &str) -> Option<&str> {
        let mine = |i: &&Decision| matches!(&i.owner, Some(OwnerAsk::ItemAsk { task: t, ask_id, .. }) if t == task && ask_id == ask);
        self.disk.owner.iter().find(mine).map(|i| i.id.as_str())
    }
    pub fn owner_items(&self) -> Vec<Decision> {
        self.disk.owner.iter().map(|i| self.with_yes(i)).collect()
    }
    pub fn owner_decision(&self, id: &str) -> Option<Decision> {
        self.disk
            .owner
            .iter()
            .find(|i| i.id == id)
            .map(|i| self.with_yes(i))
    }
    /// Ticket 1002 lane 2: an Outbox card's `yes_at` is this core's memory, never the store's.
    fn with_yes(&self, i: &Decision) -> Decision {
        let mut i = i.clone();
        if let Some(OwnerAsk::Outward { yes_at, .. }) = &mut i.owner {
            *yes_at = self.outbox_yes.get(&i.id).copied();
        }
        i
    }
    pub fn ask_owner(&mut self, session: &str, ask: OwnerAsk) -> Result<String, String> {
        Ok(self.ask_owner_as(session, ask)?.id)
    }
    /// `ask_owner`, and what it did with the cards that were there: a card that holds something for its asker (a
    /// Hands Step holds one op) is paid for once and paid back once.
    pub(crate) fn ask_owner_as(&mut self, session: &str, ask: OwnerAsk) -> Result<Asked, String> {
        let same = |i: &Decision| same_owner_ask(i, &ask, session);
        if let Some(i) = self
            .disk
            .owner
            .iter()
            // Ticket 1002 lane 2: the same call staged again keeps its card, a yes on it included.
            .find(|i| {
                same(i)
                    && (i.owner.as_ref() == Some(&ask) || matches!(ask, OwnerAsk::Outward { .. }))
            })
        {
            return Ok(Asked {
                id: i.id.clone(),
                how: AskedHow::Reused,
            });
        }
        let old: Vec<String> = self
            .disk
            .owner
            .iter()
            .filter(|i| same(i))
            .map(|i| i.id.clone())
            .collect();
        let item = owner_item(session, ask.clone())?;
        let id = item.id.clone();
        self.change(|q| {
            q.disk.owner.retain(|i| !same(i));
            if q.disk.owner.len() >= OWNER_ITEMS {
                return Err("too many waiting owner items".into());
            }
            q.disk.owner.push(item);
            Ok(())
        })?;
        let how = if old.is_empty() {
            AskedHow::Created
        } else {
            AskedHow::Replaced(old)
        };
        Ok(Asked { id, how })
    }
    /// `ask_owner` for each of `asks` in one write, until the queue is full. One that it refuses holds back no other.
    pub(crate) fn ask_owners(&mut self, asks: Vec<(String, OwnerAsk)>) -> Result<(), String> {
        self.change(|q| {
            for (session, ask) in asks {
                if !store::valid_id(&session) || !card_fits(&ask) {
                    eprintln!("owner item of {session} refused");
                    continue;
                }
                q.disk.owner.retain(|i| !same_owner_ask(i, &ask, &session));
                if q.disk.owner.len() >= OWNER_ITEMS {
                    break;
                }
                q.disk.owner.push(owner_item(&session, ask)?);
            }
            Ok(())
        })
    }
    /// Ticket 1002 lane 2: drops the owner items `is` matches that were asked more than `max_age` ms before `now`, and
    /// returns them; a card with a yes waiting out its undo stays. Nothing is written when none is that old (the
    /// server's tick calls this each second).
    pub fn expire_owner(
        &mut self,
        now: u64,
        max_age: u64,
        is: impl Fn(&Decision) -> bool,
    ) -> Result<Vec<Decision>, String> {
        let yes = &self.outbox_yes;
        let old = |i: &Decision| {
            is(i) && !yes.contains_key(&i.id) && now.saturating_sub(i.observed_at) > max_age
        };
        let gone: Vec<Decision> = self.disk.owner.iter().filter(|i| old(i)).cloned().collect();
        if !gone.is_empty() {
            let ids: BTreeSet<String> = gone.iter().map(|i| i.id.clone()).collect();
            self.change(|q| {
                q.disk.owner.retain(|i| !ids.contains(&i.id));
                Ok(())
            })?;
            if sync_expired_outward_effects(&self.home, &gone, now) {
                let _ = self.purge_dead_effect_cards();
            }
        }
        Ok(gone)
    }
    /// Ticket 1002 lane 2: sets (`Some`) or clears (an undo) the user's yes on Outbox card `id`, in memory only.
    pub fn outbox_yes(&mut self, id: &str, at: Option<u64>) {
        match at {
            Some(at) if self.disk.owner.iter().any(|i| i.id == id) => {
                self.outbox_yes.insert(id.into(), at);
            }
            _ => {
                self.outbox_yes.remove(id);
            }
        }
    }
    /// Ticket 1002 lane 2: the Outbox cards whose yes is `undo` ms old leave the owner list and become approved (in
    /// memory), each spendable once by the session that staged it until `now + spend`, with `domains(card)`; returns
    /// them. Nothing is written when none is ripe.
    pub fn outbox_ripe(
        &mut self,
        now: u64,
        undo: u64,
        spend: u64,
        domains: impl Fn(&Decision) -> Vec<String>,
    ) -> Result<Vec<Decision>, String> {
        let ids: BTreeSet<String> = self
            .outbox_yes
            .iter()
            .filter(|(_, at)| now.saturating_sub(**at) >= undo)
            .map(|(id, _)| id.clone())
            .collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut gone: Vec<Decision> = self
            .disk
            .owner
            .iter()
            .filter(|i| ids.contains(&i.id))
            .map(|i| self.with_yes(i))
            .collect();
        self.change(|q| {
            q.disk.owner.retain(|i| !ids.contains(&i.id));
            Ok(())
        })?;
        self.outbox_yes.retain(|id, _| !ids.contains(id));
        for i in &gone {
            if let Some(OwnerAsk::Outward {
                tool,
                hash,
                args,
                effect_id,
                ..
            }) = &i.owner
            {
                let mail = crate::outbox::check(tool, args)
                    .ok()
                    .filter(|s| s.kind == "mail")
                    .map(|s| (s.to.join(", "), s.subject));
                self.outbox_approved.push(Approved {
                    mail,
                    id: i.id.clone(),
                    tool: tool.clone(),
                    hash: hash.clone(),
                    session: i.session_id.clone(),
                    until: now + spend,
                    domains: domains(i),
                    effect_id: effect_id.clone(),
                });
            }
        }
        if sync_ripe_outward_effects(&self.home, &gone, now) {
            let _ = self.purge_dead_effect_cards();
            let alive: BTreeSet<&str> =
                self.outbox_approved.iter().map(|a| a.id.as_str()).collect();
            gone.retain(|i| {
                !matches!(
                    &i.owner,
                    Some(OwnerAsk::Outward {
                        effect_id: Some(_),
                        ..
                    })
                ) || alive.contains(i.id.as_str())
            });
        }
        Ok(gone)
    }
    /// Returns `(outbox_id, approved_hash)` for an unspent, unexpired approved card matching
    /// `(session, tool, hash)` without spending it yet, so callers can mint an `OutwardPermit`
    /// bound to the exact card before consuming it in `outbox_spend_with_permit`.
    pub fn peek_outbox_approved(
        &self,
        session: &str,
        tool: &str,
        hash: &str,
        now: u64,
    ) -> Option<(String, String)> {
        self.outbox_approved
            .iter()
            .find(|a| {
                a.tool == tool
                    && a.session == session
                    && crate::schedule::same(&a.hash, hash)
                    && now < a.until
            })
            .map(|a| (a.id.clone(), a.hash.clone()))
    }
    /// Consumes a target-bound, owner-approved `OutwardPermit` (`OutwardSink::OutboxEmit`) and
    /// atomically spends the exact matching approved card (`target_id == card.id` and
    /// `payload_fingerprint == card.hash`).
    pub fn outbox_spend_with_permit(
        &mut self,
        session: &str,
        tool: &str,
        permit: nunchiro_safety::OutwardPermit,
        now: u64,
    ) -> Result<Approved, String> {
        if permit.approval() != nunchiro_safety::OutwardApproval::OwnerApproved {
            return Err(
                "outward_approval_required: outbox spend permit lacks owner approval".into(),
            );
        }
        let target = permit.consume();
        if target.sink != nunchiro_safety::OutwardSink::OutboxEmit {
            return Err("outward_sink_mismatch: outbox spend requires an OutboxEmit permit".into());
        }
        if target.target_id.trim().is_empty() || target.payload_fingerprint.trim().is_empty() {
            return Err("outward_target_mismatch: outbox spend permit target is empty".into());
        }
        let at = self
            .outbox_approved
            .iter()
            .position(|a| {
                a.id == target.target_id
                    && a.tool == tool
                    && a.session == session
                    && crate::schedule::same(&a.hash, &target.payload_fingerprint)
                    && now < a.until
            })
            .ok_or_else(|| {
                "no approved Outbox card of this session has exactly this call: it must not run"
                    .to_string()
            })?;
        Ok(self.outbox_approved.remove(at))
    }
    /// Ticket 1002 lane 2: spends, in one step, the approved card whose call is exactly `tool` with `hash` and that
    /// `session` staged: it is gone after this. `None`: no such card, another session's, or it lapsed.
    #[cfg(test)]
    pub fn outbox_spend(
        &mut self,
        session: &str,
        tool: &str,
        hash: &str,
        now: u64,
    ) -> Option<Approved> {
        let at = self.outbox_approved.iter().position(|a| {
            a.tool == tool
                && a.session == session
                && crate::schedule::same(&a.hash, hash)
                && now < a.until
        })?;
        Some(self.outbox_approved.remove(at))
    }
    /// Atomically spends the approved Outbox card linked to `effect_id` for `session`, `tool`,
    /// and `hash`. Refuses another session's effect or a lapsed/unapproved card.
    pub fn outbox_spend_for_effect(
        &mut self,
        session: &str,
        effect_id: &str,
        tool: &str,
        hash: &str,
        now: u64,
    ) -> Option<Approved> {
        let at = self.outbox_approved.iter().position(|a| {
            a.effect_id.as_deref() == Some(effect_id)
                && a.tool == tool
                && a.session == session
                && crate::schedule::same(&a.hash, hash)
                && now < a.until
        })?;
        Some(self.outbox_approved.remove(at))
    }
    /// Look v20 S1: card `id` is approved and not yet spent or lapsed.
    pub fn outbox_approved(&self, id: &str) -> bool {
        self.outbox_approved.iter().any(|a| a.id == id)
    }
    /// Ticket 1002 lane 2: drops and returns the approved cards not spent in time.
    pub fn outbox_lapsed(&mut self, now: u64) -> Vec<Approved> {
        let (gone, kept) = std::mem::take(&mut self.outbox_approved)
            .into_iter()
            .partition(|a| now >= a.until);
        self.outbox_approved = kept;
        if sync_lapsed_outward_effects(&self.home, &gone, now) {
            let _ = self.purge_dead_effect_cards();
        }
        gone
    }
    /// Returns `true` when any queued or approved Outbox card carries a linked `effect_id`.
    pub fn has_linked_outward_cards(&self) -> bool {
        self.disk.owner.iter().any(|i| {
            matches!(
                &i.owner,
                Some(OwnerAsk::Outward {
                    effect_id: Some(_),
                    ..
                })
            )
        }) || self.outbox_approved.iter().any(|a| a.effect_id.is_some())
    }
    /// Drops any queued or approved `OwnerAsk::Outward` card whose linked `effect_id` is no longer
    /// live (`Pending` / `UndoWindow` / `Ready`) in `EffectStore`. Returns the count of dropped
    /// queued cards.
    pub fn purge_dead_effect_cards(&mut self) -> Result<usize, String> {
        if !self.has_linked_outward_cards() {
            return Ok(0);
        }
        let live: BTreeSet<String> = match crate::outbox::effect::EffectStore::with_lock(
            &self.home,
            |s| {
                Ok(s.records()
                    .iter()
                    .filter(|r| r.state.is_live())
                    .map(|r| r.id.clone())
                    .collect())
            },
        ) {
            Ok(live) => live,
            Err(e) => {
                eprintln!(
                    "nunchiro-core: outbox effect store unreadable ({e}); skipping linked card purge"
                );
                return Ok(0);
            }
        };
        self.purge_effect_cards_not_in(&live)
    }
    /// Ticks `EffectStore` using wall time sampled inside the effect lock, then drops any queued
    /// or approved `OwnerAsk::Outward` card whose linked `effect_id` is no longer live.
    pub fn tick_and_purge_effect_cards(&mut self) -> Result<usize, String> {
        if !self.has_linked_outward_cards() {
            return Ok(0);
        }
        let live: BTreeSet<String> = match crate::outbox::effect::EffectStore::with_lock(
            &self.home,
            |s| {
                let _ = s.tick(now_ms());
                Ok(s.records()
                    .iter()
                    .filter(|r| r.state.is_live())
                    .map(|r| r.id.clone())
                    .collect())
            },
        ) {
            Ok(live) => live,
            Err(e) => {
                eprintln!(
                    "nunchiro-core: outbox effect store unreadable ({e}); skipping linked card purge"
                );
                return Ok(0);
            }
        };
        self.purge_effect_cards_not_in(&live)
    }
    /// Each tick: one card for each outward action whose result is unknown and unsettled, and none for a settled one, also
    /// when the command line settled it. The store is read again only when its file changed: a restart, a timeout, a
    /// press and `nunchiro life reconcile` each write it.
    pub(crate) fn sync_unknown_effects(&mut self) {
        use crate::outbox::effect::{EFFECTS_FILE, EffectStore};
        use std::os::unix::fs::MetadataExt;
        let seen = std::fs::symlink_metadata(self.home.join(EFFECTS_FILE))
            .ok()
            .map(|m| (m.ino(), m.mtime(), m.mtime_nsec(), m.len()));
        if seen == self.effects_seen {
            return;
        }
        match EffectStore::open(&self.home) {
            // Not all stored (the owner's list is full): the next tick tries again.
            Ok(store) if self.unknown_effect_cards(&store).is_err() => return,
            Ok(_) => {}
            Err(e) => eprintln!("outbox: actions with an unknown result not read: {e}"),
        }
        self.effects_seen = seen;
    }
    fn unknown_effect_cards(
        &mut self,
        store: &crate::outbox::effect::EffectStore,
    ) -> Result<(), String> {
        let open = |id: &str| store.unsettled().any(|r| r.id == id);
        let settled = |i: &Decision| matches!(&i.owner, Some(OwnerAsk::EffectUnknown { effect_id, .. }) if !open(effect_id));
        if self.disk.owner.iter().any(settled) {
            self.answer_owner(settled)?;
        }
        for r in store.unsettled() {
            let crate::outbox::effect::EffectState::Unknown { at, .. } = r.state else {
                continue;
            };
            self.ask_owner(
                "owner",
                OwnerAsk::EffectUnknown {
                    effect_id: r.id.clone(),
                    op: r.op.clone(),
                    target: r.resource.clone(),
                    at: r.started_at.unwrap_or(at),
                },
            )?;
        }
        Ok(())
    }
    fn purge_effect_cards_not_in(&mut self, live: &BTreeSet<String>) -> Result<usize, String> {
        self.outbox_approved
            .retain(|a| a.effect_id.as_deref().is_none_or(|eid| live.contains(eid)));
        let dead_ids: BTreeSet<String> = self
            .disk
            .owner
            .iter()
            .filter(|i| {
                matches!(
                    &i.owner,
                    Some(OwnerAsk::Outward {
                        effect_id: Some(eid),
                        ..
                    }) if !live.contains(eid)
                )
            })
            .map(|i| i.id.clone())
            .collect();
        if dead_ids.is_empty() {
            return Ok(0);
        }
        self.outbox_yes.retain(|id, _| !dead_ids.contains(id));
        self.change(|q| {
            q.disk.owner.retain(|i| !dead_ids.contains(&i.id));
            Ok(())
        })?;
        Ok(dead_ids.len())
    }
    /// Ticket 1002 lane 2: whether the user said yes to an Outbox card to this recipient domain.
    pub fn outbox_domain_known(&self, domain: &str) -> bool {
        self.disk.outbox_domains.iter().any(|d| d == domain)
    }
    /// Ticket 1002 lane 2: keeps `domains` as ones the user said yes to (newest last, at most `DOMAINS_MAX`).
    pub fn keep_outbox_domains(&mut self, domains: &[String]) -> Result<(), String> {
        self.change(|q| {
            let list = &mut q.disk.outbox_domains;
            for domain in domains {
                list.retain(|d| d != domain);
                list.push(domain.clone());
            }
            let over = list.len().saturating_sub(crate::outbox::DOMAINS_MAX);
            list.drain(..over);
            Ok(())
        })
    }
    /// Drops the owner items `done` matches (the owner did what they asked, or dismissed one).
    pub fn answer_owner(&mut self, done: impl Fn(&Decision) -> bool) -> Result<(), String> {
        self.change(|q| {
            q.disk.owner.retain(|i| !done(i));
            Ok(())
        })
    }
}

fn sync_ripe_outward_effects(home: &Path, ripe: &[Decision], now: u64) -> bool {
    let has_effect = ripe.iter().any(|i| {
        matches!(
            &i.owner,
            Some(OwnerAsk::Outward {
                effect_id: Some(_),
                ..
            })
        )
    });
    if !has_effect {
        return false;
    }
    crate::outbox::effect::EffectStore::with_lock(home, |s| {
        let eff_now = now.max(now_ms());
        let changed = s.tick(eff_now)?;
        Ok(changed.iter().any(|id| !s.is_live(id)))
    })
    .unwrap_or(false)
}

fn sync_lapsed_outward_effects(home: &Path, lapsed: &[Approved], now: u64) -> bool {
    let ids: Vec<&str> = lapsed
        .iter()
        .filter_map(|a| a.effect_id.as_deref())
        .collect();
    if ids.is_empty() {
        return false;
    }
    crate::outbox::effect::EffectStore::with_lock(home, |s| {
        let eff_now = now.max(now_ms());
        let mut any_died = s.tick(eff_now)?.iter().any(|id| !s.is_live(id));
        for eid in &ids {
            if s.refuse(eid, eff_now, "lapsed").is_err() {
                any_died = true;
            }
        }
        Ok(any_died)
    })
    .unwrap_or(false)
}

fn sync_expired_outward_effects(home: &Path, gone: &[Decision], now: u64) -> bool {
    let ids: Vec<&str> = gone
        .iter()
        .filter_map(|i| match &i.owner {
            Some(OwnerAsk::Outward { effect_id, .. }) => effect_id.as_deref(),
            _ => None,
        })
        .collect();
    if ids.is_empty() {
        return false;
    }
    crate::outbox::effect::EffectStore::with_lock(home, |s| {
        let eff_now = now.max(now_ms());
        let mut any_died = s.tick(eff_now)?.iter().any(|id| !s.is_live(id));
        for eid in &ids {
            if s.refuse(eid, eff_now, "expired").is_err() {
                any_died = true;
            }
        }
        Ok(any_died)
    })
    .unwrap_or(true)
}

#[test]
fn regression_merge_evidence_in_owner_text() {
    for (reason, label) in [
        (None, "reviewed"),
        (Some("manual"), "not reviewed, not verified"),
        (Some("proved"), "verified"),
        (Some("proved_host_gone"), "verified"),
    ] {
        let ask = OwnerAsk::Merge {
            task: "task".into(),
            place: "project".into(),
            title: "change".into(),
            revision: "abcdef012".into(),
            learned: vec![],
            reason: reason.map(String::from),
        };
        assert!(
            owner_text(&ask).contains(&format!(", {label} at abcdef0")),
            "{}",
            owner_text(&ask)
        );
    }
}
