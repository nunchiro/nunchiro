//! Exhaustive default-deny request access table over all 242 `Request` variants (ADR 0002).
//!
//! Single live authority for session-agent (`sessions/agent_calls.rs`), outside-token
//! (`sessions/tokens.rs`), Home-lock (`sessions/agent_calls.rs::check_locked`), paired-browser
//! (`http/browser.rs`), peer-machine (`machines/read_only.rs`, `server/remote.rs`), cadence
//! (`server/cadence.rs`), and idle-read (`sessions.rs`) gates.
//!
//! Invariants:
//! - NO `_` wildcard arm in `access_row` or `variant_name`.
//! - Variants listed in strict alphabetical order (`AccountAdd` .. `Worktree`).
//! - `AccessRow` has no `Default` impl; new future variants start from `HUMAN_ONLY`.

use super::types::*;
use crate::api::Request;
use std::path::Path;

#[allow(clippy::too_many_arguments)]
const fn row(
    owner: OwnerAccess,
    agent_session: AgentAccess,
    token_session: TokenAccess,
    home_locked: HomeLockedAccess,
    paired_browser: BrowserAccess,
    peer_machine: PeerAccess,
    route: RouteKind,
    lock_kind: LockKind,
    nested_check: NestedCheck,
    response_filter: ResponseFilter,
    idle_read: bool,
    holds_active: bool,
) -> AccessRow {
    AccessRow {
        owner,
        agent_session,
        token_session,
        home_locked,
        paired_browser,
        peer_machine,
        route,
        lock_kind,
        nested_check,
        response_filter,
        idle_read,
        holds_active,
    }
}

// ---------------------------------------------------------------------------
// Reusable named rows (explicit values on every column; zero `Default`)
// ---------------------------------------------------------------------------

use AgentAccess as Ag;
use BrowserAccess as Br;
use HomeLockedAccess as Hl;
use LockKind as Lk;
use NestedCheck as Nc;
use OwnerAccess as Ow;
use PeerAccess as Pr;
use ResponseFilter as Rf;
use RouteKind as Rt;
use TokenAccess as Tk;

// Owner-only, local-only rows
const OWNER_LOCAL_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_OFFLOCK_QUIET: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    false,
);
const OWNER_LOCAL_PRELOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_SOCKET: AccessRow = row(
    Ow::SocketOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_SOCKET_QUIET: AccessRow = row(
    Ow::SocketOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    false,
);
const OWNER_LOCAL_WINDOW_OFFLOCK: AccessRow = row(
    Ow::WindowOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_WINDOW_IDLE: AccessRow = row(
    Ow::WindowOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    true,
    true,
);
const OWNER_LOCAL_WATCH_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_LOCAL_IDLE: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    true,
    true,
);
const OWNER_LOCAL_WINDOW_WATCH: AccessRow = row(
    Ow::WindowOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Owner-only, forwardable on writable peer links (not in legacy `remote_from_owner` local-only list)
const OWNER_FWD_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_FWD_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_FWD_SOCKET: AccessRow = row(
    Ow::SocketOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_FWD_IDLE_QUIET: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    true,
    false,
);
const OWNER_FWD_WATCH_IDLE: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    true,
    true,
);
const OWNER_FWD_WATCH_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const OWNER_FWD_WATCH_OFFLOCK_IDLE: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    true,
    true,
);
const OWNER_FWD_PRELOCK_QUIET: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    false,
);

