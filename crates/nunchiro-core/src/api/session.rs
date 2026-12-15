//! Domain sub-enum for session lifecycle, starts, agent CLI operations, model switching, and
//! session events (ADR 0002, ADR 0004).
//!
//! Kept in `nunchiro-core::api` because `StartAnyway` and `StartOrWait` wrap `Box<Request>`.
use super::{Request, StartSession};
use nunchiro_vocab::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, HomeLockedAccess, LockKind, NestedCheck,
    OwnerAccess, PeerAccess, ResponseFilter, RouteKind, TokenAccess,
};
use nunchiro_wire::flat::{read_unique_map, take_default, take_opt, take_typed};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `SessionReq`.
pub const SESSION_ALL_OPS: &[&str] = &[
    "folder_offer",
    "folder_remove",
    "agent_send",
    "agent_prompt",
    "agent_keys",
    "agent_read",
    "agent_get",
    "agent_failover",
    "events",
    "start",
    "start_anyway",
    "start_or_wait",
    "memory_wait_list",
    "memory_wait_go",
    "memory_wait_cancel",
    "mac_run_now",
    "list",
    "snapshot",
    "read",
    "resize",
    "close",
    "close_idle",
    "session_tidy",
    "close_undo",
    "label",
    "hook",
    "switch_model",
    "agent_list",
    "limit_resume",
];

/// Request sub-enum for session lifecycle, starts, memory waits, agent IPC, and events.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SessionReq {
    /// The window's composer, before it sends a message: only the words the owner typed in it (no pasted text, handoff
    /// context or image path). The folders they name become the Assistant's for this run (`folder_grant`; window only);
    /// the window holds its message until they are in.
    FolderOffer {
        id: String,
        text: String,
    },
    /// The window's Remove on the Assistant's folder line: the run's grant to `folder` ends (window only).
    FolderRemove {
        id: String,
        folder: PathBuf,
    },
    AgentSend {
        id: String,
        text: String,
    },
    AgentPrompt {
        id: String,
        text: String,
    },
    AgentKeys {
        id: String,
        keys: Vec<String>,
    },
    AgentRead {
        id: String,
        source: String,
        lines: usize,
    },
    AgentGet {
        id: String,
    },
    /// ORCH-2 §2.6, §3.7 (O2-10): continue a seat's conversation on another permitted account or switch its model.
    AgentFailover {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// Ticket 573 slice 2: the event log after `since` (`None`: none yet, only the cursor). A session's token sees its
    /// own project's events only; the owner sees all, or `project`'s.
    Events {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<u64>,
    },
    Start {
        session: StartSession,
        /// Existing managed worktree of `session.project`; absent keeps the normal start path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<PathBuf>,
        /// Ticket 573: `agent start --env KEY=VALUE`, for this start only (a restart or switch does not carry it).
        /// The core takes only allow-list names and refuses secret words (`sessions::check_start_env`, ticket 595).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        /// Ticket 573 slice 2 (Orca): a start retried with the same receipt returns the first start's session.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<String>,
    },
    /// `agent start --anyway`: the owner's `Start` (the only request it carries) that a memory-pressure hold lets
    /// through (`pressure::check`). A session's own token asking it is refused.
    StartAnyway {
        start: Box<Request>,
    },
    /// The window's start that waits for memory when it is held (`pressure::wait`), instead of being refused. Window
    /// only; its other starts keep the refusal and their Start anyway.
    StartOrWait {
        start: Box<Request>,
    },
    /// The starts waiting for memory (owner only).
    MemoryWaitList,
    /// The owner's Start anyway on a waiting start.
    MemoryWaitGo {
        id: String,
    },
    /// The owner's Cancel of a waiting start.
    MemoryWaitCancel {
        id: String,
    },
    /// The owner's Run now on a session waiting for the Mac (`governor`): its waiting heavy work runs at once.
    MacRunNow {
        id: String,
    },
    List,
    Snapshot,
    Read {
        id: String,
        #[serde(default)]
        after: u64,
    },
    Resize {
        id: String,
        cols: u16,
        rows: u16,
    },
    Close {
        id: String,
    },
    /// Ticket 1130 C6: close for a restart only while the session is idle; refused while a turn runs or it waits for
    /// the owner, in the same lock as the close, so the window never ends a turn that started after it looked.
    CloseIdle {
        id: String,
    },
    /// Ticket 1113: a lead tidies a session; uncertain work needs an owner card.
    SessionTidy {
        id: String,
        why: String,
    },
    CloseUndo {
        id: String,
    },
    Label {
        id: String,
        label: String,
    },
    Hook {
        id: String,
        event: String,
        payload: Value,
    },
    /// v1a-10: owner only. Claude replies `delivery` (the switch runs as one send row); Codex restarts into
    /// the same conversation and replies `started` with the replacing session.
    SwitchModel {
        id: String,
        model: Option<String>,
        effort: Option<String>,
        /// W35 picker: a Claude session's fast mode, applied by a restart into the same conversation (Claude Code's own
        /// `/fast` saves the choice into the user's settings for every session). Replies `started`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fast: Option<bool>,
        /// W35 picker: ultracode, typed as `/effort ultracode on|off` (session only in Claude Code). Replies `delivery`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ultracode: Option<bool>,
    },
    /// V2.5-30: `agent list`, the sessions a `session list` shows; `mine` keeps the calling session's direct children
    /// (the caller is the token's or the peer-checked session, never an argument; refused outside every session).
    AgentList {
        #[serde(default)]
        mine: bool,
    },
    /// Ticket 372: arm (`on`) or cancel one resume of session `id` at the reset its limit line shows; owner and window
    /// only. The core then sends the fixed continue text once, at that reset.
    LimitResume {
        id: String,
        on: bool,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_OFFLOCK_QUIET: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    holds_active: false,
    ..HUMAN_ONLY
};

const OWNER_FWD_LOCKED: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const OWNER_FWD_OFFLOCK: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const DENY_TX_FWD_WINDOW: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    agent_session: AgentAccess::DenyAtTransport,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const ENV_START_ANYWAY: AccessRow = AccessRow {
    agent_session: AgentAccess::DenyAtTransport,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Envelope,
    lock_kind: LockKind::PreLock,
    nested_check: NestedCheck::StartAnywayInner,
    ..HUMAN_ONLY
};

const ENV_START_OR_WAIT: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    route: RouteKind::Envelope,
    lock_kind: LockKind::OffLock,
    nested_check: NestedCheck::StartOrWaitInner,
    ..HUMAN_ONLY
};

