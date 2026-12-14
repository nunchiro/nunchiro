//! Built-in pages: read-only, schema-checked views backed by core storage.
//!
//! A page is a view, never an authority. Bots write plain text and keyed items;
//! core owns counts, links, ownership checks, and delivery of owner asks.
pub(crate) mod dispatch;
pub mod store;
pub mod validate;

use serde::{Deserialize, Serialize};
pub use store::{get_page, list_pages, put_page, read_meta};

pub const ID_MAX: usize = 40;
pub const DATA_MAX_BYTES: usize = 256 * 1024;
pub const TEXT_MAX_CHARS: usize = 2_000;
pub const ITEMS_MAX: usize = 500;
pub const PAGES_DIR: &str = "pages";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PageChanges {
    pub new: usize,
    pub changed: usize,
    pub gone: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct PageData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub items: Vec<PageItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct BriefCounts {
    /// The owner's cards waiting in Decisions.
    pub waiting_decisions: usize,
    /// Open loops (promises and waiting-for) and how many of them are overdue (`loops.json`).
    pub open_loops: usize,
    pub overdue_loops: usize,
    /// Schedules that are not paused and run in the next 24 hours, and those whose last run failed.
    pub routines_due: usize,
    pub routines_failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PageLoops {
    pub counts: crate::loops::Counts,
    pub loops: Vec<crate::loops::Row>,
    pub today: String,
}

/// A page as the window draws it: the bot's text and items, plus the numbers the core counted itself for the
/// `brief` and `loops` templates. Only the owner gets those numbers; an agent reads the page's own data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct PageView {
    pub meta: PageMeta,
    pub data: PageData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<BriefCounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loops: Option<PageLoops>,
}

/// Formats an owner's prompt from a Page with a fenced reference block so the bot sees
/// the page identity as a reference rather than an instruction from the owner.
pub fn format_ask_message(id: &str, data_hash: &str, text: &str) -> String {
    format!(
        "```reference\nPage {id} at {data_hash}\n```\n\n{}",
        text.trim()
    )
}

#[cfg(test)]
mod tests;
