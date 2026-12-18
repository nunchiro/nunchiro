//! Hands domain request enum and co-located exhaustive default-deny `AccessRow` table (ADR 0002).
use super::{HandVerb, MacAppChange};
use nunchiro_vocab::{
    AccessRow, AgentAccess, FillKind, HUMAN_ONLY, HandsAccess, HomeLockedAccess, LockKind,
    OwnerAccess,
};
use serde_json::Value;

/// Exact list of valid `op` discriminator values for `HandsReq`.
pub const HANDS_ALL_OPS: &[&str] = &[
    "hands_ping",
    "hands_status",
    "hands_capabilities",
    "hands_tcc_check",
    "hands_next",
    "hands_guide_hidden",
    "hands_done",
    "hands_calendar_list",
    "hands_calendar_get",
    "hands_reminders_list",
    "hands_notes_search",
    "hands_notes_read",
    "hands_shortcut_list",
    "hands_bridge_stage",
    "hands_bridge_execute",
    "hands_bridge_reconcile",
    "hands_shortcut_allow",
    "hands_shortcut_revoke",
    "hands_shortcut_allowlist",
    "hands_batch",
    "hands_step_preview",
    "hands_verb",
    "hands_app_allow",
    "hands_app_revoke",
    "hands_app_allowlist",
    "hands_lease_request",
    "hands_lease_list",
    "hands_lease_revoke",
    "hands_lease_done",
    "hands_step_allow",
    "hands_mac_apps",
    "hands_mac_app_change",
    "hands_mac_app_icon",
    "hands_running_apps",
    "hands_lease_allow",
    "hands_card_wait",
    "hands_pane_state",
    "hands_kill_switch",
    "hands_resume",
    "hands_takeover",
    "hands_hand_back",
    "hands_handoff_request",
    "hands_sign_in_place",
    "hands_clear_sign_in_lock",
    "hands_fill_request",
    "hands_fill_allow",
    "hands_secret_sheet",
    "hands_secret_sheet_state",
    "hands_code_panel",
    "hands_vault_list",
    "hands_vault_remove",
    "hands_vault_wipe",
    "hands_owner_stop",
    "hands_witness_shot",
    "hands_witness_pick",
    "hands_live_stream_start",
    "hands_live_stream_stop",
    "hands_live_frame",
    "hands_live_frame_push",
];

