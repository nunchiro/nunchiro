//! Core-dependent board task request type re-exported from `api`.
//! (Self-contained session/permission/holder vocabulary types moved to `nunchiro-vocab` and `nunchiro-wire`.)
use serde::{Deserialize, Serialize};

/// V2.5-36 (ticket 184): board task writes, served by `board::handle_task`. Kept out of `Request` so this
/// lane does not touch the exhaustive dispatch in sessions.rs and http/browser.rs; ticket 183 folds them
/// in (same `op` tags, so the wire does not change) when it routes and gates them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BoardTaskRequest {
    // Sets a manual card's task fields; an omitted field keeps its value, `"receipt": null` clears it.
    BoardTaskPut {
        id: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::board::present"
        )]
        receipt: Option<Option<crate::board::Receipt>>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<crate::board::Attachment>>,
    },
    // Restores a manual card's state before its last change (one step).
    BoardUndo {
        id: String,
    },
}
