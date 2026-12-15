//! Exhaustive default-deny request access table over `Request` (delegating migrated domain sub-enums, ADR 0002).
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
        hands: HandsAccess::Deny,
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

// Owner-only, forwardable on read-only peer links (pure session reads: chat feed and context)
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
// Machine pre-lock read-only / discovery rows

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

// ---------------------------------------------------------------------------
// Payload-sensitive row helpers (each small, pure, and explicit)
// ---------------------------------------------------------------------------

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
        AgentModels => AGENT_MODELS, AgentUpdateCancel { .. } => OWNER_LOCAL_LOCKED, AgentUpdateStart { .. } => OWNER_LOCAL_LOCKED,
        AgentUpdateState => OWNER_LOCAL_LOCKED, Approval(req) => req.access(), BoardAdd { .. } => AGENT_FULL_FWD_LOCKED,
        BoardColumnsPut { .. } => OWNER_FWD_LOCKED, BoardDelete { .. } => OWNER_FWD_LOCKED, BoardDone { .. } => AGENT_FULL_FWD_LOCKED,
        BoardMove { .. } => AGENT_FULL_FWD_LOCKED, BoardPut { .. } => AGENT_FULL_FWD_LOCKED, BoardResolve { .. } => OWNER_LOCAL_LOCKED,
        BoardSeen { .. } => OWNER_FWD_LOCKED, BoardSelf => AGENT_BOARD_SELF, BoardSettingsPut { .. } => OWNER_FWD_LOCKED,
        BoardSnapshot => AGENT_BOARD_SNAPSHOT, BoardSourceGrant { .. } => ASK_OWNER_FWD, BoardSourceMove { .. } => OWNER_FWD_LOCKED,
        BoardSourceStatus { .. } => OWNER_FWD_LOCKED, BoardTaskPut { .. } => AGENT_FULL_FWD_LOCKED, BoardUndo { .. } => OWNER_FWD_LOCKED,
        BotExport { with_memory, .. } => row_bot_export(*with_memory), BotFaceClear { .. } => OWNER_LOCAL_OFFLOCK, BotFaceGet { id, stage, .. } => row_bot_face_get(id.as_deref(), stage.as_deref()),
        BotFacePropose { .. } => SEAT_LOCAL_OFFLOCK, BotFaceSet { .. } => OWNER_LOCAL_OFFLOCK, BotFaceUpload { .. } => OWNER_LOCAL_OFFLOCK,
        BotMemory { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, BotOffer { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, BotTemplateInstall { item, confirmed, review_all, .. } => row_bot_template_install(item.as_deref(), *confirmed, *review_all),
        BotTemplates => SEAT_LOCAL_OFFLOCK_HOMELOCK, Chat(req) => req.access(), CodexResetLog => OWNER_LOCAL_OFFLOCK,
        CodexResetRead { .. } => OWNER_LOCAL_OFFLOCK, CodexResetUse { account, .. } => row_codex_reset_use(account.as_deref()), CommitDraft { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        EditorApps => OWNER_LOCAL_LOCKED, Exit => OWNER_FWD_LOCKED, ExitBlockers { .. } => OWNER_FWD_LOCKED,
        ExitIfIdle { .. } => OWNER_FWD_SOCKET, ExtensionsItemFiles { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsItemRead { .. } => OWNER_LOCAL_OFFLOCK,
        ExtensionsItemRemove { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsItemSave { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsList => OWNER_LOCAL_OFFLOCK,
        ExtensionsMcpAdd { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsMcpRemove { .. } => OWNER_LOCAL_OFFLOCK, ExtensionsSkillNew { .. } => OWNER_LOCAL_OFFLOCK,
        FileRead { root, .. } => row_file_read_op(root), FileWrite { root, path, .. } => row_file_write(root, path), FilesList { root, .. } => row_file_read_op(root),
        FilesSearch { root, .. } => row_file_read_op(root), FirstRun => OWNER_LOCAL_OFFLOCK, GitCommit { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        GitProviders { .. } => OWNER_LOCAL_OFFLOCK, GitPush { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, Layout { .. } => AGENT_LAYOUT,
        LibsEntry { .. } => DENY_TX_LOCAL_PRELOCK, LibsResolve { .. } => DENY_TX_LOCAL_PRELOCK, Machine(req) => req.access(),
        Note { .. } => SEAT_LEDGER_LEAD, OpenInEditor { .. } => OWNER_LOCAL_LOCKED, Permission(req) => req.access(),
        Plugin { .. } => OWNER_LOCAL_OFFLOCK, PrBranch { .. } => OWNER_LOCAL_WINDOW_IDLE, PrChip { .. } => OWNER_FWD_WATCH_OFFLOCK,
        PrCreate { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrDraft { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrFront { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrList { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrLive { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrLiveSet { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrMerge { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrView { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrWatch { .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
        PrWrite { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, PrWriteCancel { .. } => OWNER_LOCAL_WINDOW_OFFLOCK, ProblemFix { .. } => OWNER_LOCAL_OFFLOCK,
        ProjectClone { .. } => OWNER_FWD_LOCKED, ProjectCloneCancel { .. } => OWNER_FWD_LOCKED, ProjectCloneState { .. } => OWNER_FWD_LOCKED,
        ProjectCreate { .. } => OWNER_LOCAL_OFFLOCK, ProjectFolders => OWNER_FWD_OFFLOCK, ProjectIconGet { .. } => OWNER_FWD_LOCKED,
        ProjectIconSet { .. } => OWNER_FWD_LOCKED, ProjectLocate { .. } => OWNER_FWD_OFFLOCK, QuitSettings { patch } => row_quit_settings(patch),
        ReceiptUndo { .. } => OWNER_LOCAL_LOCKED, Role { .. } => SEAT_LOCAL_OFFLOCK_HOMELOCK, RoomAnswer { .. } => AGENT_ROOM_READ_TOK,
        RoomCheck { .. } => AGENT_ROOM_READ_TOK, RoomPin { .. } => DENY_TX_FWD_ROOM_PIN, RoomRead { .. } => DENY_TX_FWD_ROOM_READ,
        RoomReply { .. } => AGENT_ROOM_SUP_TOK, RoomSend { .. } => AGENT_ROOM_SUP_TOK, RoomThread { .. } => AGENT_ROOM_READ_TOK,
        Routine { action } => row_routine(action), ScheduleAdd { .. } => OWNER_LOCAL_LOCKED, ScheduleChange { .. } => SEAT_LOCAL_LOCKED_HOMELOCK,
        ScheduleList => SEAT_SCHEDULE_LIST, SchedulePause { .. } => OWNER_LOCAL_LOCKED, SchedulePrecheck { .. } => OWNER_LOCAL_LOCKED,
        SchedulePropose { .. } => SEAT_LOCAL_LOCKED_HOMELOCK, ScheduleRemove { .. } => OWNER_LOCAL_LOCKED, ScheduleRunNow { .. } => OWNER_LOCAL_OFFLOCK,
        Session(req) => req.access(), SkillPropose { .. } => SEAT_LOCAL_LOCKED, SkillUndo { .. } => OWNER_LOCAL_LOCKED,
        Stop => AGENT_STOP, Task { .. } => SEAT_LEDGER_LEAD, TeamOpen { .. } => SEAT_TEAM_OPEN,
        Token(req) => req.access(), TreeEdit { .. } => OWNER_FWD_OFFLOCK, TreeGet => OWNER_FWD_WATCH_IDLE,
        Trigger { .. } => TRIGGER_ROW, TriggerPropose { .. } => SEAT_LOCAL_LOCKED, UsageDetail { .. } => OWNER_RO_OFFLOCK,
        UserCommands { .. } => OWNER_LOCAL_WATCH_OFFLOCK, WidgetAct { .. } => OWNER_LOCAL_OFFLOCK, WidgetList => OWNER_LOCAL_IDLE,
        WidgetPage { .. } => OWNER_LOCAL_LOCKED, WidgetPageData { .. } => OWNER_LOCAL_LOCKED, WidgetRun { .. } => OWNER_LOCAL_LOCKED,
        WindowAuth => APP_WINDOW_AUTH, Worktree { operation, .. } => row_worktree(operation),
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
        AcpAgents => "AcpAgents", AgentModels => "AgentModels", AgentUpdateCancel { .. } => "AgentUpdateCancel", AgentUpdateStart { .. } => "AgentUpdateStart",
        AgentUpdateState => "AgentUpdateState", Approval(req) => req.variant_name(), BoardAdd { .. } => "BoardAdd", BoardColumnsPut { .. } => "BoardColumnsPut",
        BoardDelete { .. } => "BoardDelete", BoardDone { .. } => "BoardDone", BoardMove { .. } => "BoardMove", BoardPut { .. } => "BoardPut",
        BoardResolve { .. } => "BoardResolve", BoardSeen { .. } => "BoardSeen", BoardSelf => "BoardSelf", BoardSettingsPut { .. } => "BoardSettingsPut",
        BoardSnapshot => "BoardSnapshot", BoardSourceGrant { .. } => "BoardSourceGrant", BoardSourceMove { .. } => "BoardSourceMove", BoardSourceStatus { .. } => "BoardSourceStatus",
        BoardTaskPut { .. } => "BoardTaskPut", BoardUndo { .. } => "BoardUndo", BotExport { .. } => "BotExport", BotFaceClear { .. } => "BotFaceClear",
        BotFaceGet { .. } => "BotFaceGet", BotFacePropose { .. } => "BotFacePropose", BotFaceSet { .. } => "BotFaceSet", BotFaceUpload { .. } => "BotFaceUpload",
        BotMemory { .. } => "BotMemory", BotOffer { .. } => "BotOffer", BotTemplateInstall { .. } => "BotTemplateInstall", BotTemplates => "BotTemplates",
        Chat(req) => req.variant_name(), CodexResetLog => "CodexResetLog", CodexResetRead { .. } => "CodexResetRead", CodexResetUse { .. } => "CodexResetUse",
        CommitDraft { .. } => "CommitDraft", EditorApps => "EditorApps", Exit => "Exit", ExitBlockers { .. } => "ExitBlockers",
        ExitIfIdle { .. } => "ExitIfIdle", ExtensionsItemFiles { .. } => "ExtensionsItemFiles", ExtensionsItemRead { .. } => "ExtensionsItemRead", ExtensionsItemRemove { .. } => "ExtensionsItemRemove",
        ExtensionsItemSave { .. } => "ExtensionsItemSave", ExtensionsList => "ExtensionsList", ExtensionsMcpAdd { .. } => "ExtensionsMcpAdd", ExtensionsMcpRemove { .. } => "ExtensionsMcpRemove",
        ExtensionsSkillNew { .. } => "ExtensionsSkillNew", FileRead { .. } => "FileRead", FileWrite { .. } => "FileWrite", FilesList { .. } => "FilesList",
        FilesSearch { .. } => "FilesSearch", FirstRun => "FirstRun", GitCommit { .. } => "GitCommit", GitProviders { .. } => "GitProviders",
        GitPush { .. } => "GitPush", Layout { .. } => "Layout", LibsEntry { .. } => "LibsEntry", LibsResolve { .. } => "LibsResolve",
        Machine(req) => req.variant_name(), Note { .. } => "Note", OpenInEditor { .. } => "OpenInEditor", Permission(req) => req.variant_name(),
        Plugin { .. } => "Plugin", PrBranch { .. } => "PrBranch", PrChip { .. } => "PrChip", PrCreate { .. } => "PrCreate",
        PrDraft { .. } => "PrDraft", PrFront { .. } => "PrFront", PrList { .. } => "PrList", PrLive { .. } => "PrLive",
        PrLiveSet { .. } => "PrLiveSet", PrMerge { .. } => "PrMerge", PrView { .. } => "PrView", PrWatch { .. } => "PrWatch",
        PrWrite { .. } => "PrWrite", PrWriteCancel { .. } => "PrWriteCancel", ProblemFix { .. } => "ProblemFix", ProjectClone { .. } => "ProjectClone",
        ProjectCloneCancel { .. } => "ProjectCloneCancel", ProjectCloneState { .. } => "ProjectCloneState", ProjectCreate { .. } => "ProjectCreate", ProjectFolders => "ProjectFolders",
        ProjectIconGet { .. } => "ProjectIconGet", ProjectIconSet { .. } => "ProjectIconSet", ProjectLocate { .. } => "ProjectLocate", QuitSettings { .. } => "QuitSettings",
        ReceiptUndo { .. } => "ReceiptUndo", Role { .. } => "Role", RoomAnswer { .. } => "RoomAnswer", RoomCheck { .. } => "RoomCheck",
        RoomPin { .. } => "RoomPin", RoomRead { .. } => "RoomRead", RoomReply { .. } => "RoomReply", RoomSend { .. } => "RoomSend",
        RoomThread { .. } => "RoomThread", Routine { .. } => "Routine", ScheduleAdd { .. } => "ScheduleAdd", ScheduleChange { .. } => "ScheduleChange",
        ScheduleList => "ScheduleList", SchedulePause { .. } => "SchedulePause", SchedulePrecheck { .. } => "SchedulePrecheck", SchedulePropose { .. } => "SchedulePropose",
        ScheduleRemove { .. } => "ScheduleRemove", ScheduleRunNow { .. } => "ScheduleRunNow", Session(req) => req.variant_name(), SkillPropose { .. } => "SkillPropose",
        SkillUndo { .. } => "SkillUndo", Stop => "Stop", Task { .. } => "Task", TeamOpen { .. } => "TeamOpen",
        Token(req) => req.variant_name(), TreeEdit { .. } => "TreeEdit", TreeGet => "TreeGet", Trigger { .. } => "Trigger",
        TriggerPropose { .. } => "TriggerPropose", UsageDetail { .. } => "UsageDetail", UserCommands { .. } => "UserCommands", WidgetAct { .. } => "WidgetAct",
        WidgetList => "WidgetList", WidgetPage { .. } => "WidgetPage", WidgetPageData { .. } => "WidgetPageData", WidgetRun { .. } => "WidgetRun",
        WindowAuth => "WindowAuth", Worktree { .. } => "Worktree",
    }
}
