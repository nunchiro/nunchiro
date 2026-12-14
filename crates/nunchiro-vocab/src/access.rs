//! Closed authority vocabulary for the exhaustive access table (ADR 0002).
//!
//! These types are pure value definitions with zero I/O and no `Default` impl on `AccessRow`,
//! so adding a new `Request` variant or caller dimension forces an explicit classification at
//! compile time.

/// Owner-caller transport reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnerAccess {
    /// Allowed for the owner on both the Unix socket and the owner window.
    Any,
    /// Allowed only from the owner's desktop window (`http/answer.rs`).
    WindowOnly,
    /// Allowed only on the Unix socket (`server.rs`), refused from the window.
    SocketOnly,
    /// Allowed only to the desktop app peer on the Unix socket (`peer::is_app`).
    AppOnly,
    /// Handled only by or from a verified SSH machine relay (`RemoteService`, `WindowAnswer`).
    RelayOnly,
    /// Session-caller only; refused for the bare owner token (`Browser`, `TeamOpen`).
    SessionOnly,
}

impl OwnerAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::WindowOnly => "window_only",
            Self::SocketOnly => "socket_only",
            Self::AppOnly => "app_only",
            Self::RelayOnly => "relay_only",
            Self::SessionOnly => "session_only",
        }
    }
}

/// Local or remote session-agent caller access (`sessions/agent_calls.rs::check_agent` and
/// pre-dispatch session gates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentAccess {
    /// Allowed for a local session caller without an extra per-variant refusal in `check_agent`.
    Allow,
    /// Allowed for a session caller subject to dynamic per-request / seat / payload checks.
    AllowWithCheck,
    /// Intercepted before `check_agent` by `Sessions::ask_owner` to create an owner waiting card
    /// (refused for outside tokens).
    AskOwner,
    /// Passes `check_agent`'s legacy `_ =>` wildcard only because a transport gate or handler
    /// refuses non-owner callers (`Libs*`, `BrowserNext/Done`, `StartAnyway`, `Trigger`,
    /// `FolderOffer/Remove`, `RoomRead/Pin`). Audited explicitly before the Step 2 flip.
    DenyAtTransport,
    /// Explicitly refused for session callers by `check_agent` (or pre-lock owner gates).
    Deny,
}

impl AgentAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowWithCheck => "allow_check",
            Self::AskOwner => "ask_owner",
            Self::DenyAtTransport => "deny_transport",
            Self::Deny => "deny",
        }
    }
}

/// Outside-token caller access across `tokens::Scope::{Read, Supervised, Full, Trigger}`
/// (`sessions/tokens.rs` + `server.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenAccess {
    /// Allowed for `read`, `supervised`, and `full` tokens (subject to project/reach checks).
    Read,
    /// Allowed for `supervised` and `full` tokens (subject to reach/origin checks).
    Supervised,
    /// Allowed for `full` tokens only (subject to reach/seat checks).
    Full,
    /// Allowed only for `trigger` tokens (`schedule::triggers::asked`).
    TriggerOnly,
    /// Refused for every outside-token scope.
    Never,
}

impl TokenAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Supervised => "supervised",
            Self::Full => "full",
            Self::TriggerOnly => "trigger_only",
            Self::Never => "never",
        }
    }
}

/// Home-locked seat access (`sessions/agent_calls.rs::check_locked`).
///
/// Caller columns combine with **logical AND**: a Home-locked seat is a session caller first, so
/// a request is permitted only when it passes BOTH `agent_session` (plus any transport/handler
/// gate) AND `home_locked`. For example, `RoomRead` and `RoomPin` are listed in
/// `check_locked::OPS` (`home_locked: Allow`), yet remain refused to Home-locked seats because
/// `agent_session` is `DenyAtTransport` and `sessions::room` refuses non-owner callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HomeLockedAccess {
    /// Allowed for a Home-locked seat (listed in `check_locked::OPS`).
    Allow,
    /// Allowed for a Home-locked seat subject to dynamic target/payload/profile checks.
    AllowWithCheck,
    /// Refused for a Home-locked seat.
    Deny,
}

impl HomeLockedAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowWithCheck => "allow_check",
            Self::Deny => "deny",
        }
    }
}

