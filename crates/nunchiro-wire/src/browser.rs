//! Domain sub-enum for local browser verb brokerage (`nunchiro browser`, ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and hand-written flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, reject_extra, serialize_unit_op, take_opt_string, take_typed};
use nunchiro_vocab::{AccessRow, AgentAccess, HUMAN_ONLY, HomeLockedAccess, LockKind, OwnerAccess};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;

/// Exact list of valid `op` discriminator values for `BrowserReq`.
pub const BROWSER_ALL_OPS: &[&str] = &["browser", "browser_taken", "browser_next", "browser_done"];

/// The closed browser verb set. No variant names a space, a session, or a grant, and no variant
/// carries arbitrary script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum Verb {
    /// A new tab in the caller's space, which becomes the current tab.
    Open {
        url: String,
    },
    Goto {
        url: String,
    },
    /// Indexed actionable elements plus visible text, viewport only; `tree` gives the role tree,
    /// `full` the whole page.
    Snapshot {
        #[serde(default)]
        tree: bool,
        #[serde(default)]
        full: bool,
    },
    /// A PNG of the current tab, the viewport or with `full` the whole page; the app writes it to
    /// its own file (`<home>/browser-shots/<space>.png`) and answers with the path, so no image
    /// crosses the socket.
    Screenshot {
        #[serde(default)]
        full: bool,
    },
    Click {
        index: u32,
    },
    Fill {
        index: u32,
        text: String,
    },
    Select {
        index: u32,
        option: String,
    },
    Press {
        key: String,
    },
    Scroll {
        down: bool,
    },
    Tabs {},
    Tab {
        tab: u32,
    },
    /// The agent needs the owner (a password, a captcha): the app tells the window; the agent
    /// stops.
    Handoff {
        reason: String,
    },
    /// Asks the owner for a Lease on `host` (`step`): answered by the core with a card, never
    /// sent to the app.
    Lease {
        host: String,
    },
}

/// Local-only request sub-enum for the browser broker domain.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::enum_variant_names)]
pub enum BrowserReq {
    /// Session-caller browser verb (optional agent note kept apart from witnessed page evidence).
    Browser { verb: Verb, note: Option<String> },
    /// The owner took control of browser space `space` (owner only): ends its lease now.
    BrowserTaken { space: String },
    /// The desktop app long-polls for the next browser job (owner socket only).
    BrowserNext,
    /// The desktop app reports the outcome of browser job `id` (owner socket only).
    BrowserDone {
        id: u64,
        result: Result<Value, String>,
    },
}

const SEAT_BROWSER: AccessRow = AccessRow {
    owner: OwnerAccess::SessionOnly,
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::AllowWithCheck,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const OWNER_LOCAL_PRELOCK: AccessRow = AccessRow {
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

const DENY_TX_LOCAL_PRELOCK: AccessRow = AccessRow {
    owner: OwnerAccess::SocketOnly,
    agent_session: AgentAccess::DenyAtTransport,
    lock_kind: LockKind::PreLock,
    ..HUMAN_ONLY
};

impl BrowserReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::Browser { .. } => "browser",
            Self::BrowserTaken { .. } => "browser_taken",
            Self::BrowserNext => "browser_next",
            Self::BrowserDone { .. } => "browser_done",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm. Every operation is strictly `LocalOnly` with `TokenAccess::Never`,
    /// `BrowserAccess::Deny`, and `HandsAccess::Deny`.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::Browser { .. } => SEAT_BROWSER,
            Self::BrowserTaken { .. } => OWNER_LOCAL_PRELOCK,
            Self::BrowserNext | Self::BrowserDone { .. } => DENY_TX_LOCAL_PRELOCK,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for BrowserReq {
    fn access(&self) -> AccessRow {
        BrowserReq::access(self)
    }
}

impl Serialize for BrowserReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Browser { verb, note } => {
                let len = 2 + usize::from(note.is_some());
                let mut map = serializer.serialize_map(Some(len))?;
                map.serialize_entry("op", "browser")?;
                map.serialize_entry("verb", verb)?;
                if let Some(n) = note {
                    map.serialize_entry("note", n)?;
                }
                map.end()
            }
            Self::BrowserTaken { space } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "browser_taken")?;
                map.serialize_entry("space", space)?;
                map.end()
            }
            Self::BrowserNext => serialize_unit_op("browser_next", serializer),
            Self::BrowserDone { id, result } => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("op", "browser_done")?;
                map.serialize_entry("id", id)?;
                map.serialize_entry("result", result)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for BrowserReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BrowserReqVisitor;

        impl<'de> Visitor<'de> for BrowserReqVisitor {
            type Value = BrowserReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a browser request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "browser" => {
                        let verb = take_typed(&mut fields, "verb")?;
                        let note = take_opt_string(&mut fields, "note")?;
                        reject_extra(&fields, &["op", "verb", "note"])?;
                        Ok(BrowserReq::Browser { verb, note })
                    }
                    "browser_taken" => {
                        let space = take_typed(&mut fields, "space")?;
                        reject_extra(&fields, &["op", "space"])?;
                        Ok(BrowserReq::BrowserTaken { space })
                    }
                    "browser_next" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(BrowserReq::BrowserNext)
                    }
                    "browser_done" => {
                        let id = take_typed(&mut fields, "id")?;
                        let result = take_typed(&mut fields, "result")?;
                        reject_extra(&fields, &["op", "id", "result"])?;
                        Ok(BrowserReq::BrowserDone { id, result })
                    }
                    other => Err(de::Error::unknown_variant(other, BROWSER_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(BrowserReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{BrowserReq, Verb};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use serde_json::Value;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code, clippy::enum_variant_names)]
    pub(super) enum BrowserReqMirror {
        Browser {
            verb: Verb,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            note: Option<String>,
        },
        BrowserTaken {
            space: String,
        },
        BrowserNext,
        BrowserDone {
            id: u64,
            result: Result<Value, String>,
        },
    }

    impl JsonSchema for BrowserReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("BrowserReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            BrowserReqMirror::json_schema(generator)
        }
    }
}
