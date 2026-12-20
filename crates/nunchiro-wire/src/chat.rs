//! Domain sub-enum for chat, composer delivery, remote-chat/diff/context reads, handoff, and
//! image uploads (ADR 0002, ADR 0004).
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

/// Exact list of valid `op` discriminator values for `ChatReq`.
pub const CHAT_ALL_OPS: &[&str] = &[
    "chat_page",
    "handoff_preview",
    "handoff_send",
    "subagents",
    "session_context",
    "steer_now",
    "cancel_send",
    "send_text",
    "send_keys",
    "diff_list",
    "diff_file",
    "image_put",
    "typing",
    "send_now",
    "send_later",
    "send_attach",
    "send_detach",
    "draft_taken",
    "draft_put_back",
    "take_back",
    "direct",
];

/// Ticket 374: what a diff request compares with. `Branch` is where HEAD left origin's default branch, from the
/// last fetched origin (no network); behaviour from t3code apps/web/src/components/DiffPanel.tsx:678-700 (MIT).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DiffScope"))]
#[serde(rename_all = "snake_case")]
pub enum DiffScope {
    #[default]
    Session,
    Branch,
}

/// Request sub-enum for chat history, context, diffs, composer delivery, handoffs, and uploads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ChatReq {
    ChatPage {
        id: String,
        #[serde(default)]
        before: Option<u64>,
        #[serde(default)]
        after: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        generation: Option<u64>,
    },
    HandoffPreview {
        id: String,
        #[serde(default)]
        through: Option<String>,
        #[serde(default)]
        last_five: bool,
    },
    HandoffSend {
        from: String,
        to: AgentKind,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        acp_agent: Option<String>,
        /// The model and effort a new or resumed target starts on, one the target offers; neither: as before
        /// (the target's last-run ones).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    Subagents {
        id: String,
        #[serde(default)]
        open: Option<String>,
    },
    /// Context of one local conversation, resolved by the core registry.
    SessionContext {
        id: String,
        /// Ticket 1059: the Context widget's Show breakdown first types /context into the session (window only, as the
        /// read; `Sessions::context_send` says when).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refresh: bool,
    },
    /// v25-sendkeys: the composer's Ctrl+Enter. Claude Code's send-now breaks the running turn (Esc, through Stop's
    /// gate) and this text then goes in where the ordinary send would put it: at once when the agent is idle, after
    /// the broken turn unwinds when it was working. Nothing is written twice: a kind with no turn to interrupt, or an
    /// Esc that fails, refuses with the reason and leaves the queue as it was.
    SteerNow {
        id: String,
        text: String,
        /// ticket 115, as `SendKeys`: the pending item ids the window has drawn; the interrupt is an Esc and takes
        /// Stop's gate.
        #[serde(default)]
        seen: Vec<String>,
    },
    CancelSend {
        id: String,
        send: String,
    },
    SendText {
        id: String,
        text: String,
        /// The pending item ids drawn before the composer sent its text.
        #[serde(default)]
        seen: Vec<String>,
        /// Gate composer text before any byte can answer an unseen dialog.
        #[serde(default)]
        composer: bool,
        /// The window's fork send (a handoff preview with the user's words after it): not all the user's own words,
        /// so the project notes do not hear it (project_notes.rs `heard`). Changes nothing else.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unheard: bool,
    },
    SendKeys {
        id: String,
        keys: Vec<String>,
        /// ticket 115: the pending item ids the window has drawn; a bare Esc is refused while another one is pending.
        #[serde(default)]
        seen: Vec<String>,
        /// ticket 123: this Enter submits text the window just sent; gated like Stop.
        #[serde(default)]
        composer: bool,
    },
    DiffList {
        session: String,
        /// Ticket 374: what the list compares with; the session's start commit when absent.
        #[serde(default)]
        scope: DiffScope,
        /// Ticket 373: also read the Diff button's git facts (a few git calls); only the Diff dock asks.
        #[serde(default)]
        git: bool,
        /// Ticket 463: a person asked (Diff opened, Refresh): read git now, never the list kept from its stamp.
        #[serde(default)]
        fresh: bool,
    },
    /// One file's unified patch; `path` must be one `DiffList` returned.
    DiffFile {
        session: String,
        path: String,
        #[serde(default)]
        scope: DiffScope,
    },
    ImagePut {
        session: String,
        upload: String,
        offset: u64,
        chunk_b64: String,
        last: bool,
        sha256: String,
    },
    /// The owner is typing for session `id` (the window's composer or terminal); carries no text. Another sender's
    /// queued message waits `TYPING_QUIET` after the last one. Owner and window only.
    Typing {
        id: String,
    },
    /// The owner's choice on another sender's queued message `send` of session `id` (the knock): send it now (no wait
    /// for his typing), later (after his next prompt's turn), attached to his next prompt, or detached again (later).
    /// Owner and window only.
    SendNow {
        id: String,
        send: String,
    },
    SendLater {
        id: String,
        send: String,
    },
    SendAttach {
        id: String,
        send: String,
    },
    SendDetach {
        id: String,
        send: String,
    },
    /// The window's composer took the words `draft_home` gave it; their side file goes. Owner and window only.
    DraftTaken {
        id: String,
        /// The hand-over taken (`draft_home.at`): an answer to an older one leaves newer words alone.
        at: u64,
    },
    /// ⌘Z on words that came home: they go back into the agent's empty box, with no Enter. Owner and window only.
    DraftPutBack {
        id: String,
        words: String,
    },
    /// ⌘Z on another sender's message in the agent's box: its Enter is canceled, the box cleared, and the row waits as
    /// Later. A message the agent already took is not undone. Owner and window only.
    TakeBack {
        id: String,
    },
    /// Type in terminal (`on`) for session `id`: the owner types in the agent's own box; another sender's message waits
    /// (`direct`). It ends by itself 60 s after the last key in that terminal or the last renewal. Owner and window only.
    Direct {
        id: String,
        on: bool,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_WINDOW_OFFLOCK: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_WINDOW_WATCH: AccessRow = AccessRow {
    owner: OwnerAccess::WindowOnly,
    paired_browser: BrowserAccess::Watch,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_FWD_OFFLOCK: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_FWD_WATCH_OFFLOCK: AccessRow = AccessRow {
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_FWD_WATCH_OFFLOCK_IDLE: AccessRow = AccessRow {
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    ..HUMAN_ONLY
};

const OWNER_RO_WATCH_OFFLOCK: AccessRow = AccessRow {
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_RO_WATCH_QUIET_IDLE: AccessRow = AccessRow {
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::ReadOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    idle_read: true,
    holds_active: false,
    ..HUMAN_ONLY
};

const AGENT_STEER: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    home_locked: HomeLockedAccess::AllowWithCheck,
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

fn row_send_text(text: &str) -> AccessRow {
    let paired_browser = if text != "\x1b" && text.contains(['\x1b', '\u{9b}']) {
        BrowserAccess::Deny
    } else {
        BrowserAccess::Reply
    };
    AccessRow {
        agent_session: AgentAccess::Allow,
        token_session: TokenAccess::Supervised,
        paired_browser,
        peer_machine: PeerAccess::WritableOnly,
        route: RouteKind::Forwardable,
        ..HUMAN_ONLY
    }
}

impl ChatReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::ChatPage { .. } => "chat_page",
            Self::HandoffPreview { .. } => "handoff_preview",
            Self::HandoffSend { .. } => "handoff_send",
            Self::Subagents { .. } => "subagents",
            Self::SessionContext { .. } => "session_context",
            Self::SteerNow { .. } => "steer_now",
            Self::CancelSend { .. } => "cancel_send",
            Self::SendText { .. } => "send_text",
            Self::SendKeys { .. } => "send_keys",
            Self::DiffList { .. } => "diff_list",
            Self::DiffFile { .. } => "diff_file",
            Self::ImagePut { .. } => "image_put",
            Self::Typing { .. } => "typing",
            Self::SendNow { .. } => "send_now",
            Self::SendLater { .. } => "send_later",
            Self::SendAttach { .. } => "send_attach",
            Self::SendDetach { .. } => "send_detach",
            Self::DraftTaken { .. } => "draft_taken",
            Self::DraftPutBack { .. } => "draft_put_back",
            Self::TakeBack { .. } => "take_back",
            Self::Direct { .. } => "direct",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::ChatPage { .. } => "ChatPage",
            Self::HandoffPreview { .. } => "HandoffPreview",
            Self::HandoffSend { .. } => "HandoffSend",
            Self::Subagents { .. } => "Subagents",
            Self::SessionContext { .. } => "SessionContext",
            Self::SteerNow { .. } => "SteerNow",
            Self::CancelSend { .. } => "CancelSend",
            Self::SendText { .. } => "SendText",
            Self::SendKeys { .. } => "SendKeys",
            Self::DiffList { .. } => "DiffList",
            Self::DiffFile { .. } => "DiffFile",
            Self::ImagePut { .. } => "ImagePut",
            Self::Typing { .. } => "Typing",
            Self::SendNow { .. } => "SendNow",
            Self::SendLater { .. } => "SendLater",
            Self::SendAttach { .. } => "SendAttach",
            Self::SendDetach { .. } => "SendDetach",
            Self::DraftTaken { .. } => "DraftTaken",
            Self::DraftPutBack { .. } => "DraftPutBack",
            Self::TakeBack { .. } => "TakeBack",
            Self::Direct { .. } => "Direct",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub fn access(&self) -> AccessRow {
        match self {
            Self::ChatPage { .. } => OWNER_RO_WATCH_QUIET_IDLE,
            Self::HandoffPreview { .. } => OWNER_FWD_OFFLOCK,
            Self::HandoffSend { .. } | Self::ImagePut { .. } => OWNER_LOCAL_OFFLOCK,
            Self::Subagents { .. } => OWNER_LOCAL_WINDOW_WATCH,
            Self::SessionContext { refresh: true, .. } => OWNER_LOCAL_WINDOW_OFFLOCK,
            Self::SessionContext { refresh: false, .. } => OWNER_RO_WATCH_OFFLOCK,
            Self::DiffList { .. } => OWNER_FWD_WATCH_OFFLOCK_IDLE,
            Self::DiffFile { .. } => OWNER_FWD_WATCH_OFFLOCK,
            Self::SteerNow { .. } => AGENT_STEER,
            Self::CancelSend { .. } => AGENT_SEND_SUP,
            Self::SendText { text, .. } => row_send_text(text),
            Self::SendKeys { .. } => AGENT_NO_TOK_FWD,
            Self::Typing { .. }
            | Self::SendNow { .. }
            | Self::SendLater { .. }
            | Self::SendAttach { .. }
            | Self::SendDetach { .. }
            | Self::DraftTaken { .. }
            | Self::DraftPutBack { .. }
            | Self::TakeBack { .. }
            | Self::Direct { .. } => OWNER_LOCAL_LOCKED,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for ChatReq {
    fn access(&self) -> AccessRow {
        ChatReq::access(self)
    }
}

fn de_chat_reads<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<Option<ChatReq>, E> {
    Ok(Some(match op {
        "chat_page" => ChatReq::ChatPage {
            id: take_typed(fields, "id")?,
            before: take_opt(fields, "before")?,
            after: take_opt(fields, "after")?,
            generation: take_opt(fields, "generation")?,
        },
        "handoff_preview" => ChatReq::HandoffPreview {
            id: take_typed(fields, "id")?,
            through: take_opt(fields, "through")?,
            last_five: take_default(fields, "last_five")?,
        },
        "handoff_send" => ChatReq::HandoffSend {
            from: take_typed(fields, "from")?,
            to: take_typed(fields, "to")?,
            text: take_typed(fields, "text")?,
            acp_agent: take_opt(fields, "acp_agent")?,
            model: take_opt(fields, "model")?,
            effort: take_opt(fields, "effort")?,
        },
        "subagents" => ChatReq::Subagents {
            id: take_typed(fields, "id")?,
            open: take_opt(fields, "open")?,
        },
        "session_context" => ChatReq::SessionContext {
            id: take_typed(fields, "id")?,
            refresh: take_default(fields, "refresh")?,
        },
        "diff_list" => ChatReq::DiffList {
            session: take_typed(fields, "session")?,
            scope: take_default(fields, "scope")?,
            git: take_default(fields, "git")?,
            fresh: take_default(fields, "fresh")?,
        },
        "diff_file" => ChatReq::DiffFile {
            session: take_typed(fields, "session")?,
            path: take_typed(fields, "path")?,
            scope: take_default(fields, "scope")?,
        },
        "image_put" => ChatReq::ImagePut {
            session: take_typed(fields, "session")?,
            upload: take_typed(fields, "upload")?,
            offset: take_typed(fields, "offset")?,
            chunk_b64: take_typed(fields, "chunk_b64")?,
            last: take_typed(fields, "last")?,
            sha256: take_typed(fields, "sha256")?,
        },
        _ => return Ok(None),
    }))
}

fn de_chat_delivery<E: de::Error>(
    op: &str,
    fields: &mut JsonMap<String, Value>,
) -> Result<ChatReq, E> {
    match op {
        "steer_now" => Ok(ChatReq::SteerNow {
            id: take_typed(fields, "id")?,
            text: take_typed(fields, "text")?,
            seen: take_default(fields, "seen")?,
        }),
        "cancel_send" => Ok(ChatReq::CancelSend {
            id: take_typed(fields, "id")?,
            send: take_typed(fields, "send")?,
        }),
        "send_text" => Ok(ChatReq::SendText {
            id: take_typed(fields, "id")?,
            text: take_typed(fields, "text")?,
            seen: take_default(fields, "seen")?,
            composer: take_default(fields, "composer")?,
            unheard: take_default(fields, "unheard")?,
        }),
        "send_keys" => Ok(ChatReq::SendKeys {
            id: take_typed(fields, "id")?,
            keys: take_typed(fields, "keys")?,
            seen: take_default(fields, "seen")?,
            composer: take_default(fields, "composer")?,
        }),
        "typing" => Ok(ChatReq::Typing {
            id: take_typed(fields, "id")?,
        }),
        "send_now" => Ok(ChatReq::SendNow {
            id: take_typed(fields, "id")?,
            send: take_typed(fields, "send")?,
        }),
        "send_later" => Ok(ChatReq::SendLater {
            id: take_typed(fields, "id")?,
            send: take_typed(fields, "send")?,
        }),
        "send_attach" => Ok(ChatReq::SendAttach {
            id: take_typed(fields, "id")?,
            send: take_typed(fields, "send")?,
        }),
        "send_detach" => Ok(ChatReq::SendDetach {
            id: take_typed(fields, "id")?,
            send: take_typed(fields, "send")?,
        }),
        "draft_taken" => Ok(ChatReq::DraftTaken {
            id: take_typed(fields, "id")?,
            at: take_typed(fields, "at")?,
        }),
        "draft_put_back" => Ok(ChatReq::DraftPutBack {
            id: take_typed(fields, "id")?,
            words: take_typed(fields, "words")?,
        }),
        "take_back" => Ok(ChatReq::TakeBack {
            id: take_typed(fields, "id")?,
        }),
        "direct" => Ok(ChatReq::Direct {
            id: take_typed(fields, "id")?,
            on: take_typed(fields, "on")?,
        }),
        other => Err(de::Error::unknown_variant(other, CHAT_ALL_OPS)),
    }
}

impl ChatReq {
    /// Decode a `ChatReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        if let Some(req) = de_chat_reads(op, fields)? {
            return Ok(req);
        }
        de_chat_delivery(op, fields)
    }
}

impl<'de> Deserialize<'de> for ChatReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ChatReqVisitor;

        impl<'de> Visitor<'de> for ChatReqVisitor {
            type Value = ChatReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a chat request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                ChatReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(ChatReqVisitor)
    }
}