/// Paired browser / remote phone WebSocket role access (`http/browser.rs::allowed` and
/// `request_allowed`). `Outbox` and `Ask` reserve the planned phone scopes; today every
/// variant maps to `Watch`, `Answer`, `Reply`, or `Deny`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrowserAccess {
    /// Read-only watch access (no Mac notice).
    Watch,
    /// Answer pending agent cards (Mac notice `"answer"`; owner/trust cards refused).
    Answer,
    /// Send text reply to a session (Mac notice `"reply"`; non-lone-ESC escape sequences refused).
    Reply,
    /// Reserved for future phone `outbox` scope (unused today).
    Outbox,
    /// Reserved for future phone `ask` scope (unused today).
    Ask,
    /// Refused from paired browsers.
    Deny,
}

impl BrowserAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Watch => "watch",
            Self::Answer => "answer",
            Self::Reply => "reply",
            Self::Outbox => "outbox",
            Self::Ask => "ask",
            Self::Deny => "deny",
        }
    }
}

/// Peer-machine forwarding and link-access classification (`machines/read_only.rs::is_read` and
/// `server/remote.rs::remote_from_owner`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum PeerAccess {
    /// Permitted over both `Read only` links and writable links (`is_read == true`, forwardable).
    ReadOnly,
    /// Permitted over writable peer links only (`is_read == false`, not local-only).
    WritableOnly,
    /// Never forwarded to a peer machine (`remote_from_owner`, `is_local_only_machine_request`,
    /// `git_write::form_op`, or `browser::is_browser`).
    LocalOnly,
}

impl PeerAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::WritableOnly => "writable_only",
            Self::LocalOnly => "local_only",
        }
    }
}

/// Routing category for a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RouteKind {
    /// Handled only on this core; never forwarded over `Remote`.
    LocalOnly,
    /// May run locally or be forwarded to a peer machine.
    Forwardable,
    /// Envelope wrapping an inner `Box<Request>` (must re-authorize the inner request).
    Envelope,
    /// SSH relay transport control / verified relay-only request.
    RelayOnly,
}

impl RouteKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::Forwardable => "forwardable",
            Self::Envelope => "envelope",
            Self::RelayOnly => "relay_only",
        }
    }
}

/// Registry `Mutex<Sessions>` discipline for the request's primary handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LockKind {
    /// Handled before the main session dispatch lock (`server.rs` / `dispatch_pre_lock_machine`).
    PreLock,
    /// Runs I/O, subprocesses, or network waits outside `Mutex<Sessions>`.
    OffLock,
    /// Executes under `Mutex<Sessions>`.
    Locked,
}

impl LockKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PreLock => "pre_lock",
            Self::OffLock => "off_lock",
            Self::Locked => "locked",
        }
    }
}

/// Recursive inner-request authorization rule for the 8 `Box<Request>` wrapper variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NestedCheck {
    /// Request carries no nested `Box<Request>`.
    None,
    /// `Remote { request }`: inner must not be local-only / browser / disallowed `Files*`.
    RemoteInner,
    /// `Forwarded { request }`: destination re-checks `is_read` and inner caller policy.
    ForwardedInner,
    /// `Admit { start }`: owner-only; inner must be `Start`, `StartAnyway`, `MachineStart`,
    /// or `Forwarded { Start | StartAnyway }`.
    AdmitStart,
    /// `MachineStart { start }`: owner-only; inner must be `Start` or `StartAnyway`.
    MachineStartInner,
    /// `MachineSettings { inner }`: owner-only; inner must pass `machines::settings::validate_inner`.
    MachineSettingsInner,
    /// `PlaceStart { start }`: inner must be `Start` (or owner-only `StartAnyway { Start }`).
    PlaceStartInner,
    /// `StartAnyway { start }`: owner-only; inner must be `Start`.
    StartAnywayInner,
    /// `StartOrWait { start }`: window owner-only; inner must be `Start`.
    StartOrWaitInner,
}

impl NestedCheck {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::RemoteInner => "remote_inner",
            Self::ForwardedInner => "forwarded_inner",
            Self::AdmitStart => "admit_start",
            Self::MachineStartInner => "machine_start_inner",
            Self::MachineSettingsInner => "machine_settings_inner",
            Self::PlaceStartInner => "place_start_inner",
            Self::StartAnywayInner => "start_anyway_inner",
            Self::StartOrWaitInner => "start_or_wait_inner",
        }
    }
}

