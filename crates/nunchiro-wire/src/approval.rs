//! Domain sub-enum for approvals, queue answers, agent-command grants, setup grants, and outbox
//! staging/spending (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_default, take_opt, take_typed};
use nunchiro_vocab::{
    AccessRow, AgentAccess, AgentKind, BrowserAccess, HUMAN_ONLY, HomeLockedAccess, LockKind,
    OwnerAccess, PeerAccess, RouteKind, TokenAccess,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;
use std::path::PathBuf;

/// Exact list of valid `op` discriminator values for `ApprovalReq`.
pub const APPROVAL_ALL_OPS: &[&str] = &[
    "library",
    "config_propose",
    "queue_connect",
    "answer",
    "window_answer",
    "approval_status",
    "approval_grant",
    "setup_status",
    "setup_grant",
    "agent_command_status",
    "agent_command_check",
    "agent_command_grant",
    "agent_command_reset",
    "outbox_stage",
    "outbox_spend",
];

/// What a user may grant. Never (answer decisions, change settings, touch agent config) has no API,
/// so it is not a level; `Act` implies `Read`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "ApprovalLevel"))]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Read,
    Act,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    AllowOnce,
    Deny,
    Choose {
        index: usize,
    },
    /// V2-8e: deny, with a one-line instruction for the agent (`deny_note`); empty text is a plain deny.
    DenyWith {
        text: String,
    },
    /// V2-8e: the agent's own session-only "don't ask again" option (`Decision::allow_always`); never one that persists.
    AllowAlways,
    /// Home look S2-7 (11-17): a question's free-text choice (Claude's "Type something.", `Choice::takes_text`) with the
    /// words to type there, one line (`deny_note`'s rules).
    ChooseWith {
        index: usize,
        text: String,
    },
}

/// Request sub-enum for owner approvals, queue answers, setup/command grants, and outbox cards.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ApprovalReq {
    Library {
        action: crate::staffing::LibraryReq,
    },
    ConfigPropose {
        proposal: crate::staffing::ConfigProposal,
    },
    QueueConnect,
    Answer {
        item: String,
        answer: Answer,
        #[serde(default)]
        confirmed: bool,
    },
    /// DF-02: the owner window's folder-trust Yes forwarded to another Mac over SSH. Made only by the origin core's
    /// owner-window route (`role.is_none()`) for cached folder-trust decisions; accepted on the destination `core.sock`
    /// only from this core's own `nunchiro machine relay` descending from root `sshd`/`sshd-session` outside every
    /// session tree. Outbox cards remain strictly refused on `core.sock`.
    WindowAnswer {
        item: String,
        answer: Answer,
        #[serde(default)]
        confirmed: bool,
    },
    /// What the permission sheet shows for the widget folder `~/.nunchiro/widgets/<name>`.
    ApprovalStatus {
        name: String,
    },
    /// Grants `level` for the folder content whose `hash` the user was shown. Window and token-less CLI only.
    ApprovalGrant {
        name: String,
        level: Level,
        hash: String,
    },
    SetupStatus {
        path: PathBuf,
    },
    /// Approves the script text whose `hash` the sheet showed and runs it in the worktree's visible `setup` tab.
    SetupGrant {
        path: PathBuf,
        hash: String,
    },
    /// Ticket 358: Claude's or Codex's own command, the owner's alone (`approval::command`).
    AgentCommandStatus {
        agent: AgentKind,
    },
    /// Runs only `<path> --version`, confined; a pass holds the command for the grant.
    AgentCommandCheck {
        agent: AgentKind,
        path: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: Vec<String>,
    },
    /// Approves the held command whose `hash` the form showed.
    AgentCommandGrant {
        agent: AgentKind,
        hash: String,
    },
    /// Back to the PATH command; `draft_only` drops just the held command.
    AgentCommandReset {
        agent: AgentKind,
        #[serde(default)]
        draft_only: bool,
    },
    /// Ticket 1002 lane 2: the Home lead stages one outward tool call as the user's Outbox card (`nunchiro outbox
    /// stage`): `tool` the exact tool name it will call (a Gmail `send_message`, `reply`, `forward`; a calendar
    /// `create_event`), `args` the exact arguments, each one shown on the card (any other is refused). Nothing is sent.
    /// Refused to every other caller; a scheduled run of the Home lead may stage. Reply: `Text` (the card in words).
    OutboxStage {
        tool: String,
        args: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Ticket 1002 lane 2: the Home lead's seat (its hook, before the tool runs) asks to make the outward call `tool`
    /// whose `approval::outward_call_hash` is `args_hash`. `Text { text: <card id> }` once, when an approved, unspent
    /// card has exactly that call (it is spent then); otherwise an error, and the call must not run.
    OutboxSpend {
        tool: String,
        args_hash: String,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_FWD_IDLE_QUIET: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_ANSWER: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    paired_browser: BrowserAccess::Answer,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const RELAY_WINDOW_ANSWER: AccessRow = AccessRow {
    owner: OwnerAccess::RelayOnly,
    route: RouteKind::RelayOnly,
    ..HUMAN_ONLY
};

const AGENT_FULL_LOCAL_LOCKED: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Full,
    ..HUMAN_ONLY
};

const ASK_OWNER_LOCAL: AccessRow = AccessRow {
    agent_session: AgentAccess::AskOwner,
    ..HUMAN_ONLY
};

const SEAT_LOCAL_LOCKED_HOMELOCK: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    ..HUMAN_ONLY
};

