//! Domain sub-enum for witnessed browser Steps (`step_shot`, ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and hand-written flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, reject_extra, take_typed};
use nunchiro_vocab::{AccessRow, HUMAN_ONLY, LockKind};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Exact list of valid `op` discriminator values for `StepReq`.
pub const STEP_ALL_OPS: &[&str] = &["step_shot"];

/// One plain field the app read on the page: its label and value as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// Why the owner's hand is on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HandoffReason {
    Pay,
}

/// Local-only request sub-enum for witnessed Step media reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepReq {
    /// A Step card's PNG crop (`OwnerAsk::Step` `shot`), as base64, for the owner's window.
    StepShot { sha: String },
}

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

impl StepReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::StepShot { .. } => "step_shot",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm. Strictly owner-only, `LocalOnly`, `TokenAccess::Never`,
    /// `BrowserAccess::Deny`, and `HandsAccess::Deny`.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::StepShot { .. } => OWNER_LOCAL_OFFLOCK,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for StepReq {
    fn access(&self) -> AccessRow {
        StepReq::access(self)
    }
}

impl Serialize for StepReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::StepShot { sha } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "step_shot")?;
                map.serialize_entry("sha", sha)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for StepReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StepReqVisitor;

        impl<'de> Visitor<'de> for StepReqVisitor {
            type Value = StepReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a step request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "step_shot" => {
                        let sha = take_typed(&mut fields, "sha")?;
                        reject_extra(&fields, &["op", "sha"])?;
                        Ok(StepReq::StepShot { sha })
                    }
                    other => Err(de::Error::unknown_variant(other, STEP_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(StepReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::StepReq;
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code)]
    pub(super) enum StepReqMirror {
        StepShot { sha: String },
    }

    impl JsonSchema for StepReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("StepReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            StepReqMirror::json_schema(generator)
        }
    }
}
