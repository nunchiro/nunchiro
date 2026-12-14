//! Pure request authorization, non-`Clone` `Authorized<R>` token, and local-only seat rules (ADR 0002, ADR 0003).
use alloc::string::{String, ToString};
use core::fmt;
use nunchiro_vocab::{
    AccessRow, AgentAccess, BrowserAccess, ClassifiedRequest, HandsAccess, HomeLockedAccess,
    OwnerAccess, PeerAccess, SeatClass, TokenAccess,
};

/// Outside-token scope for static request authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenScope {
    Read,
    Supervised,
    Full,
    Trigger,
}

/// Paired browser WebSocket role for static request authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrowserRole {
    Watch,
    Answer,
    Reply,
}

/// Closed caller class passed into `authorize()`.
///
/// Intentionally does not implement `Default`: callers must classify the authenticated peer
/// explicitly before authorizing a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallerClass {
    /// Local owner desktop window.
    OwnerWindow,
    /// Local owner Unix socket peer.
    OwnerSocket,
    /// Local desktop app peer on the Unix socket.
    OwnerApp,
    /// Verified SSH machine relay peer.
    VerifiedRelay,
    /// Local session agent caller; `home_locked` combines with `agent_session` by logical AND.
    SessionAgent { home_locked: bool },
    /// Scoped outside token caller.
    OutsideToken { scope: TokenScope },
    /// Paired browser / phone WebSocket caller.
    PairedBrowser { role: BrowserRole },
    /// Peer machine forwarding caller over a read-only or writable link.
    PeerMachine { read_only: bool },
    /// Verified local `Nunchiro Hands.app` helper peer.
    Hands,
}

/// Typed refusal returned by `authorize()` and `check_access()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthRefusal {
    LocalOnly,
    WindowOnly,
    SocketOnly,
    AppOnly,
    RelayOnly,
    SessionOnly,
    AgentDenied,
    AskOwnerRequired,
    TokenDenied,
    HomeLockedDenied,
    BrowserDenied,
    PeerReadOnlyDenied,
    HandsDenied,
}

impl AuthRefusal {
    pub const fn code(self) -> &'static str {
        match self {
            Self::LocalOnly => "local_only",
            Self::WindowOnly => "window_only",
            Self::SocketOnly => "socket_only",
            Self::AppOnly => "app_only",
            Self::RelayOnly => "relay_only",
            Self::SessionOnly => "session_only",
            Self::AgentDenied => "agent_denied",
            Self::AskOwnerRequired => "ask_owner_required",
            Self::TokenDenied => "token_denied",
            Self::HomeLockedDenied => "home_locked_denied",
            Self::BrowserDenied => "browser_denied",
            Self::PeerReadOnlyDenied => "read_only_link",
            Self::HandsDenied => "hands_denied",
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::LocalOnly => "this request runs on this Mac only",
            Self::WindowOnly => "this request is allowed from the owner window only",
            Self::SocketOnly => "this request is allowed on the local socket only",
            Self::AppOnly => "this request is allowed for the desktop app only",
            Self::RelayOnly => "this request is allowed on a verified relay only",
            Self::SessionOnly => "this request is allowed for a session caller only",
            Self::AgentDenied => "operation not granted for session caller",
            Self::AskOwnerRequired => "operation requires owner confirmation",
            Self::TokenDenied => "operation not granted for this token scope",
            Self::HomeLockedDenied => "operation not granted for a Home-locked seat",
            Self::BrowserDenied => "operation not granted for this paired browser role",
            Self::PeerReadOnlyDenied => "this link is read only and cannot run mutating requests",
            Self::HandsDenied => "operation not granted for the hands helper",
        }
    }
}

impl fmt::Display for AuthRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl From<AuthRefusal> for String {
    fn from(r: AuthRefusal) -> Self {
        r.to_string()
    }
}

/// Proof that a request passed `authorize()` against its static `AccessRow` for a specific
/// `CallerClass`.
///
/// Intentionally non-`Clone`, non-`Copy`, and non-`Deserialize`, with a private constructor so no
/// caller outside `nunchiro_safety::authorize` can forge or duplicate an authorization witness.
#[must_use = "an Authorized witness must be consumed by the authorized handler"]
#[derive(Debug, PartialEq, Eq)]
pub struct Authorized<R> {
    request: R,
    access: AccessRow,
    caller: CallerClass,
}

impl<R> Authorized<R> {
    /// Private constructor: reachable only inside `nunchiro_safety::authorize`.
    fn new(request: R, access: AccessRow, caller: CallerClass) -> Self {
        Self {
            request,
            access,
            caller,
        }
    }

    pub fn request(&self) -> &R {
        &self.request
    }

    pub fn into_request(self) -> R {
        self.request
    }

    pub fn into_parts(self) -> (R, AccessRow, CallerClass) {
        (self.request, self.access, self.caller)
    }

    pub const fn access(&self) -> AccessRow {
        self.access
    }

    pub const fn caller(&self) -> CallerClass {
        self.caller
    }
}