impl ApprovalReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::Library { .. } => "library",
            Self::ConfigPropose { .. } => "config_propose",
            Self::QueueConnect => "queue_connect",
            Self::Answer { .. } => "answer",
            Self::WindowAnswer { .. } => "window_answer",
            Self::ApprovalStatus { .. } => "approval_status",
            Self::ApprovalGrant { .. } => "approval_grant",
            Self::SetupStatus { .. } => "setup_status",
            Self::SetupGrant { .. } => "setup_grant",
            Self::AgentCommandStatus { .. } => "agent_command_status",
            Self::AgentCommandCheck { .. } => "agent_command_check",
            Self::AgentCommandGrant { .. } => "agent_command_grant",
            Self::AgentCommandReset { .. } => "agent_command_reset",
            Self::OutboxStage { .. } => "outbox_stage",
            Self::OutboxSpend { .. } => "outbox_spend",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::Library { .. } => "Library",
            Self::ConfigPropose { .. } => "ConfigPropose",
            Self::QueueConnect => "QueueConnect",
            Self::Answer { .. } => "Answer",
            Self::WindowAnswer { .. } => "WindowAnswer",
            Self::ApprovalStatus { .. } => "ApprovalStatus",
            Self::ApprovalGrant { .. } => "ApprovalGrant",
            Self::SetupStatus { .. } => "SetupStatus",
            Self::SetupGrant { .. } => "SetupGrant",
            Self::AgentCommandStatus { .. } => "AgentCommandStatus",
            Self::AgentCommandCheck { .. } => "AgentCommandCheck",
            Self::AgentCommandGrant { .. } => "AgentCommandGrant",
            Self::AgentCommandReset { .. } => "AgentCommandReset",
            Self::OutboxStage { .. } => "OutboxStage",
            Self::OutboxSpend { .. } => "OutboxSpend",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::Library { .. } => AccessRow {
                owner: OwnerAccess::WindowOnly,
                ..HUMAN_ONLY
            },
            Self::ConfigPropose { .. } => AccessRow {
                agent_session: AgentAccess::AllowWithCheck,
                ..HUMAN_ONLY
            },
            Self::QueueConnect => OWNER_FWD_IDLE_QUIET,
            Self::Answer { .. } => AGENT_ANSWER,
            Self::WindowAnswer { .. } => RELAY_WINDOW_ANSWER,
            Self::ApprovalStatus { .. } => AGENT_FULL_LOCAL_LOCKED,
            Self::ApprovalGrant { .. } => ASK_OWNER_LOCAL,
            Self::SetupStatus { .. } | Self::SetupGrant { .. } | Self::AgentCommandCheck { .. } => {
                OWNER_LOCAL_OFFLOCK
            }
            Self::AgentCommandStatus { .. }
            | Self::AgentCommandGrant { .. }
            | Self::AgentCommandReset { .. } => OWNER_LOCAL_LOCKED,
            Self::OutboxStage { .. } | Self::OutboxSpend { .. } => SEAT_LOCAL_LOCKED_HOMELOCK,
        }
    }
    /// Decode an `ApprovalReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "library" => Ok(Self::Library {
                action: take_typed(fields, "action")?,
            }),
            "config_propose" => Ok(Self::ConfigPropose {
                proposal: take_typed(fields, "proposal")?,
            }),
            "queue_connect" => Ok(ApprovalReq::QueueConnect),
            "answer" => Ok(ApprovalReq::Answer {
                item: take_typed(fields, "item")?,
                answer: take_typed(fields, "answer")?,
                confirmed: take_default(fields, "confirmed")?,
            }),
            "window_answer" => Ok(ApprovalReq::WindowAnswer {
                item: take_typed(fields, "item")?,
                answer: take_typed(fields, "answer")?,
                confirmed: take_default(fields, "confirmed")?,
            }),
            "approval_status" => Ok(ApprovalReq::ApprovalStatus {
                name: take_typed(fields, "name")?,
            }),
            "approval_grant" => Ok(ApprovalReq::ApprovalGrant {
                name: take_typed(fields, "name")?,
                level: take_typed(fields, "level")?,
                hash: take_typed(fields, "hash")?,
            }),
            "setup_status" => Ok(ApprovalReq::SetupStatus {
                path: take_typed(fields, "path")?,
            }),
            "setup_grant" => Ok(ApprovalReq::SetupGrant {
                path: take_typed(fields, "path")?,
                hash: take_typed(fields, "hash")?,
            }),
            "agent_command_status" => Ok(ApprovalReq::AgentCommandStatus {
                agent: take_typed(fields, "agent")?,
            }),
            "agent_command_check" => Ok(ApprovalReq::AgentCommandCheck {
                agent: take_typed(fields, "agent")?,
                path: take_typed(fields, "path")?,
                args: take_default(fields, "args")?,
                env: take_default(fields, "env")?,
            }),
            "agent_command_grant" => Ok(ApprovalReq::AgentCommandGrant {
                agent: take_typed(fields, "agent")?,
                hash: take_typed(fields, "hash")?,
            }),
            "agent_command_reset" => Ok(ApprovalReq::AgentCommandReset {
                agent: take_typed(fields, "agent")?,
                draft_only: take_default(fields, "draft_only")?,
            }),
            "outbox_stage" => Ok(ApprovalReq::OutboxStage {
                tool: take_typed(fields, "tool")?,
                args: take_typed(fields, "args")?,
                source: take_opt(fields, "source")?,
            }),
            "outbox_spend" => Ok(ApprovalReq::OutboxSpend {
                tool: take_typed(fields, "tool")?,
                args_hash: take_typed(fields, "args_hash")?,
            }),
            other => Err(de::Error::unknown_variant(other, APPROVAL_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for ApprovalReq {
    fn access(&self) -> AccessRow {
        ApprovalReq::access(self)
    }
}

impl<'de> Deserialize<'de> for ApprovalReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ApprovalReqVisitor;

        impl<'de> Visitor<'de> for ApprovalReqVisitor {
            type Value = ApprovalReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an approval request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                ApprovalReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(ApprovalReqVisitor)
    }
}

#[test]
fn library_apply_is_exclusive_to_owner_window() {
    let req:ApprovalReq=serde_json::from_value(serde_json::json!({"op":"library","action":{"do":"apply","item":"one","expected":"digest"}})).unwrap();
    assert_eq!(
        req.access(),
        AccessRow {
            owner: OwnerAccess::WindowOnly,
            ..HUMAN_ONLY
        }
    );
}