// Owner-only, forwardable on read-only peer links (pure session reads: chat feed and context)
const OWNER_RO_WATCH_QUIET_IDLE: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    true,
    false,
);
const OWNER_RO_WATCH_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Watch,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
// Owner-only, forwardable on read-only peer links (usage totals, breakdown, and limits);
// remote AccountUsage triggers `account_near::after_usage`, matching the peer's own idempotent 60s poll.
const OWNER_RO_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Ask-owner rows (intercepted by `ask_owner` for session callers; refused to tokens)
const ASK_OWNER_LOCAL: AccessRow = row(
    Ow::Any,
    Ag::AskOwner,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const ASK_OWNER_FWD: AccessRow = row(
    Ow::Any,
    Ag::AskOwner,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Legacy wildcard-pass rows caught by transport/handler (audited explicitly before Step 2 flip)
const DENY_TX_LOCAL_PRELOCK: AccessRow = row(
    Ow::SocketOnly,
    Ag::DenyAtTransport,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const DENY_TX_FWD_WINDOW: AccessRow = row(
    Ow::WindowOnly,
    Ag::DenyAtTransport,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const DENY_TX_FWD_ROOM_READ: AccessRow = row(
    Ow::Any,
    Ag::DenyAtTransport,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    true,
    true,
);
const DENY_TX_FWD_ROOM_PIN: AccessRow = row(
    Ow::Any,
    Ag::DenyAtTransport,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Session-agent + token rows
const AGENT_READ_RO_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Read,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    false,
);
const AGENT_READ_RO_WATCH: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Read,
    Hl::AllowWithCheck,
    Br::Watch,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    false,
);
const AGENT_LIST_RO: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Read,
    Hl::Allow,
    Br::Watch,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::OwnedAndTokenProject,
    true,
    false,
);
const AGENT_SNAPSHOT_RO: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Read,
    Hl::Deny,
    Br::Watch,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::OwnedAndTokenProject,
    true,
    false,
);
const AGENT_EVENTS: AccessRow = row(
    Ow::SocketOnly,
    Ag::AllowWithCheck,
    Tk::Read,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::OwnedAndTokenProject,
    false,
    false,
);
const AGENT_ROOM_READ_TOK: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Read,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_ROOM_SUP_TOK: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Supervised,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_SEND_SUP: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Supervised,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_CLOSE_SUP: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Supervised,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_START_SUP: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Supervised,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_FULL_FWD_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Full,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_FULL_LOCAL_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Full,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_BOARD_SNAPSHOT: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Full,
    Hl::Deny,
    Br::Watch,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    true,
    true,
);
const AGENT_MODELS: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Full,
    Hl::Deny,
    Br::Watch,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_NO_TOK_FWD: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_STEER: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Never,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_FAILOVER: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_STOP: AccessRow = row(
    Ow::SocketOnly,
    Ag::Allow,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_LAYOUT: AccessRow = row(
    Ow::Any,
    Ag::Allow,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_ANSWER: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Answer,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const AGENT_BOARD_SELF: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Seat/lead/bot local-only rows
const SEAT_LOCAL_LOCKED_HOMELOCK: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_LOCAL_OFFLOCK_HOMELOCK: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_LOCAL_LOCKED: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_LOCAL_OFFLOCK: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_LEDGER_LEAD: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::LeadPlace,
    false,
    true,
);
const SEAT_PAGE_BOT: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::BotOwn,
    false,
    true,
);
const SEAT_SCHEDULE_LIST: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::Locked,
    Nc::None,
    Rf::LeadPlace,
    true,
    true,
);
const SEAT_SESSION_TIDY: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_TEAM_OPEN: AccessRow = row(
    Ow::SessionOnly,
    Ag::AllowWithCheck,
    Tk::Full,
    Hl::Allow,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::OffLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const SEAT_BROWSER: AccessRow = row(
    Ow::SessionOnly,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Machine pre-lock read-only / discovery rows
const PRELOCK_RO_FULL: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Full,
    Hl::Deny,
    Br::Deny,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const PRELOCK_LINKS: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::ReadOnly,
    Rt::Forwardable,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const PRELOCK_MACHINE_LIST: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Full,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::CallerProject,
    false,
    false,
);
const PRELOCK_PLACE_EXPLAIN: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Special transport / relay / app / trigger / hook rows
const APP_WINDOW_AUTH: AccessRow = row(
    Ow::AppOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::LocalOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    false,
);
const RELAY_SERVICE: AccessRow = row(
    Ow::RelayOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::RelayOnly,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);
const RELAY_WINDOW_ANSWER: AccessRow = row(
    Ow::RelayOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::RelayOnly,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const HOOK_ROW: AccessRow = row(
    Ow::SocketOnly,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Allow,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::Locked,
    Nc::None,
    Rf::None,
    false,
    true,
);
const TRIGGER_ROW: AccessRow = row(
    Ow::Any,
    Ag::DenyAtTransport,
    Tk::TriggerOnly,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Forwardable,
    Lk::PreLock,
    Nc::None,
    Rf::None,
    false,
    true,
);

// Nested `Box<Request>` envelope rows (8 total)
const ENV_ADMIT: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Envelope,
    Lk::PreLock,
    Nc::AdmitStart,
    Rf::None,
    false,
    true,
);
const ENV_MACHINE_SETTINGS: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::Envelope,
    Lk::PreLock,
    Nc::MachineSettingsInner,
    Rf::None,
    false,
    true,
);
const ENV_MACHINE_START: AccessRow = row(
    Ow::Any,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Envelope,
    Lk::PreLock,
    Nc::MachineStartInner,
    Rf::None,
    false,
    true,
);
const ENV_PLACE_START: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::AllowWithCheck,
    Br::Deny,
    Pr::LocalOnly,
    Rt::Envelope,
    Lk::OffLock,
    Nc::PlaceStartInner,
    Rf::None,
    false,
    true,
);
const ENV_REMOTE: AccessRow = row(
    Ow::Any,
    Ag::AllowWithCheck,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Envelope,
    Lk::PreLock,
    Nc::RemoteInner,
    Rf::None,
    false,
    false,
);
const ENV_START_ANYWAY: AccessRow = row(
    Ow::Any,
    Ag::DenyAtTransport,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::WritableOnly,
    Rt::Envelope,
    Lk::PreLock,
    Nc::StartAnywayInner,
    Rf::None,
    false,
    true,
);
const ENV_START_OR_WAIT: AccessRow = row(
    Ow::WindowOnly,
    Ag::Deny,
    Tk::Never,
    Hl::Deny,
    Br::Deny,
    Pr::LocalOnly,
    Rt::Envelope,
    Lk::OffLock,
    Nc::StartOrWaitInner,
    Rf::None,
    false,
    true,
);

// ---------------------------------------------------------------------------
// Payload-sensitive row helpers (each small, pure, and explicit)
// ---------------------------------------------------------------------------

fn row_agent_list(mine: bool) -> AccessRow {
    row(
        if mine { Ow::SessionOnly } else { Ow::Any },
        Ag::Allow,
        Tk::Read,
        Hl::Allow,
        Br::Deny,
        Pr::ReadOnly,
        Rt::Forwardable,
        Lk::Locked,
        Nc::None,
        Rf::OwnedAndTokenProject,
        true,
        false,
    )
}

fn row_bot_export(with_memory: bool) -> AccessRow {
    if with_memory {
        OWNER_LOCAL_OFFLOCK
    } else {
        SEAT_LOCAL_OFFLOCK
    }
}

