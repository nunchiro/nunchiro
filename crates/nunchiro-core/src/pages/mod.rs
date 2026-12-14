//! Built-in pages: read-only, schema-checked views backed by core storage.
//!
//! A page is a view, never an authority. Bots write plain text and keyed items;
//! core owns counts, links, ownership checks, and delivery of owner asks.
pub(crate) mod dispatch;
pub mod store;
pub mod validate;

pub use nunchiro_wire::page::{PageChanges, PageData, PageItem, PageMeta, PageReq, PageTemplate};
use serde::{Deserialize, Serialize};
pub use store::{get_page, list_pages, put_page, read_meta};

pub const ID_MAX: usize = 40;
pub const DATA_MAX_BYTES: usize = 256 * 1024;
pub const TEXT_MAX_CHARS: usize = 2_000;
pub const ITEMS_MAX: usize = 500;
pub const PAGES_DIR: &str = "pages";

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