const AGENT_START_SUP: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    token_session: TokenAccess::Supervised,
    home_locked: HomeLockedAccess::AllowWithCheck,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const AGENT_LIST_RO: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Read,
    home_locked: HomeLockedAccess::Allow,
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    response_filter: ResponseFilter::OwnedAndTokenProject,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_SNAPSHOT_RO: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Read,
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    response_filter: ResponseFilter::OwnedAndTokenProject,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_READ_RO_WATCH: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Read,
    home_locked: HomeLockedAccess::AllowWithCheck,
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_READ_RO_LOCKED: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Read,
    home_locked: HomeLockedAccess::AllowWithCheck,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_FULL_FWD_LOCKED: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Full,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_CLOSE_SUP: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    token_session: TokenAccess::Supervised,
    home_locked: HomeLockedAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const SEAT_SESSION_TIDY: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const HOOK_ROW: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_SEND_SUP: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Supervised,
    home_locked: HomeLockedAccess::AllowWithCheck,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_NO_TOK_FWD: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_FAILOVER: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const AGENT_EVENTS: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    agent_session: AgentAccess::AllowWithCheck,
    token_session: TokenAccess::Read,
    home_locked: HomeLockedAccess::Allow,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    response_filter: ResponseFilter::OwnedAndTokenProject,
    holds_active: false,
    ..HUMAN_ONLY
};

const fn row_agent_list(mine: bool) -> AccessRow {
    AccessRow {
        owner: if mine {
            OwnerAccess::SessionOnly
        } else {
            OwnerAccess::Any
        },
        agent_session: AgentAccess::Allow,
        token_session: TokenAccess::Read,
        home_locked: HomeLockedAccess::Allow,
        peer_machine: PeerAccess::ReadOnly,
        route: RouteKind::Forwardable,
        response_filter: ResponseFilter::OwnedAndTokenProject,
        idle_read: true,
        holds_active: false,
        ..HUMAN_ONLY
    }
}