/// Caller-scoped payload filtering applied to the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResponseFilter {
    /// Reply is not filtered per caller.
    None,
    /// Filtered by remote `grants.owns` and outside-token project (`List`, `Snapshot`, `AgentList`, `Events`).
    OwnedAndTokenProject,
    /// Filtered to the calling session's project (`MachineList`).
    CallerProject,
    /// Scoped to the calling bot seat (`PageList`, `PageGet`).
    BotOwn,
    /// Scoped to the calling lead's place (`ScheduleList`, `Routine`, `Task`, `Note`).
    LeadPlace,
    /// Paired browsers may fetch only by `id` with `stage: None` (`BotFaceGet`).
    BrowserIdOnly,
}

impl ResponseFilter {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OwnedAndTokenProject => "owned_token_project",
            Self::CallerProject => "caller_project",
            Self::BotOwn => "bot_own",
            Self::LeadPlace => "lead_place",
            Self::BrowserIdOnly => "browser_id_only",
        }
    }
}

/// Verified local `Nunchiro Hands.app` helper caller access (`server/hands.rs`).
///
/// Default-deny (`HandsAccess::Deny` in `HUMAN_ONLY`): ONLY `HandsReq::HelperNext` and
/// `HandsReq::HelperDone` set `HandsAccess::Allow`. Intentionally does NOT implement `Default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandsAccess {
    /// Allowed for a verified local `Nunchiro Hands.app` helper peer.
    Allow,
    /// Refused for the hands helper peer.
    Deny,
}

impl HandsAccess {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }
}

/// Complete static authority and routing row for one `Request`.
///
/// Caller columns combine with **logical AND** whenever multiple caller dimensions apply to one
/// caller:
/// - A Home-locked seat must pass both `agent_session` (including any transport/handler gate for
///   `DenyAtTransport`) and `home_locked`.
/// - An outside token must pass both `token_session` and `agent_session`.
///
/// Intentionally does NOT implement `Default` (ADR 0002): every new variant must specify
/// every column explicitly (or start from `HUMAN_ONLY`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccessRow {
    pub owner: OwnerAccess,
    pub agent_session: AgentAccess,
    pub token_session: TokenAccess,
    pub home_locked: HomeLockedAccess,
    pub paired_browser: BrowserAccess,
    pub peer_machine: PeerAccess,
    pub hands: HandsAccess,
    pub route: RouteKind,
    pub lock_kind: LockKind,
    pub nested_check: NestedCheck,
    pub response_filter: ResponseFilter,
    pub idle_read: bool,
    pub holds_active: bool,
}

/// Default-deny scaffold for any future `Request` variant (ADR 0002):
/// owner-only, local-only, refused to agents, tokens, Home-locked seats, paired browsers,
/// peer machines, and the hands helper.
pub const HUMAN_ONLY: AccessRow = AccessRow {
    owner: OwnerAccess::Any,
    agent_session: AgentAccess::Deny,
    token_session: TokenAccess::Never,
    home_locked: HomeLockedAccess::Deny,
    paired_browser: BrowserAccess::Deny,
    peer_machine: PeerAccess::LocalOnly,
    hands: HandsAccess::Deny,
    route: RouteKind::LocalOnly,
    lock_kind: LockKind::Locked,
    nested_check: NestedCheck::None,
    response_filter: ResponseFilter::None,
    idle_read: false,
    holds_active: true,
};

impl AccessRow {
    /// Deterministic single-line snapshot representation for `docs/api/access/*.snap`.
    pub fn format_snapshot(&self, label: &str) -> String {
        format!(
            "{label} | owner={} agent={} token={} home_lock={} browser={} peer={} hands={} route={} lock={} nested={} filter={} idle_read={} holds_active={}",
            self.owner.as_str(),
            self.agent_session.as_str(),
            self.token_session.as_str(),
            self.home_locked.as_str(),
            self.paired_browser.as_str(),
            self.peer_machine.as_str(),
            self.hands.as_str(),
            self.route.as_str(),
            self.lock_kind.as_str(),
            self.nested_check.as_str(),
            self.response_filter.as_str(),
            self.idle_read,
            self.holds_active,
        )
    }
}

/// Implemented only by concrete request value enums whose static `AccessRow` is derived
/// exhaustively from the request itself (ADR 0002, ADR 0003).
///
/// Binding `nunchiro_safety::authorize::authorize()` to `ClassifiedRequest` prevents callers from
/// spoofing an `AccessRow` independently of the request value.
pub trait ClassifiedRequest {
    fn access(&self) -> AccessRow;
}
