//! Domain sub-enum for project tree reads and edits (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_typed};
use nunchiro_vocab::{AccessRow, BrowserAccess, HUMAN_ONLY, LockKind, PeerAccess, RouteKind};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Exact list of valid `op` discriminator values for `TreeReq`.
pub const TREE_ALL_OPS: &[&str] = &["tree_get", "tree_edit"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TreeEdit {
    /// A group is born with its first member: the project moves in from any other group.
    GroupCreate {
        name: String,
        project: String,
    },
    GroupRename {
        from: String,
        to: String,
    },
    /// Members become ungrouped.
    GroupDissolve {
        name: String,
    },
    /// `index` is the place among the target group's projects once the moved one has left it (so it is also the final
    /// place); absent appends, past the end clamps. Added for the Undo of a move; an older client sends none.
    ProjectMove {
        project: String,
        group: Option<String>,
        #[serde(default)]
        index: Option<usize>,
    },
    Pin {
        project: String,
        pinned: bool,
    },
    /// F15: a picked folder is a project before any session starts in it; `added` false removes it again.
    Add {
        project: String,
        added: bool,
    },
    /// 370: the name shown for a project; empty goes back to its folder name.
    ProjectName {
        project: String,
        name: String,
    },
    Fold {
        key: String,
        folded: bool,
    },
    /// Restores a prior folding exactly.
    FoldSet {
        folded: Vec<String>,
    },
}

/// Request sub-enum for reading and mutating the sidebar project tree (`tree_get`, `tree_edit`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum TreeReq {
    // v2-9a: owner and window only.
    TreeGet,
    TreeEdit { edit: TreeEdit },
}

const OWNER_FWD_WATCH_IDLE: AccessRow = AccessRow {
    paired_browser: BrowserAccess::Watch,
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    idle_read: true,
    ..HUMAN_ONLY
};

const OWNER_FWD_OFFLOCK: AccessRow = AccessRow {
    peer_machine: PeerAccess::WritableOnly,
    route: RouteKind::Forwardable,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

impl TreeReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::TreeGet => "tree_get",
            Self::TreeEdit { .. } => "tree_edit",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::TreeGet => "TreeGet",
            Self::TreeEdit { .. } => "TreeEdit",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::TreeGet => OWNER_FWD_WATCH_IDLE,
            Self::TreeEdit { .. } => OWNER_FWD_OFFLOCK,
        }
    }

    /// Decode a `TreeReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "tree_get" => Ok(TreeReq::TreeGet),
            "tree_edit" => Ok(TreeReq::TreeEdit {
                edit: take_typed(fields, "edit")?,
            }),
            other => Err(de::Error::unknown_variant(other, TREE_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for TreeReq {
    fn access(&self) -> AccessRow {
        TreeReq::access(self)
    }
}

impl<'de> Deserialize<'de> for TreeReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TreeReqVisitor;

        impl<'de> Visitor<'de> for TreeReqVisitor {
            type Value = TreeReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a tree request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                TreeReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(TreeReqVisitor)
    }
}