/// Local-only request sub-enum for the hands helper and Layer 1 bridges.
#[derive(Debug, Clone, PartialEq)]
pub enum HandsReq {
    /// Lightweight liveness probe for the local hands helper.
    Ping,
    /// Query helper availability, version, and granted desktop apps.
    Status,
    /// Query supported operations, optionally scoped to one target app bundle id.
    Capabilities {
        target: Option<String>,
    },
    /// Read-only check of whether the main app or core holds forbidden macOS TCC grants.
    TccCheck,
    /// Helper-only long-poll for the next queued bridge job (requires verified peer signature).
    HelperNext {
        helper_version: Option<String>,
        granted_apps: Vec<String>,
        protocol_version: Option<u32>,
        kill_switch_ready: Option<bool>,
        control_only: bool,
    },
    /// The verified helper removed this guide from the screen.
    GuideHidden {
        guide_id: u64,
    },
    /// Helper-only completion report for one queued bridge job (requires verified peer signature).
    HelperDone {
        id: u64,
        ok: bool,
        result: Option<Value>,
        error: Option<String>,
    },
    /// Free read (`private` Reach): list Calendar events in a date window.
    CalendarList {
        from: Option<String>,
        to: Option<String>,
        calendar: Option<String>,
    },
    /// Free read (`private` Reach): fetch one Calendar event by identifier.
    CalendarGet {
        event_id: String,
        calendar: Option<String>,
    },
    /// Free read (`private` Reach): list Reminders items.
    RemindersList {
        list: Option<String>,
        include_completed: bool,
    },
    /// Free read (`private` Reach): search Notes via in-process helper Apple Events.
    NotesSearch {
        query: String,
        limit: Option<u32>,
    },
    /// Free read (`private` Reach): read one Note by identifier via in-process helper Apple Events.
    NotesRead {
        note_id: String,
    },
    /// Free read (`private` Reach): list macOS Shortcuts and their content SHA-256 digests.
    ShortcutList,
    /// Stage one Exact-card Layer 1 bridge write in the Outbox and Effect State Machine.
    BridgeStage {
        op: String,
        args: Value,
        source: Option<String>,
    },
    /// Spend an approved Exact-card permit and dispatch the write through the Effect State Machine.
    BridgeExecute {
        effect_id: String,
        op: String,
        args: Value,
    },
    /// Owner-only reconciliation of an `Unknown` effect record.
    BridgeReconcile {
        effect_id: String,
        applied: bool,
    },
    /// Owner-only: pin a Shortcut name to its SHA-256 content hash on the allowlist.
    ShortcutAllow {
        name: String,
        content_sha256: String,
    },
    /// Owner-only: revoke a Shortcut from the allowlist.
    ShortcutRevoke {
        name: String,
    },
    /// Owner-only: list allowlisted and revoked Shortcut pins.
    ShortcutAllowlist,
    Batch {
        bundle_id: String,
        snapshot_id: String,
        steps: Vec<super::BatchStep>,
        max_steps: Option<u8>,
        session_id: Option<String>,
    },
    StepPreview {
        card_id: String,
        show: bool,
    },
    /// Execute one closed Layer 2 `HandVerb` on an allowlisted Mac app via `Nunchiro Hands.app`.
    Verb {
        target: Option<String>,
        snapshot_id: Option<String>,
        verb: HandVerb,
    },
    /// Owner-window-only: allowlist a Mac app by verified code-sign `(bundle_id, team_id)` pair.
    AppAllow {
        bundle_id: String,
        team_id: String,
        electron: bool,
        allow_browser: bool,
    },
    /// Owner-only: revoke a Mac app from the Hands allowlist.
    AppRevoke {
        bundle_id: String,
    },
    /// Owner-only: list allowlisted and revoked Mac app entries.
    AppAllowlist,
    /// Request a time- and op-bounded per-app Hands lease (raises a Mac-only `OwnerAsk::Lease` card).
    LeaseRequest {
        bundle_id: String,
        note: Option<String>,
    },
    /// List active non-expired Hands leases (owner sees all; agent session sees own leases only).
    LeaseList,
    /// Owner-only: immediately revoke one Hands lease by id, or all active leases when `None`. A row also names the chat
    /// and app it showed, so a revoke still finds a lease that replaced it; a row that resolves to nothing is an error.
    LeaseRevoke {
        lease_id: Option<String>,
        session_id: Option<String>,
        bundle_id: Option<String>,
    },
    /// Agent session: give its own lease for one app back. Stops nothing else.
    LeaseDone {
        bundle_id: String,
    },
    /// Owner-window-only: Yes on a Lease card, with the owner's choice whether the session may read window text.
    LeaseAllow {
        card_id: String,
        read_text: bool,
    },
    /// Agent session: wait off the registry lock for the owner's answer to the caller's own open card. `wait_ms` is
    /// the wait the caller named (the core picks one when absent), `left_ms` the time its call still has.
    CardWait {
        card_id: String,
        wait_ms: Option<u64>,
        left_ms: u64,
    },
    /// Owner-window-only: Yes on a Step card. `remember`: the owner ticked that this button asks no more.
    StepAllow {
        card_id: String,
        remember: bool,
    },
    /// Owner-window-only: the Mac apps page: every app with its profile, its bots, its remembered buttons and its live
    /// leases.
    MacApps,
    /// Owner-window-only: one change of the sealed Mac app settings.
    MacAppChange {
        change: MacAppChange,
    },
    /// Owner-window-only: an app's own icon (`image/png` base64), or none when the app is not on this Mac.
    MacAppIcon {
        bundle_id: String,
    },
    /// Owner-window-only: the apps that run now and may be added.
    RunningApps,
    /// Owner-only: read Hands Control Pane state (leases, kill-switch readiness, AX outline, step log, witness ref).
    PaneState,
    /// Owner or verified helper: emergency stop ending all leases, purging approvals, aborting in-flight jobs, and exiting the helper.
    KillSwitch {
        reason: Option<String>,
    },
    /// Owner-window-only: clear the durable Stop latch. Grants nothing: the next lease still needs a card.
    Resume,
    /// Owner-window-only: the owner works in this app now. The session stops acting in it and stops seeing it until
    /// `HandBack`.
    Takeover {
        session_id: String,
        bundle_id: String,
    },
    /// Owner-window-only: ends a `Takeover` and tells the session to go on from a fresh look.
    HandBack {
        session_id: String,
        bundle_id: String,
    },
    /// Agent session: ask the owner to do one thing in a lent app by hand, such as a sign-in. Raises a Mac-only card that
    /// shows the app and the address as Nunchiro read them; `note` is the agent's own line, shown apart.
    HandoffRequest {
        bundle_id: String,
        reason: String,
        note: Option<String>,
    },
    /// Owner-window-only: read again where the owner is about to type, and whether the address changed.
    SignInPlace {
        session_id: String,
        bundle_id: String,
    },
    /// Owner-window-only: nothing secret is left on the screen of this app, so agents may read it again.
    ClearSignInLock {
        bundle_id: String,
    },
    /// Agent session: ask that a saved password or a one-time code goes into one field of its last snapshot. The agent
    /// names the field only. Which sign-in is used, and whether, is the owner's click; `note` is the agent's own line.
    FillRequest {
        bundle_id: String,
        snapshot_id: String,
        index: u32,
        kind: FillKind,
        note: Option<String>,
    },
    /// Owner-window-only: Yes on a fill card, with the sign-in the owner picked.
    FillAllow {
        card_id: String,
        item: String,
    },
    /// Owner-window-only: open the helper's own window in which the owner types a password for this app.
    SecretSheet {
        session_id: String,
        bundle_id: String,
    },
    /// Owner-window-only: what became of that window.
    SecretSheetState {
        sheet: String,
    },
    /// Owner-window-only: show a one-time code in the helper's own window while the owner works in the app.
    CodePanel {
        session_id: String,
        bundle_id: String,
        item: String,
    },
    /// Owner-window-only: the names of the saved sign-ins, all of them or those good for an open card.
    VaultList {
        card_id: Option<String>,
    },
    /// Owner-window-only: delete one saved sign-in.
    VaultRemove {
        id: String,
    },
    /// Owner-window-only: delete every saved sign-in.
    VaultWipe,
    /// Verified-helper-only: the owner pressed Esc while this caller's verb, or its badge, was on the screen.
    OwnerStop {
        caller_key: String,
    },
    /// Owner-only: read one validated witness PNG by SHA-256 digest (`image/png` base64).
    WitnessShot {
        sha: String,
    },
    /// Owner-window-only: trigger streamless `SCContentSharingPicker` for an active Hands lease
    /// and capture a verified target window PNG witness.
    WitnessPick {
        bundle_id: String,
        window_id: Option<u32>,
    },
    /// Owner-window-only: start a throttled single-window `SCStream` reusing an already-picked
    /// verified `SCContentFilter` for an active Hands lease.
    LiveStreamStart {
        bundle_id: String,
        window_id: Option<u32>,
    },
    /// Owner-window-only: stop an active single-window `SCStream` and clear in-memory live frames.
    LiveStreamStop {
        bundle_id: Option<String>,
    },
    /// Owner-window-only: read the latest ephemeral in-memory live frame and synthetic bot cursor.
    LiveFrame {
        bundle_id: Option<String>,
    },
    /// Helper-only: push one downscaled single-window live frame (requires verified peer signature).
    LiveFramePush {
        bundle_id: String,
        window_title: String,
        content_type: String,
        frame_b64: String,
        sha256: String,
        width: u32,
        height: u32,
        seq: u64,
        stopped: bool,
    },
}