fn check_owner(owner: OwnerAccess, caller: CallerClass) -> Result<(), AuthRefusal> {
    match (owner, caller) {
        (OwnerAccess::Any, _) => Ok(()),
        (OwnerAccess::WindowOnly, CallerClass::OwnerWindow) => Ok(()),
        (OwnerAccess::WindowOnly, _) => Err(AuthRefusal::WindowOnly),
        (
            OwnerAccess::SocketOnly,
            CallerClass::OwnerSocket | CallerClass::OwnerApp | CallerClass::VerifiedRelay,
        ) => Ok(()),
        (OwnerAccess::SocketOnly, _) => Err(AuthRefusal::SocketOnly),
        (OwnerAccess::AppOnly, CallerClass::OwnerApp) => Ok(()),
        (OwnerAccess::AppOnly, _) => Err(AuthRefusal::AppOnly),
        (OwnerAccess::RelayOnly, CallerClass::VerifiedRelay) => Ok(()),
        (OwnerAccess::RelayOnly, _) => Err(AuthRefusal::RelayOnly),
        (OwnerAccess::SessionOnly, _) => Err(AuthRefusal::SessionOnly),
    }
}

fn check_agent(row: AccessRow, home_locked: bool) -> Result<(), AuthRefusal> {
    match row.agent_session {
        AgentAccess::Allow | AgentAccess::AllowWithCheck => {}
        AgentAccess::AskOwner => return Err(AuthRefusal::AskOwnerRequired),
        AgentAccess::Deny | AgentAccess::DenyAtTransport => return Err(AuthRefusal::AgentDenied),
    }
    if home_locked
        && !matches!(
            row.home_locked,
            HomeLockedAccess::Allow | HomeLockedAccess::AllowWithCheck
        )
    {
        return Err(AuthRefusal::HomeLockedDenied);
    }
    Ok(())
}

fn check_token(row: AccessRow, scope: TokenScope) -> Result<(), AuthRefusal> {
    let scope_ok = match (row.token_session, scope) {
        (TokenAccess::Read, TokenScope::Read | TokenScope::Supervised | TokenScope::Full) => true,
        (TokenAccess::Supervised, TokenScope::Supervised | TokenScope::Full) => true,
        (TokenAccess::Full, TokenScope::Full) => true,
        (TokenAccess::TriggerOnly, TokenScope::Trigger) => return Ok(()),
        _ => false,
    };
    if !scope_ok {
        return Err(AuthRefusal::TokenDenied);
    }
    if !matches!(
        row.agent_session,
        AgentAccess::Allow | AgentAccess::AllowWithCheck
    ) {
        return Err(AuthRefusal::AgentDenied);
    }
    Ok(())
}

fn check_browser(access: BrowserAccess, role: BrowserRole) -> Result<(), AuthRefusal> {
    let allowed = match role {
        BrowserRole::Watch => access == BrowserAccess::Watch,
        BrowserRole::Answer => matches!(access, BrowserAccess::Watch | BrowserAccess::Answer),
        BrowserRole::Reply => matches!(
            access,
            BrowserAccess::Watch | BrowserAccess::Answer | BrowserAccess::Reply
        ),
    };
    if allowed {
        Ok(())
    } else {
        Err(AuthRefusal::BrowserDenied)
    }
}

/// Pure static access check against a request's `AccessRow` and authenticated `CallerClass`.
pub fn check_access(row: AccessRow, caller: CallerClass) -> Result<(), AuthRefusal> {
    match caller {
        CallerClass::OwnerWindow
        | CallerClass::OwnerSocket
        | CallerClass::OwnerApp
        | CallerClass::VerifiedRelay => check_owner(row.owner, caller),
        CallerClass::SessionAgent { home_locked } => check_agent(row, home_locked),
        CallerClass::OutsideToken { scope } => check_token(row, scope),
        CallerClass::PairedBrowser { role } => check_browser(row.paired_browser, role),
        CallerClass::PeerMachine { read_only } => match row.peer_machine {
            PeerAccess::LocalOnly => Err(AuthRefusal::LocalOnly),
            PeerAccess::WritableOnly if read_only => Err(AuthRefusal::PeerReadOnlyDenied),
            PeerAccess::ReadOnly | PeerAccess::WritableOnly => Ok(()),
        },
        CallerClass::Hands => match row.hands {
            HandsAccess::Allow => Ok(()),
            HandsAccess::Deny => Err(AuthRefusal::HandsDenied),
        },
    }
}

/// Authorize a classified request under its own static `AccessRow`, returning a non-`Clone`
/// `Authorized<R>` witness on success.
pub fn authorize<R: ClassifiedRequest>(
    request: R,
    caller: CallerClass,
) -> Result<Authorized<R>, AuthRefusal> {
    let row = request.access();
    check_access(row, caller)?;
    Ok(Authorized::new(request, row, caller))
}

/// Pure seat-class rule deciding which seat classes must never be placed on a remote machine.
pub const fn local_only(class: SeatClass) -> bool {
    matches!(
        class,
        SeatClass::HomeBot
            | SeatClass::PrivateBot
            | SeatClass::ChiefOfStaff
            | SeatClass::Lead
            | SeatClass::Hands
            | SeatClass::Pay
            | SeatClass::ProfileBound
    )
}

/// Human-readable refusal sentence for a local-only seat class.
pub const fn local_only_sentence(class: SeatClass) -> &'static str {
    match class {
        SeatClass::HomeBot => "A Home bot always runs on this Mac.",
        SeatClass::PrivateBot => "A private bot always runs on this Mac.",
        SeatClass::ChiefOfStaff => "The chief of staff's seat always runs on this Mac.",
        SeatClass::Lead => "A Lead always runs on this Mac.",
        SeatClass::Hands => "A Hands seat always runs on this Mac.",
        SeatClass::Pay => "A Pay seat always runs on this Mac.",
        SeatClass::ProfileBound => "A browser profile-bound seat always runs on this Mac.",
        SeatClass::Worker | SeatClass::OwnerSession => "This seat runs on this Mac only.",
    }
}
