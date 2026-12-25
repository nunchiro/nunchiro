//! Domain sub-enum for board snapshot, card, column, setting, task, and source operations
//! (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::approval::Level as ApprovalLevel;
use crate::flat::{read_unique_map, take_default, take_opt, take_patch, take_typed};
use nunchiro_vocab::{
    AccessRow, AgentAccess, BrowserAccess, HUMAN_ONLY, PeerAccess, RouteKind, TokenAccess,
};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Exact list of valid `op` discriminator values for `BoardReq`.
pub const BOARD_ALL_OPS: &[&str] = &[
    "board_snapshot",
    "board_brief",
    "board_pin",
    "board_seen",
    "board_put",
    "board_delete",
    "board_move",
    "board_resolve",
    "board_columns_put",
    "board_settings_put",
    "board_task_put",
    "board_undo",
    "board_done",
    "board_add",
    "board_self",
    "board_source_status",
    "board_source_grant",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "BoardSource"))]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Session,
    Manual,
    Item,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "BoardState"))]
#[serde(rename_all = "snake_case")]
pub enum State {
    // A seat that has not had a turn: claimed by no column, so it sits in the first column that claims no state (To do).
    Idle,
    Working,
    NeedsDecision,
    Waiting,
    Review,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Column {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub states: Vec<State>,
    #[serde(default)]
    pub needs_decision: bool,
    // V2.5-36: moving a card here needs a Receipt (ticket 183 enforces it).
    #[serde(default)]
    pub proof: bool,
}

// V2.5-36 (ticket 184): task card fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Receipt {
    pub sha: String,
    pub command: String,
    pub result: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Attachment {
    pub session_id: String,
    #[serde(default)]
    pub role: String,
}

/// Request sub-enum for board reads, card mutations, columns/settings, tasks, and board sources.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum BoardReq {
    // v1b-15
    BoardSnapshot,
    BoardBrief {
        id: String,
    },
    BoardPin {
        id: String,
        kind: Option<nunchiro_vocab::AgentKind>,
        expected: Option<nunchiro_vocab::AgentKind>,
    },
    BoardSeen {
        id: String,
        completion_seq: u64,
    },
    BoardPut {
        id: Option<String>,
        title: String,
        #[serde(default)]
        note: String,
        session_id: Option<String>,
        column: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<String>,
    },
    BoardDelete {
        id: String,
    },
    BoardMove {
        source: Source,
        id: String,
        column: String,
    },
    // v1b-18: owner only; refused with "card changed" when `updated_at` is not the card's current one.
    BoardResolve {
        identity: String,
        updated_at: u64,
    },
    // v1b-16: replaces board.toml's columns; refused unless `revision` matches the last snapshot.
    BoardColumnsPut {
        revision: String,
        columns: Vec<Column>,
    },
    // V2.5-38 (ticket 186): writes board.toml `[settings]`; the owner's and the window's only, refused unless
    // `revision` matches the last snapshot (the board_columns_put rule).
    BoardSettingsPut {
        revision: String,
        stale_minutes: u32,
        turn_end_nudge: bool,
        // Ticket 1066: absent keeps the board's current value.
        #[serde(default)]
        done_days: Option<u32>,
    },
    // V2.5-35 (ticket 183): `BoardTaskRequest` on the socket, same JSON; served by `board::rights::serve`.
    BoardTaskPut {
        id: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        // `null` clears it, so "not named" is not written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<Option<Receipt>>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<Attachment>>,
    },
    // V2.5-35: owner only.
    BoardUndo {
        id: String,
    },
    // V2.5-35: stores the receipt (when given) and moves the card into the first `proof` column.
    BoardDone {
        id: String,
        #[serde(default)]
        receipt: Option<Receipt>,
    },
    // V2.5-35: a new card with its task fields in one write; a refused task field leaves no card.
    BoardAdd {
        title: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<Attachment>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<String>,
    },
    // V2.5-35: the caller's attached card (a snapshot with that one card, or none); sessions only.
    BoardSelf,
    // v1b-17
    BoardSourceStatus {
        name: String,
    },
    BoardSourceGrant {
        name: String,
        level: ApprovalLevel,
        hash: String,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_FWD_LOCKED: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const ASK_OWNER_FWD: AccessRow = AccessRow {
    agent_session: AgentAccess::AskOwner,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_FULL_FWD_LOCKED: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Full,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

const AGENT_BOARD_SNAPSHOT: AccessRow = AccessRow {
    agent_session: AgentAccess::Allow,
    token_session: TokenAccess::Full,
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    idle_read: true,
    ..HUMAN_ONLY
};

const AGENT_BOARD_SELF: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    ..HUMAN_ONLY
};

impl BoardReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::BoardSnapshot => "board_snapshot",
            Self::BoardBrief { .. } => "board_brief",
            Self::BoardPin { .. } => "board_pin",
            Self::BoardSeen { .. } => "board_seen",
            Self::BoardPut { .. } => "board_put",
            Self::BoardDelete { .. } => "board_delete",
            Self::BoardMove { .. } => "board_move",
            Self::BoardResolve { .. } => "board_resolve",
            Self::BoardColumnsPut { .. } => "board_columns_put",
            Self::BoardSettingsPut { .. } => "board_settings_put",
            Self::BoardTaskPut { .. } => "board_task_put",
            Self::BoardUndo { .. } => "board_undo",
            Self::BoardDone { .. } => "board_done",
            Self::BoardAdd { .. } => "board_add",
            Self::BoardSelf => "board_self",
            Self::BoardSourceStatus { .. } => "board_source_status",
            Self::BoardSourceGrant { .. } => "board_source_grant",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::BoardSnapshot => "BoardSnapshot",
            Self::BoardBrief { .. } => "BoardBrief",
            Self::BoardPin { .. } => "BoardPin",
            Self::BoardSeen { .. } => "BoardSeen",
            Self::BoardPut { .. } => "BoardPut",
            Self::BoardDelete { .. } => "BoardDelete",
            Self::BoardMove { .. } => "BoardMove",
            Self::BoardResolve { .. } => "BoardResolve",
            Self::BoardColumnsPut { .. } => "BoardColumnsPut",
            Self::BoardSettingsPut { .. } => "BoardSettingsPut",
            Self::BoardTaskPut { .. } => "BoardTaskPut",
            Self::BoardUndo { .. } => "BoardUndo",
            Self::BoardDone { .. } => "BoardDone",
            Self::BoardAdd { .. } => "BoardAdd",
            Self::BoardSelf => "BoardSelf",
            Self::BoardSourceStatus { .. } => "BoardSourceStatus",
            Self::BoardSourceGrant { .. } => "BoardSourceGrant",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::BoardSnapshot => AGENT_BOARD_SNAPSHOT,
            Self::BoardBrief { .. } | Self::BoardPin { .. } => HUMAN_ONLY,
            Self::BoardSelf => AGENT_BOARD_SELF,
            Self::BoardPut { .. }
            | Self::BoardMove { .. }
            | Self::BoardTaskPut { .. }
            | Self::BoardDone { .. }
            | Self::BoardAdd { .. } => AGENT_FULL_FWD_LOCKED,
            Self::BoardResolve { .. } => OWNER_LOCAL_LOCKED,
            Self::BoardSourceGrant { .. } => ASK_OWNER_FWD,
            Self::BoardSeen { .. }
            | Self::BoardDelete { .. }
            | Self::BoardColumnsPut { .. }
            | Self::BoardSettingsPut { .. }
            | Self::BoardUndo { .. }
            | Self::BoardSourceStatus { .. } => OWNER_FWD_LOCKED,
        }
    }

    /// Decode a `BoardReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "board_snapshot" => Ok(BoardReq::BoardSnapshot),
            "board_brief" => Ok(BoardReq::BoardBrief {
                id: take_typed(fields, "id")?,
            }),
            "board_pin" => Ok(BoardReq::BoardPin {
                id: take_typed(fields, "id")?,
                kind: take_opt(fields, "kind")?,
                expected: take_opt(fields, "expected")?,
            }),
            "board_seen" => Ok(BoardReq::BoardSeen {
                id: take_typed(fields, "id")?,
                completion_seq: take_typed(fields, "completion_seq")?,
            }),
            "board_put" => Ok(BoardReq::BoardPut {
                id: take_opt(fields, "id")?,
                title: take_typed(fields, "title")?,
                note: take_default(fields, "note")?,
                session_id: take_opt(fields, "session_id")?,
                column: take_opt(fields, "column")?,
                work: take_opt(fields, "work")?,
            }),
            "board_delete" => Ok(BoardReq::BoardDelete {
                id: take_typed(fields, "id")?,
            }),
            "board_move" => Ok(BoardReq::BoardMove {
                source: take_typed(fields, "source")?,
                id: take_typed(fields, "id")?,
                column: take_typed(fields, "column")?,
            }),
            "board_resolve" => Ok(BoardReq::BoardResolve {
                identity: take_typed(fields, "identity")?,
                updated_at: take_typed(fields, "updated_at")?,
            }),
            "board_columns_put" => Ok(BoardReq::BoardColumnsPut {
                revision: take_typed(fields, "revision")?,
                columns: take_typed(fields, "columns")?,
            }),
            "board_settings_put" => Ok(BoardReq::BoardSettingsPut {
                revision: take_typed(fields, "revision")?,
                stale_minutes: take_typed(fields, "stale_minutes")?,
                turn_end_nudge: take_typed(fields, "turn_end_nudge")?,
                done_days: take_opt(fields, "done_days")?,
            }),
            "board_task_put" => Ok(BoardReq::BoardTaskPut {
                id: take_typed(fields, "id")?,
                group: take_opt(fields, "group")?,
                reference: take_opt(fields, "ref")?,
                receipt: take_patch(fields, "receipt")?,
                waits_on: take_opt(fields, "waits_on")?,
                attachments: take_opt(fields, "attachments")?,
            }),
            "board_undo" => Ok(BoardReq::BoardUndo {
                id: take_typed(fields, "id")?,
            }),
            "board_done" => Ok(BoardReq::BoardDone {
                id: take_typed(fields, "id")?,
                receipt: take_opt(fields, "receipt")?,
            }),
            "board_add" => Ok(BoardReq::BoardAdd {
                title: take_typed(fields, "title")?,
                group: take_opt(fields, "group")?,
                reference: take_opt(fields, "ref")?,
                waits_on: take_opt(fields, "waits_on")?,
                attachments: take_opt(fields, "attachments")?,
                work: take_opt(fields, "work")?,
            }),
            "board_self" => Ok(BoardReq::BoardSelf),
            "board_source_status" => Ok(BoardReq::BoardSourceStatus {
                name: take_typed(fields, "name")?,
            }),
            "board_source_grant" => Ok(BoardReq::BoardSourceGrant {
                name: take_typed(fields, "name")?,
                level: take_typed(fields, "level")?,
                hash: take_typed(fields, "hash")?,
            }),
            other => Err(de::Error::unknown_variant(other, BOARD_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for BoardReq {
    fn access(&self) -> AccessRow {
        BoardReq::access(self)
    }
}

impl<'de> Deserialize<'de> for BoardReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BoardReqVisitor;

        impl<'de> Visitor<'de> for BoardReqVisitor {
            type Value = BoardReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a board request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                BoardReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(BoardReqVisitor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FactBy {
    Core,
    Owner,
    Lead,
    Seat,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Fact<T> {
    pub value: T,
    pub by: FactBy,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LineageHop {
    pub item: String,
    pub session: Option<String>,
    pub parent: Option<String>,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Dependency {
    pub id: String,
    pub stage: String,
    pub title: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Briefing {
    pub title: Fact<String>,
    pub route_line: Fact<nunchiro_vocab::RouteLine>,
    pub review_stale: Fact<bool>,
    pub review_pending: Fact<bool>,
    pub lineage: Vec<LineageHop>,
    pub blocked: Vec<Fact<Dependency>>,
    pub waiting: Option<Fact<String>>,
    pub outcome: Option<Fact<String>>,
    pub review_pin: Option<nunchiro_vocab::AgentKind>,
}