impl SessionReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::FolderOffer { .. } => "folder_offer",
            Self::FolderRemove { .. } => "folder_remove",
            Self::AgentSend { .. } => "agent_send",
            Self::AgentPrompt { .. } => "agent_prompt",
            Self::AgentKeys { .. } => "agent_keys",
            Self::AgentRead { .. } => "agent_read",
            Self::AgentGet { .. } => "agent_get",
            Self::AgentFailover { .. } => "agent_failover",
            Self::Events { .. } => "events",
            Self::Start { .. } => "start",
            Self::StartAnyway { .. } => "start_anyway",
            Self::StartOrWait { .. } => "start_or_wait",
            Self::MemoryWaitList => "memory_wait_list",
            Self::MemoryWaitGo { .. } => "memory_wait_go",
            Self::MemoryWaitCancel { .. } => "memory_wait_cancel",
            Self::MacRunNow { .. } => "mac_run_now",
            Self::List => "list",
            Self::Snapshot => "snapshot",
            Self::Read { .. } => "read",
            Self::Resize { .. } => "resize",
            Self::Close { .. } => "close",
            Self::CloseIdle { .. } => "close_idle",
            Self::SessionTidy { .. } => "session_tidy",
            Self::CloseUndo { .. } => "close_undo",
            Self::Label { .. } => "label",
            Self::Hook { .. } => "hook",
            Self::SwitchModel { .. } => "switch_model",
            Self::AgentList { .. } => "agent_list",
            Self::LimitResume { .. } => "limit_resume",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::FolderOffer { .. } => "FolderOffer",
            Self::FolderRemove { .. } => "FolderRemove",
            Self::AgentSend { .. } => "AgentSend",
            Self::AgentPrompt { .. } => "AgentPrompt",
            Self::AgentKeys { .. } => "AgentKeys",
            Self::AgentRead { .. } => "AgentRead",
            Self::AgentGet { .. } => "AgentGet",
            Self::AgentFailover { .. } => "AgentFailover",
            Self::Events { .. } => "Events",
            Self::Start { .. } => "Start",
            Self::StartAnyway { .. } => "StartAnyway",
            Self::StartOrWait { .. } => "StartOrWait",
            Self::MemoryWaitList => "MemoryWaitList",
            Self::MemoryWaitGo { .. } => "MemoryWaitGo",
            Self::MemoryWaitCancel { .. } => "MemoryWaitCancel",
            Self::MacRunNow { .. } => "MacRunNow",
            Self::List => "List",
            Self::Snapshot => "Snapshot",
            Self::Read { .. } => "Read",
            Self::Resize { .. } => "Resize",
            Self::Close { .. } => "Close",
            Self::CloseIdle { .. } => "CloseIdle",
            Self::SessionTidy { .. } => "SessionTidy",
            Self::CloseUndo { .. } => "CloseUndo",
            Self::Label { .. } => "Label",
            Self::Hook { .. } => "Hook",
            Self::SwitchModel { .. } => "SwitchModel",
            Self::AgentList { .. } => "AgentList",
            Self::LimitResume { .. } => "LimitResume",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::AgentSend { .. } | Self::AgentPrompt { .. } => AGENT_SEND_SUP,
            Self::FolderOffer { .. } | Self::FolderRemove { .. } => DENY_TX_FWD_WINDOW,
            Self::AgentKeys { .. } => AGENT_NO_TOK_FWD,
            Self::AgentRead { .. } | Self::AgentGet { .. } => AGENT_READ_RO_LOCKED,
            Self::AgentFailover { .. } => AGENT_FAILOVER,
            Self::Events { .. } => AGENT_EVENTS,
            Self::Start { .. } => AGENT_START_SUP,
            Self::StartAnyway { .. } => ENV_START_ANYWAY,
            Self::StartOrWait { .. } => ENV_START_OR_WAIT,
            Self::MemoryWaitList => OWNER_LOCAL_OFFLOCK_QUIET,
            Self::MemoryWaitGo { .. } | Self::MemoryWaitCancel { .. } => OWNER_LOCAL_OFFLOCK,
            Self::MacRunNow { .. } => OWNER_FWD_LOCKED,
            Self::List => AGENT_LIST_RO,
            Self::Snapshot => AGENT_SNAPSHOT_RO,
            Self::Read { .. } => AGENT_READ_RO_WATCH,
            Self::Resize { .. } | Self::Label { .. } => AGENT_FULL_FWD_LOCKED,
            Self::Close { .. } => AGENT_CLOSE_SUP,
            Self::CloseIdle { .. } | Self::CloseUndo { .. } | Self::LimitResume { .. } => {
                OWNER_LOCAL_LOCKED
            }
            Self::SessionTidy { .. } => SEAT_SESSION_TIDY,
            Self::Hook { .. } => HOOK_ROW,
            Self::SwitchModel { .. } => OWNER_FWD_OFFLOCK,
            Self::AgentList { mine } => row_agent_list(*mine),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for SessionReq {
    fn access(&self) -> AccessRow {
        SessionReq::access(self)
    }
}

