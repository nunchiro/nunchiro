//! Wire protocol types shared across Nunchiro clients and daemon (ADR 0003, ADR 0004).
//!
//! Depends only on `nunchiro-vocab`, `serde`, and `serde_json` (plus optional `schemars` behind
//! the off-by-default `schema` feature used only by tests). Never depends on `nunchiro-core`.
#![forbid(unsafe_code)]

pub mod browser;
pub mod envelope;
mod flat;
pub mod hands;
pub mod page;
pub mod refusal;
pub mod session;
pub mod settings;
pub mod step;
pub mod worktree;

pub use browser::{BROWSER_ALL_OPS, BrowserReq, Verb};
pub use envelope::{UnknownVariant, WireEnvelope, WireResponse};
pub use hands::{
    HANDS_ALL_OPS, HANDS_PROTOCOL_VERSION, HandVerb, HandsRefusalCode, HandsReply, HandsReq,
};
pub use nunchiro_vocab::{
    self, AgentKind, BlockedReason, CanonicalMode, HolderStatus, Lifetime, PermissionChoice,
    RemoveStep, SessionState, SkipPermissions,
};
pub use page::{PAGE_ALL_OPS, PageChanges, PageData, PageItem, PageMeta, PageReq, PageTemplate};
pub use refusal::RefusalCode;
pub use session::{
    Blocked, Breakdown, BreakdownRow, DraftHome, FastCooldown, HANDS_ARG, KEEP_OPEN_ARG, ModeState,
    ModeWalk, Modes, NO_MCP_ARG, READ_ONLY_ARG, SIDE_CHAT_ARG, SessionLimit, StartSession,
};
pub use settings::{
    KNOWN_FEATURES, LifetimePatch, LifetimeSettings, OrchestrationPatch, OrchestrationSettings,
};
pub use step::{Field, HandoffReason, STEP_ALL_OPS, StepReq};
pub use worktree::{BranchRef, Worktree, WorktreeCleaned, WorktreeFacts, WorktreeLoss};