fn row_bot_face_get(id: Option<&str>, stage: Option<&str>) -> AccessRow {
    let browser = if id.is_some() && stage.is_none() {
        Br::Watch
    } else {
        Br::Deny
    };
    row(
        Ow::Any,
        Ag::Deny,
        Tk::Never,
        Hl::Deny,
        browser,
        Pr::LocalOnly,
        Rt::LocalOnly,
        Lk::OffLock,
        Nc::None,
        Rf::BrowserIdOnly,
        false,
        true,
    )
}

fn row_bot_template_install(item: Option<&str>, confirmed: bool, review_all: bool) -> AccessRow {
    if item.is_some() || confirmed || review_all {
        OWNER_LOCAL_OFFLOCK
    } else {
        SEAT_LOCAL_OFFLOCK_HOMELOCK
    }
}

fn row_codex_reset_use(account: Option<&str>) -> AccessRow {
    if account.is_some() {
        OWNER_LOCAL_OFFLOCK
    } else {
        SEAT_LOCAL_OFFLOCK
    }
}

fn row_file_read_op(root: &str) -> AccessRow {
    if root == "data" {
        OWNER_LOCAL_OFFLOCK
    } else {
        OWNER_FWD_OFFLOCK
    }
}

fn row_file_write(root: &str, path: &str) -> AccessRow {
    if root == "data" || crate::files::touches_nunchiro(Path::new(path)) {
        OWNER_LOCAL_OFFLOCK
    } else {
        OWNER_FWD_OFFLOCK
    }
}

fn row_forwarded(inner: &Request) -> AccessRow {
    let peer = access_row(inner).peer_machine;
    row(
        Ow::Any,
        Ag::Deny,
        Tk::Never,
        Hl::Deny,
        Br::Deny,
        peer,
        Rt::Envelope,
        Lk::PreLock,
        Nc::ForwardedInner,
        Rf::None,
        false,
        true,
    )
}

fn row_machine_policy(action: &crate::machines::policy::Action) -> AccessRow {
    use crate::machines::policy::Action;
    match action {
        Action::Propose { .. } => row(
            Ow::SessionOnly,
            Ag::AllowWithCheck,
            Tk::Never,
            Hl::Deny,
            Br::Deny,
            Pr::LocalOnly,
            Rt::LocalOnly,
            Lk::PreLock,
            Nc::None,
            Rf::None,
            false,
            true,
        ),
        Action::Set { .. }
        | Action::When { .. }
        | Action::Link { .. }
        | Action::Unlink { .. }
        | Action::FolderSet { .. } => OWNER_LOCAL_PRELOCK,
    }
}

fn row_permission_answers(on: bool) -> AccessRow {
    if on { ASK_OWNER_FWD } else { AGENT_NO_TOK_FWD }
}

fn row_quit_settings(patch: &crate::api::LifetimePatch) -> AccessRow {
    if crate::account_near::asks_leads_any(patch) {
        ASK_OWNER_FWD
    } else {
        OWNER_FWD_LOCKED
    }
}

fn row_routine(action: &crate::schedule::routine::Action) -> AccessRow {
    if action.is_mutation() {
        OWNER_LOCAL_LOCKED
    } else {
        row(
            Ow::Any,
            Ag::AllowWithCheck,
            Tk::Never,
            Hl::AllowWithCheck,
            Br::Deny,
            Pr::LocalOnly,
            Rt::LocalOnly,
            Lk::Locked,
            Nc::None,
            Rf::LeadPlace,
            false,
            true,
        )
    }
}

fn row_send_text(text: &str) -> AccessRow {
    let browser = if text != "\x1b" && text.contains(['\x1b', '\u{9b}']) {
        Br::Deny
    } else {
        Br::Reply
    };
    row(
        Ow::Any,
        Ag::Allow,
        Tk::Supervised,
        Hl::Deny,
        browser,
        Pr::WritableOnly,
        Rt::Forwardable,
        Lk::Locked,
        Nc::None,
        Rf::None,
        false,
        true,
    )
}

fn row_session_context(refresh: bool) -> AccessRow {
    if refresh {
        OWNER_LOCAL_WINDOW_OFFLOCK
    } else {
        OWNER_RO_WATCH_OFFLOCK
    }
}

fn row_worktree(operation: &str) -> AccessRow {
    let token = match operation {
        "list" => Tk::Read,
        "open" => Tk::Never,
        // `operation` is an open `String`; matches legacy `!tokens::never` + `check_token_reach`.
        _ => Tk::Full,
    };
    row(
        Ow::Any,
        Ag::AllowWithCheck,
        token,
        Hl::Deny,
        Br::Deny,
        Pr::WritableOnly,
        Rt::Forwardable,
        Lk::OffLock,
        Nc::None,
        Rf::None,
        false,
        true,
    )
}

// ---------------------------------------------------------------------------
// Exhaustive sorted live access table (241 variants, NO `_` wildcard arm)
// ---------------------------------------------------------------------------