fn de_session_lifecycle<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
    depth: usize,
) -> Result<Option<SessionReq>, E> {
    use super::legacy_codec::take_request;
    Ok(Some(match op {
        "start" => SessionReq::Start {
            session: take_typed(fields, "session")?,
            folder: take_opt(fields, "folder")?,
            env: take_default(fields, "env")?,
            receipt: take_opt(fields, "receipt")?,
        },
        "start_anyway" => SessionReq::StartAnyway {
            start: take_request(fields, "start", depth + 1)?,
        },
        "start_or_wait" => SessionReq::StartOrWait {
            start: take_request(fields, "start", depth + 1)?,
        },
        "memory_wait_list" => SessionReq::MemoryWaitList,
        "memory_wait_go" => SessionReq::MemoryWaitGo {
            id: take_typed(fields, "id")?,
        },
        "memory_wait_cancel" => SessionReq::MemoryWaitCancel {
            id: take_typed(fields, "id")?,
        },
        "mac_run_now" => SessionReq::MacRunNow {
            id: take_typed(fields, "id")?,
        },
        "list" => SessionReq::List,
        "snapshot" => SessionReq::Snapshot,
        "read" => SessionReq::Read {
            id: take_typed(fields, "id")?,
            after: take_default(fields, "after")?,
        },
        "resize" => SessionReq::Resize {
            id: take_typed(fields, "id")?,
            cols: take_typed(fields, "cols")?,
            rows: take_typed(fields, "rows")?,
        },
        "close" => SessionReq::Close {
            id: take_typed(fields, "id")?,
        },
        "close_idle" => SessionReq::CloseIdle {
            id: take_typed(fields, "id")?,
        },
        "session_tidy" => SessionReq::SessionTidy {
            id: take_typed(fields, "id")?,
            why: take_typed(fields, "why")?,
        },
        "close_undo" => SessionReq::CloseUndo {
            id: take_typed(fields, "id")?,
        },
        "label" => SessionReq::Label {
            id: take_typed(fields, "id")?,
            label: take_typed(fields, "label")?,
        },
        "hook" => SessionReq::Hook {
            id: take_typed(fields, "id")?,
            event: take_typed(fields, "event")?,
            payload: take_typed(fields, "payload")?,
        },
        _ => return Ok(None),
    }))
}

fn de_session_agent<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<SessionReq, E> {
    match op {
        "agent_send" => Ok(SessionReq::AgentSend {
            id: take_typed(fields, "id")?,
            text: take_typed(fields, "text")?,
        }),
        "agent_prompt" => Ok(SessionReq::AgentPrompt {
            id: take_typed(fields, "id")?,
            text: take_typed(fields, "text")?,
        }),
        "folder_offer" => Ok(SessionReq::FolderOffer {
            id: take_typed(fields, "id")?,
            text: take_typed(fields, "text")?,
        }),
        "folder_remove" => Ok(SessionReq::FolderRemove {
            id: take_typed(fields, "id")?,
            folder: take_typed(fields, "folder")?,
        }),
        "agent_keys" => Ok(SessionReq::AgentKeys {
            id: take_typed(fields, "id")?,
            keys: take_typed(fields, "keys")?,
        }),
        "agent_read" => Ok(SessionReq::AgentRead {
            id: take_typed(fields, "id")?,
            source: take_typed(fields, "source")?,
            lines: take_typed(fields, "lines")?,
        }),
        "agent_get" => Ok(SessionReq::AgentGet {
            id: take_typed(fields, "id")?,
        }),
        "agent_failover" => Ok(SessionReq::AgentFailover {
            id: take_typed(fields, "id")?,
            account: take_opt(fields, "account")?,
            model: take_opt(fields, "model")?,
        }),
        "events" => Ok(SessionReq::Events {
            project: take_opt(fields, "project")?,
            since: take_opt(fields, "since")?,
        }),
        "switch_model" => Ok(SessionReq::SwitchModel {
            id: take_typed(fields, "id")?,
            model: take_opt(fields, "model")?,
            effort: take_opt(fields, "effort")?,
            fast: take_opt(fields, "fast")?,
            ultracode: take_opt(fields, "ultracode")?,
        }),
        "agent_list" => Ok(SessionReq::AgentList {
            mine: take_default(fields, "mine")?,
        }),
        "limit_resume" => Ok(SessionReq::LimitResume {
            id: take_typed(fields, "id")?,
            on: take_typed(fields, "on")?,
        }),
        other => Err(de::Error::unknown_variant(other, SESSION_ALL_OPS)),
    }
}

impl SessionReq {
    /// Decode a `SessionReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        Self::from_fields_at_depth(op, fields, 0)
    }

    pub(super) fn from_fields_at_depth<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
        depth: usize,
    ) -> Result<Self, E> {
        if let Some(req) = de_session_lifecycle(op, fields, depth)? {
            return Ok(req);
        }
        de_session_agent(op, fields)
    }
}

impl<'de> Deserialize<'de> for SessionReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SessionReqVisitor;

        impl<'de> Visitor<'de> for SessionReqVisitor {
            type Value = SessionReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a session request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                SessionReq::from_fields_at_depth(&op, &mut fields, 0)
            }
        }

        deserializer.deserialize_map(SessionReqVisitor)
    }
}
