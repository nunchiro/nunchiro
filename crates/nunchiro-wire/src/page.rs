//! Domain sub-enum for built-in bot Pages (`page_*`, ADR 0002, ADR 0004).
//!
//! Co-located exhaustive default-deny `AccessRow` classification and hand-written flat-wire
//! `"op"` `Serialize`/`Deserialize` preserving exact `serde::de::Error::unknown_variant` wording.
use crate::flat::{read_unique_map, reject_extra, serialize_unit_op, take_typed};
use nunchiro_vocab::{
    AccessRow, AgentAccess, HUMAN_ONLY, HomeLockedAccess, LockKind, ResponseFilter,
};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;

/// Exact list of valid `op` discriminator values for `PageReq`.
pub const PAGE_ALL_OPS: &[&str] = &["page_list", "page_get", "page_put", "page_ask"];

/// Layout template for a built-in bot Page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PageTemplate {
    Brief,
    Loops,
    Spend,
    List,
    Report,
    Fleet,
}

impl PageTemplate {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "brief" => Ok(Self::Brief),
            "loops" => Ok(Self::Loops),
            "spend" => Ok(Self::Spend),
            "list" => Ok(Self::List),
            "report" => Ok(Self::Report),
            "fleet" => Ok(Self::Fleet),
            other => Err(format!(
                "unknown page template {other:?}; expected brief, loops, spend, list, report, or fleet"
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Brief => "brief",
            Self::Loops => "loops",
            Self::Spend => "spend",
            Self::List => "list",
            Self::Report => "report",
            Self::Fleet => "fleet",
        }
    }
}

/// Diff summary counts computed by the core on each page update.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PageChanges {
    pub new: usize,
    pub changed: usize,
    pub gone: usize,
}

/// Stored metadata header for one built-in Page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PageMeta {
    pub id: String,
    pub title: String,
    pub template: PageTemplate,
    pub bot: String,
    pub place: String,
    pub updated: u64,
    pub data_hash: String,
    pub changes: PageChanges,
}

/// One keyed row inside a Page's `data.items`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PageItem {
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_you: Option<bool>,
}

/// Schema-checked payload body written by a bot for a Page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PageData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub items: Vec<PageItem>,
}

/// Local-only request sub-enum for the built-in Pages domain.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::enum_variant_names)]
pub enum PageReq {
    PageList,
    PageGet {
        id: String,
    },
    PagePut {
        id: String,
        template: PageTemplate,
        title: String,
        data: Value,
    },
    PageAsk {
        id: String,
        text: String,
    },
}

const OWNER_LOCAL_OFFLOCK: AccessRow = AccessRow {
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

const SEAT_PAGE_BOT: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    lock_kind: LockKind::OffLock,
    response_filter: ResponseFilter::BotOwn,
    ..HUMAN_ONLY
};

const SEAT_LOCAL_OFFLOCK_HOMELOCK: AccessRow = AccessRow {
    agent_session: AgentAccess::AllowWithCheck,
    home_locked: HomeLockedAccess::Allow,
    lock_kind: LockKind::OffLock,
    ..HUMAN_ONLY
};

impl PageReq {
    /// Exhaustive flat-wire `op` tag for this request variant.
    pub const fn op_name(&self) -> &'static str {
        match self {
            Self::PageList => "page_list",
            Self::PageGet { .. } => "page_get",
            Self::PagePut { .. } => "page_put",
            Self::PageAsk { .. } => "page_ask",
        }
    }

    /// Co-located exhaustive static access policy (ADR 0002).
    ///
    /// No `_` wildcard arm. Every operation is strictly `LocalOnly` with `TokenAccess::Never`,
    /// `BrowserAccess::Deny`, and `HandsAccess::Deny`.
    pub const fn access(&self) -> AccessRow {
        match self {
            Self::PageList | Self::PageGet { .. } => SEAT_PAGE_BOT,
            Self::PagePut { .. } => SEAT_LOCAL_OFFLOCK_HOMELOCK,
            Self::PageAsk { .. } => OWNER_LOCAL_OFFLOCK,
        }
    }
}

impl nunchiro_vocab::ClassifiedRequest for PageReq {
    fn access(&self) -> AccessRow {
        PageReq::access(self)
    }
}

impl Serialize for PageReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::PageList => serialize_unit_op("page_list", serializer),
            Self::PageGet { id } => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("op", "page_get")?;
                map.serialize_entry("id", id)?;
                map.end()
            }
            Self::PagePut {
                id,
                template,
                title,
                data,
            } => {
                let mut map = serializer.serialize_map(Some(5))?;
                map.serialize_entry("op", "page_put")?;
                map.serialize_entry("id", id)?;
                map.serialize_entry("template", template)?;
                map.serialize_entry("title", title)?;
                map.serialize_entry("data", data)?;
                map.end()
            }
            Self::PageAsk { id, text } => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("op", "page_ask")?;
                map.serialize_entry("id", id)?;
                map.serialize_entry("text", text)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for PageReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PageReqVisitor;

        impl<'de> Visitor<'de> for PageReqVisitor {
            type Value = PageReq;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a page request JSON object with an `op` tag")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let (op, mut fields) = read_unique_map(map, "op")?;
                match op.as_str() {
                    "page_list" => {
                        reject_extra(&fields, &["op"])?;
                        Ok(PageReq::PageList)
                    }
                    "page_get" => {
                        let id = take_typed(&mut fields, "id")?;
                        reject_extra(&fields, &["op", "id"])?;
                        Ok(PageReq::PageGet { id })
                    }
                    "page_put" => {
                        let id = take_typed(&mut fields, "id")?;
                        let template = take_typed(&mut fields, "template")?;
                        let title = take_typed(&mut fields, "title")?;
                        let data = take_typed(&mut fields, "data")?;
                        reject_extra(&fields, &["op", "id", "template", "title", "data"])?;
                        Ok(PageReq::PagePut {
                            id,
                            template,
                            title,
                            data,
                        })
                    }
                    "page_ask" => {
                        let id = take_typed(&mut fields, "id")?;
                        let text = take_typed(&mut fields, "text")?;
                        reject_extra(&fields, &["op", "id", "text"])?;
                        Ok(PageReq::PageAsk { id, text })
                    }
                    other => Err(de::Error::unknown_variant(other, PAGE_ALL_OPS)),
                }
            }
        }

        deserializer.deserialize_map(PageReqVisitor)
    }
}

#[cfg(feature = "schema")]
mod schema_impl {
    use super::{PageReq, PageTemplate};
    use schemars::{JsonSchema, Schema, SchemaGenerator};
    use serde::Serialize;
    use serde_json::Value;
    use std::borrow::Cow;

    #[derive(Serialize, JsonSchema)]
    #[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
    #[allow(dead_code, clippy::enum_variant_names)]
    pub(super) enum PageReqMirror {
        PageList,
        PageGet {
            id: String,
        },
        PagePut {
            id: String,
            template: PageTemplate,
            title: String,
            data: Value,
        },
        PageAsk {
            id: String,
            text: String,
        },
    }

    impl JsonSchema for PageReq {
        fn schema_name() -> Cow<'static, str> {
            Cow::Borrowed("PageReq")
        }

        fn json_schema(generator: &mut SchemaGenerator) -> Schema {
            PageReqMirror::json_schema(generator)
        }
    }
}