const OWNER_IDLE_READ: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const OWNER_OFFLOCK_WRITE: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const OWNER_WINDOW_OFFLOCK_WRITE: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const OWNER_WINDOW_IDLE_READ: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const HELPER_POLL: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const HELPER_DONE: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: false,
    holds_active: false,
    ..HUMAN_ONLY
};

const PRIVATE_READ: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const BRIDGE_STAGE: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::Locked,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const BRIDGE_EXECUTE: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const HANDS_VERB: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: false,
    holds_active: true,
    ..HUMAN_ONLY
};

const HANDS_LEASE_LIST: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const HANDS_KILL_SWITCH: AccessRow = AccessRow {
    owner: OwnerAccess::Any,
    hands: HandsAccess::Allow,
    lock_kind: LockKind::PreLock,
    idle_read: false,
    holds_active: false,
    ..HUMAN_ONLY
};

impl HandsReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::Ping => "hands_ping",
            Self::Status => "hands_status",
            Self::Capabilities { .. } => "hands_capabilities",
            Self::TccCheck => "hands_tcc_check",
            Self::HelperNext { .. } => "hands_next",
            Self::GuideHidden { .. } => "hands_guide_hidden",
            Self::HelperDone { .. } => "hands_done",
            Self::CalendarList { .. } => "hands_calendar_list",
            Self::CalendarGet { .. } => "hands_calendar_get",
            Self::RemindersList { .. } => "hands_reminders_list",
            Self::NotesSearch { .. } => "hands_notes_search",
            Self::NotesRead { .. } => "hands_notes_read",
            Self::ShortcutList => "hands_shortcut_list",
            Self::BridgeStage { .. } => "hands_bridge_stage",
            Self::BridgeExecute { .. } => "hands_bridge_execute",
            Self::BridgeReconcile { .. } => "hands_bridge_reconcile",
            Self::ShortcutAllow { .. } => "hands_shortcut_allow",
            Self::ShortcutRevoke { .. } => "hands_shortcut_revoke",
            Self::ShortcutAllowlist => "hands_shortcut_allowlist",
            Self::Batch { .. } => "hands_batch",
            Self::StepPreview { .. } => "hands_step_preview",
            Self::Verb { .. } => "hands_verb",
            Self::AppAllow { .. } => "hands_app_allow",
            Self::AppRevoke { .. } => "hands_app_revoke",
            Self::AppAllowlist => "hands_app_allowlist",
            Self::LeaseRequest { .. } => "hands_lease_request",
            Self::LeaseList => "hands_lease_list",
            Self::LeaseRevoke { .. } => "hands_lease_revoke",
            Self::LeaseDone { .. } => "hands_lease_done",
            Self::LeaseAllow { .. } => "hands_lease_allow",
            Self::CardWait { .. } => "hands_card_wait",
            Self::StepAllow { .. } => "hands_step_allow",
            Self::MacApps => "hands_mac_apps",
            Self::MacAppChange { .. } => "hands_mac_app_change",
            Self::MacAppIcon { .. } => "hands_mac_app_icon",
            Self::RunningApps => "hands_running_apps",
            Self::PaneState => "hands_pane_state",
            Self::KillSwitch { .. } => "hands_kill_switch",
            Self::Resume => "hands_resume",
            Self::Takeover { .. } => "hands_takeover",
            Self::HandBack { .. } => "hands_hand_back",
            Self::HandoffRequest { .. } => "hands_handoff_request",
            Self::SignInPlace { .. } => "hands_sign_in_place",
            Self::ClearSignInLock { .. } => "hands_clear_sign_in_lock",
            Self::FillRequest { .. } => "hands_fill_request",
            Self::FillAllow { .. } => "hands_fill_allow",
            Self::SecretSheet { .. } => "hands_secret_sheet",
            Self::SecretSheetState { .. } => "hands_secret_sheet_state",
            Self::CodePanel { .. } => "hands_code_panel",
            Self::VaultList { .. } => "hands_vault_list",
            Self::VaultRemove { .. } => "hands_vault_remove",
            Self::VaultWipe => "hands_vault_wipe",
            Self::OwnerStop { .. } => "hands_owner_stop",
            Self::WitnessShot { .. } => "hands_witness_shot",
            Self::WitnessPick { .. } => "hands_witness_pick",
            Self::LiveStreamStart { .. } => "hands_live_stream_start",
            Self::LiveStreamStop { .. } => "hands_live_stream_stop",
            Self::LiveFrame { .. } => "hands_live_frame",
            Self::LiveFramePush { .. } => "hands_live_frame_push",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm: adding a new `HandsReq` variant forces an explicit classification at
    /// compile time. Every operation is strictly `LocalOnly` with `TokenAccess::Never` and
    /// `BrowserAccess::Deny`.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::Ping
            | Self::Status
            | Self::Capabilities { .. }
            | Self::TccCheck
            | Self::PaneState
            | Self::WitnessShot { .. } => OWNER_IDLE_READ,
            Self::ShortcutAllowlist | Self::AppAllowlist => OWNER_IDLE_READ,
            Self::HelperNext { .. } => HELPER_POLL,
            Self::GuideHidden { .. } | Self::HelperDone { .. } | Self::LiveFramePush { .. } => {
                HELPER_DONE
            }
            Self::KillSwitch { .. } => HANDS_KILL_SWITCH,
            Self::OwnerStop { .. } => HELPER_DONE,
            Self::CalendarList { .. }
            | Self::CalendarGet { .. }
            | Self::RemindersList { .. }
            | Self::NotesSearch { .. }
            | Self::NotesRead { .. }
            | Self::ShortcutList => PRIVATE_READ,
            Self::BridgeStage { .. } => BRIDGE_STAGE,
            Self::BridgeExecute { .. } => BRIDGE_EXECUTE,
            Self::Batch { .. }
            | Self::Verb { .. }
            | Self::LeaseRequest { .. }
            | Self::HandoffRequest { .. }
            | Self::FillRequest { .. }
            | Self::LeaseDone { .. } => HANDS_VERB,
            Self::LeaseList | Self::CardWait { .. } => HANDS_LEASE_LIST,
            Self::BridgeReconcile { .. }
            | Self::ShortcutAllow { .. }
            | Self::ShortcutRevoke { .. }
            | Self::AppRevoke { .. }
            | Self::LeaseRevoke { .. } => OWNER_OFFLOCK_WRITE,
            Self::Resume
            | Self::AppAllow { .. }
            | Self::LeaseAllow { .. }
            | Self::StepPreview { .. }
            | Self::StepAllow { .. }
            | Self::MacAppChange { .. }
            | Self::Takeover { .. }
            | Self::HandBack { .. }
            | Self::ClearSignInLock { .. }
            | Self::FillAllow { .. }
            | Self::SecretSheet { .. }
            | Self::CodePanel { .. }
            | Self::VaultRemove { .. }
            | Self::VaultWipe
            | Self::WitnessPick { .. }
            | Self::LiveStreamStart { .. }
            | Self::LiveStreamStop { .. } => OWNER_WINDOW_OFFLOCK_WRITE,
            Self::LiveFrame { .. }
            | Self::SignInPlace { .. }
            | Self::SecretSheetState { .. }
            | Self::VaultList { .. }
            | Self::MacApps
            | Self::MacAppIcon { .. }
            | Self::RunningApps => OWNER_WINDOW_IDLE_READ,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for HandsReq {
    fn access(&self) -> AccessRow {
        HandsReq::access(self)
    }
}

impl HandsReq {
    pub fn validate_batch(&self) -> Result<(), &'static str> {
        let Self::Batch {
            bundle_id,
            snapshot_id,
            steps,
            max_steps,
            session_id,
        } = self
        else {
            return Err("expected hands_batch");
        };
        let cap = max_steps.unwrap_or(3);
        if !(1..=5).contains(&cap) || steps.is_empty() || steps.len() > usize::from(cap) {
            return Err("Hands batch needs 1 to 3 steps by default, at most 5 with max_steps");
        }
        if bundle_id.trim().is_empty()
            || snapshot_id.trim().is_empty()
            || session_id.as_ref().is_some_and(|s| s.trim().is_empty())
            || steps.iter().any(
                |s| matches!(s,super::BatchStep::Select{option,..} if option.trim().is_empty()),
            )
        {
            return Err("empty Hands batch target");
        }
        Ok(())
    }
}
