//! Domain sub-enum for script and web widget operations (ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, take_opt, take_typed};
use nunchiro_vocab::{AccessRow, AgentKind, HUMAN_ONLY, LockKind};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map as JsonMap, Value};
use std::fmt;

/// Exact list of valid `op` discriminator values for `WidgetReq`.
pub const WIDGET_ALL_OPS: &[&str] = &[
    "widget_list",
    "widget_run",
    "widget_act",
    "widget_page",
    "widget_page_data",
];

/// Where a web widget's act goes: a running session labelled `session` in the placement's project, or a new
/// `start` agent there. Exactly one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<AgentKind>,
}

/// Request sub-enum for widget listing, running, actions, and web-widget page reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum WidgetReq {
    // v1b-19: script widgets, owner only (no session token reaches them).
    /// The folders under `~/.nunchiro/widgets/` with their approval state.
    WidgetList,
    /// Runs one approved script widget for the project of `session` (none = no project), or returns its
    /// cached run when called before its interval.
    WidgetRun {
        name: String,
        #[serde(default)]
        session: Option<String>,
    },
    /// v1b-20: a click on output row `row` of the run `ran_at_ms` the window showed for the placement on
    /// `session`. The core renders the text from its own cached run; nothing here reaches `answer`.
    WidgetAct {
        name: String,
        #[serde(default)]
        session: Option<String>,
        // v1b-22: `row`/`ran_at_ms` are the script widget's row form; a web widget sends `text` and `target` instead
        // (after the user's Send on its header confirm). A request mixing the two forms is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ran_at_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
        /// v1b-22 r2: the approval hash of the widget page the confirm was drawn for (web form only).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        /// v1b-34 r2: the frame id of the page that asked (web form only); it must be framed with act.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    /// v1b-22: an approved web widget's entry bytes, approval hash, public approved hosts and `context` (owner only;
    /// refused while `web_widgets` is off or the folder is not approved as it is now).
    WidgetPage { name: String },
    /// The web widget bridge's `data`: the one page its approved manifest names (`page = "<id>"`), read only. Owner
    /// only, refused as `widget_page` is.
    WidgetPageData {
        name: String,
        /// The approval hash of the page the frame was served for; another hash is refused before any read.
        hash: String,
    },
}

const OWNER_LOCAL_LOCKED: AccessRow = HUMAN_ONLY;

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_IDLE: AccessRow = AccessRow {
    idle_read: true,
    ..HUMAN_ONLY
};

impl WidgetReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::WidgetList => "widget_list",
            Self::WidgetRun { .. } => "widget_run",
            Self::WidgetAct { .. } => "widget_act",
            Self::WidgetPage { .. } => "widget_page",
            Self::WidgetPageData { .. } => "widget_page_data",
        }
    }

    /// Exhaustive canonical PascalCase variant name.
    pub const fn variant_name(&self) -> &'static str {
        match self {
            Self::WidgetList => "WidgetList",
            Self::WidgetRun { .. } => "WidgetRun",
            Self::WidgetAct { .. } => "WidgetAct",
            Self::WidgetPage { .. } => "WidgetPage",
            Self::WidgetPageData { .. } => "WidgetPageData",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::WidgetList => OWNER_LOCAL_IDLE,
            Self::WidgetAct { .. } => OWNER_LOCAL_OFFLOCK,
            Self::WidgetRun { .. } | Self::WidgetPage { .. } | Self::WidgetPageData { .. } => {
                OWNER_LOCAL_LOCKED
            }
        }
    }

    /// Decode a `WidgetReq` directly from an already-validated `(op, fields)` map.
    pub fn from_fields<E: de::Error>(
        op: &str,
        fields: &mut JsonMap<String, Value>,
    ) -> Result<Self, E> {
        match op {
            "widget_list" => Ok(WidgetReq::WidgetList),
            "widget_run" => Ok(WidgetReq::WidgetRun {
                name: take_typed(fields, "name")?,
                session: take_opt(fields, "session")?,
            }),
            "widget_act" => Ok(WidgetReq::WidgetAct {
                name: take_typed(fields, "name")?,
                session: take_opt(fields, "session")?,
                row: take_opt(fields, "row")?,
                ran_at_ms: take_opt(fields, "ran_at_ms")?,
                text: take_opt(fields, "text")?,
                target: take_opt(fields, "target")?,
                hash: take_opt(fields, "hash")?,
                frame: take_opt(fields, "frame")?,
            }),
            "widget_page" => Ok(WidgetReq::WidgetPage {
                name: take_typed(fields, "name")?,
            }),
            "widget_page_data" => Ok(WidgetReq::WidgetPageData {
                name: take_typed(fields, "name")?,
                hash: take_typed(fields, "hash")?,
            }),
            other => Err(de::Error::unknown_variant(other, WIDGET_ALL_OPS)),
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for WidgetReq {
    fn access(&self) -> AccessRow {
        WidgetReq::access(self)
    }
}

impl<'de> Deserialize<'de> for WidgetReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WidgetReqVisitor;

        impl<'de> Visitor<'de> for WidgetReqVisitor {
            type Value = WidgetReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a widget request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                WidgetReq::from_fields(&op, &mut fields)
            }
        }

        deserializer.deserialize_map(WidgetReqVisitor)
    }
}