/// Exhaustive access classification for every `Request` variant in strict
/// alphabetical order (`AccountAdd` .. `Worktree`). No `_` wildcard arm exists:
/// adding a new `Request` variant fails to compile until explicitly classified here.
#[rustfmt::skip]
pub(crate) fn access_row(req: &Request) -> AccessRow {
    use Request::*;
    match req {
        AccountAdd { .. } => OWNER_LOCAL_OFFLOCK, AccountCheck { .. } => OWNER_LOCAL_OFFLOCK, AccountList => OWNER_LOCAL_OFFLOCK,
        AccountRemove { .. } => OWNER_LOCAL_OFFLOCK, AccountRename { .. } => OWNER_LOCAL_OFFLOCK, AccountSignIn { .. } => OWNER_LOCAL_LOCKED,
        AccountSignInCancel { .. } => OWNER_LOCAL_LOCKED, AccountSignInCode { .. } => OWNER_LOCAL_LOCKED, AccountSignInState { .. } => OWNER_LOCAL_LOCKED,
        AccountUsage { .. } => OWNER_RO_OFFLOCK, AcpAgentAdd { .. } => OWNER_LOCAL_OFFLOCK, AcpAgentCheck { .. } => OWNER_LOCAL_OFFLOCK,
        AcpAgentGrant { .. } => OWNER_LOCAL_LOCKED, AcpAgentLogin { .. } => OWNER_LOCAL_OFFLOCK, AcpAgentSignIn { .. } => OWNER_LOCAL_OFFLOCK,
        AcpAgentSignInCancel { .. } => OWNER_LOCAL_OFFLOCK, AcpAgentSignInState { .. } => OWNER_LOCAL_OFFLOCK, AcpAgentSignOut { .. } => OWNER_LOCAL_OFFLOCK,
        AcpAgentStatus { .. } => OWNER_LOCAL_LOCKED, AcpAgentTry { .. } => OWNER_LOCAL_OFFLOCK, AcpAgents => OWNER_LOCAL_OFFLOCK,
        AddMachine { .. } => OWNER_LOCAL_LOCKED, Admit { .. } => ENV_ADMIT, AgentCommandCheck { .. } => OWNER_LOCAL_OFFLOCK,
        AgentCommandGrant { .. } => OWNER_LOCAL_LOCKED, AgentCommandReset { .. } => OWNER_LOCAL_LOCKED, AgentCommandStatus { .. } => OWNER_LOCAL_LOCKED,
        AgentFailover { .. } => AGENT_FAILOVER, AgentGet { .. } => AGENT_READ_RO_LOCKED, AgentKeys { .. } => AGENT_NO_TOK_FWD,
        AgentList { mine } => row_agent_list(*mine), AgentModels => AGENT_MODELS, AgentPermissionGet => OWNER_FWD_LOCKED,
        AgentPermissionSet { .. } => OWNER_FWD_LOCKED, AgentPrompt { .. } => AGENT_SEND_SUP, AgentRead { .. } => AGENT_READ_RO_LOCKED,
        AgentSend { .. } => AGENT_SEND_SUP, AgentUpdateCancel { .. } => OWNER_LOCAL_LOCKED, AgentUpdateStart { .. } => OWNER_LOCAL_LOCKED,
        AgentUpdateState => OWNER_LOCAL_LOCKED, Answer { .. } => AGENT_ANSWER, ApprovalGrant { .. } => ASK_OWNER_LOCAL,
        ApprovalStatus { .. } => AGENT_FULL_LOCAL_LOCKED, BoardAdd { .. } => AGENT_FULL_FWD_LOCKED, BoardColumnsPut { .. } => OWNER_FWD_LOCKED,
        BoardDelete { .. } => OWNER_FWD_LOCKED, BoardDone { .. } => AGENT_FULL_FWD_LOCKED, BoardMove { .. } => AGENT_FULL_FWD_LOCKED,
        BoardPut { .. } => AGENT_FULL_FWD_LOCKED, BoardResolve { .. } => OWNER_LOCAL_LOCKED, BoardSeen { .. } => OWNER_FWD_LOCKED,
        BoardSelf => AGENT_BOARD_SELF, BoardSettingsPut { .. } => OWNER_FWD_LOCKED, BoardSnapshot => AGENT_BOARD_SNAPSHOT,
        BoardSourceGrant { .. } => ASK_OWNER_FWD, BoardSourceMove { .. } => OWNER_FWD_LOCKED, BoardSourceStatus { .. } => OWNER_FWD_LOCKED,
        BoardTaskPut { .. } => AGENT_FULL_FWD_LOCKED, BoardUndo { .. } => OWNER_FWD_LOCKED, BotExport { with_memory, .. } => row_bot_export(*with_memory),
        BotFaceClear { .. } => OWNER_LOCAL_OFFLOCK, BotFaceGet { id, stage, .. } => row_bot_face_get(id.as_deref(), stage.as_deref()), BotFacePropose { .. } => SEAT_LOCAL_OFFLOCK,
        BotFaceSet { .. } => OWNER_LOCAL_OFFLOCK, BotFaceUpload { .. } => OWNER_LOCAL_OFFLOCK, BotMemory { .. } => SEAT_LOCAL_LOCKED_HOMELOCK,
        BotOffer { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, BotTemplateInstall { item, confirmed, review_all, .. } => row_bot_template_install(item.as_deref(), *confirmed, *review_all), BotTemplates => SEAT_LOCAL_OFFLOCK_HOMELOCK,
        Browser { .. } => SEAT_BROWSER, BrowserDone { .. } => DENY_TX_LOCAL_PRELOCK, BrowserNext => DENY_TX_LOCAL_PRELOCK,
        BrowserTaken { .. } => OWNER_LOCAL_PRELOCK, CancelSend { .. } => AGENT_SEND_SUP, ChatPage { .. } => OWNER_RO_WATCH_QUIET_IDLE,
        Close { .. } => AGENT_CLOSE_SUP, CloseIdle { .. } => OWNER_LOCAL_LOCKED, CloseUndo { .. } => OWNER_LOCAL_LOCKED,
        CodexResetLog => OWNER_LOCAL_OFFLOCK, CodexResetRead { .. } => OWNER_LOCAL_OFFLOCK, CodexResetUse { account, .. } => row_codex_reset_use(account.as_deref()),
        CommitDraft { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, DiffFile { .. } => OWNER_FWD_WATCH_OFFLOCK, DiffList { .. } => OWNER_FWD_WATCH_OFFLOCK_IDLE,
        Direct { .. } => OWNER_LOCAL_LOCKED, DraftPutBack { .. } => OWNER_LOCAL_LOCKED, DraftTaken { .. } => OWNER_LOCAL_LOCKED,
        EditorApps => OWNER_LOCAL_LOCKED, Events { .. } => AGENT_EVENTS, Exit => OWNER_FWD_LOCKED,
        ExitBlockers { .. } => OWNER_FWD_LOCKED, ExitIfIdle { .. } => OWNER_FWD_SOCKET, ExtensionsItemFiles { .. } => OWNER_LOCAL_OFFLOCK,
        ExtensionsItemRead { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsItemRemove { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsItemSave { .. } => OWNER_LOCAL_OFFLOCK,
        ExtensionsList => OWNER_LOCAL_OFFLOCK, ExtensionsMcpAdd { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsMcpRemove { .. } => OWNER_LOCAL_OFFLOCK,
        ExtensionsSkillNew { .. } => OWNER_LOCAL_OFFLOCK, FileRead { root, .. } => row_file_read_op(root), FileWrite { root, path, .. } => row_file_write(root, path),
        FilesList { root, .. } => row_file_read_op(root), FilesSearch { root, .. } => row_file_read_op(root), FirstRun => OWNER_LOCAL_OFFLOCK,
        FolderOffer { .. } => DENY_TX_FWD_WINDOW, FolderProbe { .. } => PRELOCK_RO_FULL, FolderRemove { .. } => DENY_TX_FWD_WINDOW,
        ForgetMachine { .. } => OWNER_LOCAL_OFFLOCK, Forwarded { request, .. } => row_forwarded(request), GitCommit { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        GitProviders { .. } => OWNER_LOCAL_OFFLOCK, GitPush { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, HandoffPreview { .. } => OWNER_FWD_OFFLOCK,
        HandoffSend { .. } => OWNER_LOCAL_OFFLOCK, Health => PRELOCK_RO_FULL, Hook { .. } => HOOK_ROW,
        ImagePut { .. } => OWNER_LOCAL_OFFLOCK, Label { .. } => AGENT_FULL_FWD_LOCKED, Layout { .. } => AGENT_LAYOUT,
        LibsEntry { .. } => DENY_TX_LOCAL_PRELOCK, LibsResolve { .. } => DENY_TX_LOCAL_PRELOCK, LimitResume { .. } => OWNER_LOCAL_LOCKED,
        Links => PRELOCK_LINKS, List => AGENT_LIST_RO, MacRunNow { .. } => OWNER_FWD_LOCKED,
        MachineAliases => OWNER_LOCAL_OFFLOCK, MachineDetails { .. } => OWNER_LOCAL_OFFLOCK_QUIET, MachineList => PRELOCK_MACHINE_LIST,
        MachineMetaSet { .. } => OWNER_LOCAL_LOCKED, MachinePolicy { action } => row_machine_policy(action), MachineProbe { .. } => OWNER_LOCAL_OFFLOCK,
        MachineSet { .. } => OWNER_LOCAL_LOCKED, MachineSettings { .. } => ENV_MACHINE_SETTINGS, MachineShare => OWNER_LOCAL_OFFLOCK,
        MachineStart { .. } => ENV_MACHINE_START, MachineStatus { .. } => OWNER_FWD_PRELOCK_QUIET, MachineTrust { .. } => OWNER_LOCAL_OFFLOCK,
        MemoryWaitCancel { .. } => OWNER_LOCAL_OFFLOCK, MemoryWaitGo { .. } => OWNER_LOCAL_OFFLOCK, MemoryWaitList => OWNER_LOCAL_OFFLOCK_QUIET,
        Note { .. } => SEAT_LEDGER_LEAD, OpenInEditor { .. } => OWNER_LOCAL_LOCKED, OutboxSpend { .. } => SEAT_LOCAL_LOCKED_HOMELOCK,
        OutboxStage { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, PageAsk { .. } => OWNER_LOCAL_OFFLOCK, PageGet { .. } => SEAT_PAGE_BOT,
        PageList => SEAT_PAGE_BOT, PagePut { .. } => SEAT_LOCAL_OFFLOCK_HOMELOCK, PermissionAnswers { on, .. } => row_permission_answers(*on),
        PlaceExplain { .. } => PRELOCK_PLACE_EXPLAIN, PlaceStart { .. } => ENV_PLACE_START, Plugin { .. } => OWNER_LOCAL_OFFLOCK,
        PrBranch { .. } => OWNER_LOCAL_WINDOW_IDLE, PrChip { .. } => OWNER_FWD_WATCH_OFFLOCK, PrCreate { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrDraft { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrFront { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrList { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrLive { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrLiveSet { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrMerge { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrView { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrWatch { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrWrite { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrWriteCancel { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, ProblemFix { .. } => OWNER_LOCAL_OFFLOCK, ProjectClone { .. } => OWNER_FWD_LOCKED,
        ProjectCloneCancel { .. } => OWNER_FWD_LOCKED, ProjectCloneState { .. } => OWNER_FWD_LOCKED, ProjectCreate { .. } => OWNER_LOCAL_OFFLOCK,
        ProjectFolders => OWNER_FWD_OFFLOCK, ProjectIconGet { .. } => OWNER_FWD_LOCKED, ProjectIconSet { .. } => OWNER_FWD_LOCKED,
        ProjectLocate { .. } => OWNER_FWD_OFFLOCK, QueueConnect => OWNER_FWD_IDLE_QUIET, QuitSettings { patch } => row_quit_settings(patch),
        Read { .. } => AGENT_READ_RO_WATCH, ReceiptUndo { .. } => OWNER_LOCAL_LOCKED, Remote { .. } => ENV_REMOTE, RemoteService { .. } => RELAY_SERVICE,
        Resize { .. } => AGENT_FULL_FWD_LOCKED, Role { .. } => SEAT_LOCAL_OFFLOCK_HOMELOCK, RoomAnswer { .. } => AGENT_ROOM_READ_TOK,
        RoomCheck { .. } => AGENT_ROOM_READ_TOK, RoomPin { .. } => DENY_TX_FWD_ROOM_PIN, RoomRead { .. } => DENY_TX_FWD_ROOM_READ,
        RoomReply { .. } => AGENT_ROOM_SUP_TOK, RoomSend { .. } => AGENT_ROOM_SUP_TOK, RoomThread { .. } => AGENT_ROOM_READ_TOK,
        Routine { action } => row_routine(action), ScheduleAdd { .. } => OWNER_LOCAL_LOCKED, ScheduleChange { .. } => SEAT_LOCAL_LOCKED_HOMELOCK,
        ScheduleList => SEAT_SCHEDULE_LIST, SchedulePause { .. } => OWNER_LOCAL_LOCKED, SchedulePrecheck { .. } => OWNER_LOCAL_LOCKED,
        SchedulePropose { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, ScheduleRemove { .. } => OWNER_LOCAL_LOCKED, ScheduleRunNow { .. } => OWNER_LOCAL_OFFLOCK,
        SendAttach { .. } => OWNER_LOCAL_LOCKED, SendDetach { .. } => OWNER_LOCAL_LOCKED, SendKeys { .. } => AGENT_NO_TOK_FWD,
        SendLater { .. } => OWNER_LOCAL_LOCKED, SendNow { .. } => OWNER_LOCAL_LOCKED, SendText { text, .. } => row_send_text(text),
        SessionContext { refresh, .. } => row_session_context(*refresh), SessionTidy { .. } => SEAT_SESSION_TIDY, SetMode { .. } => OWNER_FWD_LOCKED,
        SetupGrant { .. } => OWNER_LOCAL_OFFLOCK, SetupStatus { .. } => OWNER_LOCAL_OFFLOCK, SkillPropose { .. } => SEAT_LOCAL_LOCKED,
        SkillUndo { .. } => OWNER_LOCAL_LOCKED, Snapshot => AGENT_SNAPSHOT_RO, Start { .. } => AGENT_START_SUP,
        StartAnyway { .. } => ENV_START_ANYWAY, StartOrWait { .. } => ENV_START_OR_WAIT, SteerNow { .. } => AGENT_STEER,
        StepShot { .. } => OWNER_LOCAL_OFFLOCK, Stop => AGENT_STOP, Subagents { .. } => OWNER_LOCAL_WINDOW_WATCH,
        SwitchModel { .. } => OWNER_FWD_OFFLOCK, TakeBack { .. } => OWNER_LOCAL_LOCKED, Task { .. } => SEAT_LEDGER_LEAD,
        TeamOpen { .. } => SEAT_TEAM_OPEN, TokenCreate { .. } => OWNER_LOCAL_SOCKET, TokenList => OWNER_LOCAL_SOCKET_QUIET,
        TokenRevoke { .. } => OWNER_LOCAL_SOCKET, TreeEdit { .. } => OWNER_FWD_OFFLOCK, TreeGet => OWNER_FWD_WATCH_IDLE,
        Trigger { .. } => TRIGGER_ROW, TriggerPropose { .. } => SEAT_LOCAL_LOCKED, Typing { .. } => OWNER_LOCAL_LOCKED,
        UsageDetail { .. } => OWNER_RO_OFFLOCK, UserCommands { .. } => OWNER_LOCAL_WATCH_OFFLOCK, WidgetAct { .. } => OWNER_LOCAL_OFFLOCK,
        WidgetList => OWNER_LOCAL_IDLE, WidgetPage { .. } => OWNER_LOCAL_LOCKED, WidgetPageData { .. } => OWNER_LOCAL_LOCKED,
        WidgetRun { .. } => OWNER_LOCAL_LOCKED, WindowAnswer { .. } => RELAY_WINDOW_ANSWER, WindowAuth => APP_WINDOW_AUTH,
        Worktree { operation, .. } => row_worktree(operation),
    }
}

/// Exhaustive canonical PascalCase variant name for every `Request` (no `_` wildcard arm,
/// strict alphabetical order). Used for snapshot generation and access-table test diagnostics.
#[cfg_attr(not(test), allow(dead_code))]
#[rustfmt::skip]
pub(crate) fn variant_name(req: &Request) -> &'static str {
    use Request::*;
    match req {
        AccountAdd { .. } => "AccountAdd", AccountCheck { .. } => "AccountCheck", AccountList => "AccountList", AccountRemove { .. } => "AccountRemove",
        AccountRename { .. } => "AccountRename", AccountSignIn { .. } => "AccountSignIn", AccountSignInCancel { .. } => "AccountSignInCancel", AccountSignInCode { .. } => "AccountSignInCode",
        AccountSignInState { .. } => "AccountSignInState", AccountUsage { .. } => "AccountUsage", AcpAgentAdd { .. } => "AcpAgentAdd", AcpAgentCheck { .. } => "AcpAgentCheck",
        AcpAgentGrant { .. } => "AcpAgentGrant", AcpAgentLogin { .. } => "AcpAgentLogin", AcpAgentSignIn { .. } => "AcpAgentSignIn", AcpAgentSignInCancel { .. } => "AcpAgentSignInCancel",
        AcpAgentSignInState { .. } => "AcpAgentSignInState", AcpAgentSignOut { .. } => "AcpAgentSignOut", AcpAgentStatus { .. } => "AcpAgentStatus", AcpAgentTry { .. } => "AcpAgentTry",
        AcpAgents => "AcpAgents", AddMachine { .. } => "AddMachine", Admit { .. } => "Admit", AgentCommandCheck { .. } => "AgentCommandCheck",
        AgentCommandGrant { .. } => "AgentCommandGrant", AgentCommandReset { .. } => "AgentCommandReset", AgentCommandStatus { .. } => "AgentCommandStatus", AgentFailover { .. } => "AgentFailover",
        AgentGet { .. } => "AgentGet", AgentKeys { .. } => "AgentKeys", AgentList { .. } => "AgentList", AgentModels => "AgentModels",
        AgentPermissionGet => "AgentPermissionGet", AgentPermissionSet { .. } => "AgentPermissionSet", AgentPrompt { .. } => "AgentPrompt", AgentRead { .. } => "AgentRead",
        AgentSend { .. } => "AgentSend", AgentUpdateCancel { .. } => "AgentUpdateCancel", AgentUpdateStart { .. } => "AgentUpdateStart", AgentUpdateState => "AgentUpdateState",
        Answer { .. } => "Answer", ApprovalGrant { .. } => "ApprovalGrant", ApprovalStatus { .. } => "ApprovalStatus", BoardAdd { .. } => "BoardAdd",
        BoardColumnsPut { .. } => "BoardColumnsPut", BoardDelete { .. } => "BoardDelete", BoardDone { .. } => "BoardDone", BoardMove { .. } => "BoardMove",
        BoardPut { .. } => "BoardPut", BoardResolve { .. } => "BoardResolve", BoardSeen { .. } => "BoardSeen", BoardSelf => "BoardSelf",
        BoardSettingsPut { .. } => "BoardSettingsPut", BoardSnapshot => "BoardSnapshot", BoardSourceGrant { .. } => "BoardSourceGrant", BoardSourceMove { .. } => "BoardSourceMove",
        BoardSourceStatus { .. } => "BoardSourceStatus", BoardTaskPut { .. } => "BoardTaskPut", BoardUndo { .. } => "BoardUndo", BotExport { .. } => "BotExport",
        BotFaceClear { .. } => "BotFaceClear", BotFaceGet { .. } => "BotFaceGet", BotFacePropose { .. } => "BotFacePropose", BotFaceSet { .. } => "BotFaceSet",
        BotFaceUpload { .. } => "BotFaceUpload", BotMemory { .. } => "BotMemory", BotOffer { .. } => "BotOffer", BotTemplateInstall { .. } => "BotTemplateInstall",
        BotTemplates => "BotTemplates", Browser { .. } => "Browser", BrowserDone { .. } => "BrowserDone", BrowserNext => "BrowserNext",
        BrowserTaken { .. } => "BrowserTaken", CancelSend { .. } => "CancelSend", ChatPage { .. } => "ChatPage", Close { .. } => "Close",
        CloseIdle { .. } => "CloseIdle", CloseUndo { .. } => "CloseUndo", CodexResetLog => "CodexResetLog", CodexResetRead { .. } => "CodexResetRead",
        CodexResetUse { .. } => "CodexResetUse", CommitDraft { .. } => "CommitDraft", DiffFile { .. } => "DiffFile", DiffList { .. } => "DiffList",
        Direct { .. } => "Direct", DraftPutBack { .. } => "DraftPutBack", DraftTaken { .. } => "DraftTaken", EditorApps => "EditorApps",
        Events { .. } => "Events", Exit => "Exit", ExitBlockers { .. } => "ExitBlockers", ExitIfIdle { .. } => "ExitIfIdle",
        ExtensionsItemFiles { .. } => "ExtensionsItemFiles", ExtensionsItemRead { .. } => "ExtensionsItemRead", ExtensionsItemRemove { .. } => "ExtensionsItemRemove", ExtensionsItemSave { .. } => "ExtensionsItemSave",
        ExtensionsList => "ExtensionsList", ExtensionsMcpAdd { .. } => "ExtensionsMcpAdd", ExtensionsMcpRemove { .. } => "ExtensionsMcpRemove", ExtensionsSkillNew { .. } => "ExtensionsSkillNew",
        FileRead { .. } => "FileRead", FileWrite { .. } => "FileWrite", FilesList { .. } => "FilesList", FilesSearch { .. } => "FilesSearch",
        FirstRun => "FirstRun", FolderOffer { .. } => "FolderOffer", FolderProbe { .. } => "FolderProbe", FolderRemove { .. } => "FolderRemove",
        ForgetMachine { .. } => "ForgetMachine", Forwarded { .. } => "Forwarded", GitCommit { .. } => "GitCommit", GitProviders { .. } => "GitProviders",
        GitPush { .. } => "GitPush", HandoffPreview { .. } => "HandoffPreview", HandoffSend { .. } => "HandoffSend", Health => "Health",
        Hook { .. } => "Hook", ImagePut { .. } => "ImagePut", Label { .. } => "Label", Layout { .. } => "Layout",
        LibsEntry { .. } => "LibsEntry", LibsResolve { .. } => "LibsResolve", LimitResume { .. } => "LimitResume", Links => "Links",
        List => "List", MacRunNow { .. } => "MacRunNow", MachineAliases => "MachineAliases", MachineDetails { .. } => "MachineDetails",
        MachineList => "MachineList", MachineMetaSet { .. } => "MachineMetaSet", MachinePolicy { .. } => "MachinePolicy", MachineProbe { .. } => "MachineProbe",
        MachineSet { .. } => "MachineSet", MachineSettings { .. } => "MachineSettings", MachineShare => "MachineShare", MachineStart { .. } => "MachineStart",
        MachineStatus { .. } => "MachineStatus", MachineTrust { .. } => "MachineTrust", MemoryWaitCancel { .. } => "MemoryWaitCancel", MemoryWaitGo { .. } => "MemoryWaitGo",
        MemoryWaitList => "MemoryWaitList", Note { .. } => "Note", OpenInEditor { .. } => "OpenInEditor", OutboxSpend { .. } => "OutboxSpend",
        OutboxStage { .. } => "OutboxStage", PageAsk { .. } => "PageAsk", PageGet { .. } => "PageGet", PageList => "PageList",
        PagePut { .. } => "PagePut", PermissionAnswers { .. } => "PermissionAnswers", PlaceExplain { .. } => "PlaceExplain", PlaceStart { .. } => "PlaceStart",
        Plugin { .. } => "Plugin", PrBranch { .. } => "PrBranch", PrChip { .. } => "PrChip", PrCreate { .. } => "PrCreate",
        PrDraft { .. } => "PrDraft", PrFront { .. } => "PrFront", PrList { .. } => "PrList", PrLive { .. } => "PrLive",
        PrLiveSet { .. } => "PrLiveSet", PrMerge { .. } => "PrMerge", PrView { .. } => "PrView", PrWatch { .. } => "PrWatch",
        PrWrite { .. } => "PrWrite", PrWriteCancel { .. } => "PrWriteCancel", ProblemFix { .. } => "ProblemFix", ProjectClone { .. } => "ProjectClone",
        ProjectCloneCancel { .. } => "ProjectCloneCancel", ProjectCloneState { .. } => "ProjectCloneState", ProjectCreate { .. } => "ProjectCreate", ProjectFolders => "ProjectFolders",
        ProjectIconGet { .. } => "ProjectIconGet", ProjectIconSet { .. } => "ProjectIconSet", ProjectLocate { .. } => "ProjectLocate", QueueConnect => "QueueConnect",
        QuitSettings { .. } => "QuitSettings", Read { .. } => "Read", ReceiptUndo { .. } => "ReceiptUndo", Remote { .. } => "Remote", RemoteService { .. } => "RemoteService",
        Resize { .. } => "Resize", Role { .. } => "Role", RoomAnswer { .. } => "RoomAnswer", RoomCheck { .. } => "RoomCheck",
        RoomPin { .. } => "RoomPin", RoomRead { .. } => "RoomRead", RoomReply { .. } => "RoomReply", RoomSend { .. } => "RoomSend",
        RoomThread { .. } => "RoomThread", Routine { .. } => "Routine", ScheduleAdd { .. } => "ScheduleAdd", ScheduleChange { .. } => "ScheduleChange",
        ScheduleList => "ScheduleList", SchedulePause { .. } => "SchedulePause", SchedulePrecheck { .. } => "SchedulePrecheck", SchedulePropose { .. } => "SchedulePropose",
        ScheduleRemove { .. } => "ScheduleRemove", ScheduleRunNow { .. } => "ScheduleRunNow", SendAttach { .. } => "SendAttach", SendDetach { .. } => "SendDetach",
        SendKeys { .. } => "SendKeys", SendLater { .. } => "SendLater", SendNow { .. } => "SendNow", SendText { .. } => "SendText",
        SessionContext { .. } => "SessionContext", SessionTidy { .. } => "SessionTidy", SetMode { .. } => "SetMode", SetupGrant { .. } => "SetupGrant",
        SetupStatus { .. } => "SetupStatus", SkillPropose { .. } => "SkillPropose", SkillUndo { .. } => "SkillUndo", Snapshot => "Snapshot",
        Start { .. } => "Start", StartAnyway { .. } => "StartAnyway", StartOrWait { .. } => "StartOrWait", SteerNow { .. } => "SteerNow",
        StepShot { .. } => "StepShot", Stop => "Stop", Subagents { .. } => "Subagents", SwitchModel { .. } => "SwitchModel",
        TakeBack { .. } => "TakeBack", Task { .. } => "Task", TeamOpen { .. } => "TeamOpen", TokenCreate { .. } => "TokenCreate",
        TokenList => "TokenList", TokenRevoke { .. } => "TokenRevoke", TreeEdit { .. } => "TreeEdit", TreeGet => "TreeGet",
        Trigger { .. } => "Trigger", TriggerPropose { .. } => "TriggerPropose", Typing { .. } => "Typing", UsageDetail { .. } => "UsageDetail",
        UserCommands { .. } => "UserCommands", WidgetAct { .. } => "WidgetAct", WidgetList => "WidgetList", WidgetPage { .. } => "WidgetPage",
        WidgetPageData { .. } => "WidgetPageData", WidgetRun { .. } => "WidgetRun", WindowAnswer { .. } => "WindowAnswer", WindowAuth => "WindowAuth",
        Worktree { .. } => "Worktree",
    }
}
