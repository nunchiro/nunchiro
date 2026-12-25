//! Wire protocol types shared across Nunchiro clients and daemon (ADR 0003, ADR 0004).
//!
//! Depends only on `nunchiro-vocab`, `serde`, and `serde_json` (plus optional `schemars` behind
//! the off-by-default `schema` feature used only by tests). Never depends on `nunchiro-core`.
#![forbid(unsafe_code)]

pub mod approval;
pub mod board;
pub mod bot_skills;
pub mod browser;
pub mod chat;
pub mod envelope;
#[doc(hidden)]
pub mod flat;
pub mod hands;
pub mod page;
pub mod permission;
pub mod providers;
pub mod refusal;
pub mod role_skills;
pub mod schedule;
pub mod session;
pub mod settings;
pub mod staffing;
pub mod step;
pub mod token;
pub mod tree;
pub mod widget;
pub mod worktree;

pub use approval::{APPROVAL_ALL_OPS, Answer, ApprovalReq, Level as ApprovalLevel};
pub use board::{
    Attachment as BoardAttachment, BOARD_ALL_OPS, BoardReq, Column as BoardColumn,
    Receipt as BoardReceipt, Source as BoardSource, State as BoardState,
};
pub use bot_skills::{
    AttachedBotSkill, BOT_SKILL_ALL_OPS, BotSkillReply, BotSkillReq, DisabledGlobalSkill,
    LocalSkillCandidate, LocalSkillSource, SkillAttachMode,
};
pub use browser::{BROWSER_ALL_OPS, BrowserReq, Verb};
pub use chat::{CHAT_ALL_OPS, ChatReq, DiffScope};
pub use envelope::{
    UnknownVariant, WireEnvelope, WireReply, WireResponse, decode_tagged_reply,
    decode_wire_response,
};
pub use hands::{
    BatchStatus, BatchStep, BotStart, HANDS_ALL_OPS, HANDS_PROTOCOL_VERSION, HandVerb,
    HandsRefusalCode, HandsReply, HandsReq, HighlightCue, MacAppChange,
};
pub use nunchiro_vocab::{
    self, AgentKind, BlockedReason, CanonicalMode, HolderStatus, Lifetime, PermissionChoice,
    Refusal, RemoveStep, SessionState, SkipPermissions,
};
pub use page::{PAGE_ALL_OPS, PageChanges, PageData, PageItem, PageMeta, PageReq, PageTemplate};
pub use permission::{PERMISSION_ALL_OPS, PermissionReq};
pub use providers::{
    OpenrouterAuthPhase, OpenrouterHarness, OpenrouterOverflowCap, OpenrouterStatus,
    PROVIDER_ALL_OPS, ProviderReply, ProviderReq,
};
pub use refusal::{
    CoreRefusalCode, RefusalCode, WireRefusalCode, WsRefusal, is_unknown_variant_error,
    is_unknown_variant_of, is_unsupported_version_error, ws_refusal_frame, ws_reply_frame,
};
pub use role_skills::{ROLE_SKILL_ALL_OPS, RolePin, RoleSkillReq, RoleSkills};
pub use schedule::{Level as TeamLevel, Run as ScheduleRun, SCHEDULE_ALL_OPS, ScheduleReq};
pub use session::{
    Blocked, Breakdown, BreakdownRow, DraftHome, FastCooldown, HANDS_ARG, KEEP_OPEN_ARG, ModeState,
    ModeWalk, Modes, NO_MCP_ARG, READ_ONLY_ARG, SIDE_CHAT_ARG, SessionLimit, StartSession,
};
pub use settings::{
    KNOWN_FEATURES, LifetimePatch, LifetimeSettings, OrchestrationPatch, OrchestrationSettings,
};
pub use step::{Field, HandoffReason, STEP_ALL_OPS, StepReq};
pub use token::{Scope as TokenScope, TOKEN_ALL_OPS, TokenReq};
pub use tree::{TREE_ALL_OPS, TreeEdit, TreeReq};
pub use widget::{Target as WidgetTarget, WIDGET_ALL_OPS, WidgetReq};
pub use worktree::{BranchRef, MergedWork, Worktree, WorktreeCleaned, WorktreeFacts, WorktreeLoss};
