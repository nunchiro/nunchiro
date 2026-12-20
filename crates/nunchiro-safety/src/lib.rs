//! Pure safety decision kernel for Nunchiro (ADR 0003).
//!
//! Enforces `#![no_std]` (with `extern crate alloc;` only), depends solely on `nunchiro-vocab`,
//! and combines `#![forbid(unsafe_code, ...)]` with Clippy I/O, process, network, environment,
//! and clock bans in `clippy.toml`. Every decision takes closed facts and returns a typed verdict
//! or non-`Clone` consuming permit with a private constructor. OS and disk fact loaders stay in
//! `nunchiro-core`.
#![no_std]
#![forbid(
    unsafe_code,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::dbg_macro
)]

extern crate alloc;

pub mod authority;
pub mod authorize;
pub mod caps;
pub mod grants;
pub mod hands;
pub mod home_lock;
pub mod outward;
pub mod secret;
pub mod step;

// `authority::meet` stays behind its module path: `meet` here is the permission meet of `caps`.
pub use authority::{Allow, Authority, AuthorityShort, Need};
pub use authorize::{
    AuthRefusal, Authorized, BrowserRole, CallerClass, TokenScope, authorize, check_access,
    local_only, local_only_sentence,
};
pub use caps::{
    CapsCore, CapsCoreAsk, CapsCoreRefusal, ClaudeLimits, DEPTH_DEFAULT, DEPTH_RANGE, Limits,
    ceiling, clamp_core, effective_depth_limit, meet, name as permission_name, offers, rank,
    resolve, step_down,
};
pub use grants::{
    GrantsRefusal, LaunchGrantsInput, ResolvedLaunchGrants, attenuate_grants, resolve_launch_grants,
};
pub use hands::{
    APPLE_PLATFORM_TEAM_ID, AllowedAppEntry, AppIdentity, DenyCategory, HandsAppPermit,
    HandsPolicyRefusal, check_hard_denylist, decide_target_app, holds_personal_data,
    is_personal_browser, is_valid_bundle_id, is_valid_team_id, validate_allowlist_entry,
};
pub use home_lock::{
    ALLOW_HOME_CONNECTORS_FLAG, ASK_SHELL, Decision as HomeLockDecision, HomeLockFacts,
    HomeLockPermit, HomeLockRefusal, Mode as HomeLockMode, NO_CARD, NO_HOME_CONNECTORS_FLAG,
    NO_MCP_FLAG, decide_facts as decide_home_lock_facts, decide_verdict as decide_home_lock,
    skill_get_line,
};
pub use outward::{
    CALENDAR, Kind as OutwardKind, MAIL, OutwardApproval, OutwardFacts, OutwardPermit,
    OutwardRefusal, OutwardSink, OutwardTarget, classify_tool, classify_tool_in_home,
    decide_outward, publishes_in_home,
};
pub use secret::{Confirm, FieldFacts, FillFacts, FillPermit, FillRefusal, decide_fill};
pub use step::{
    AskReason, AutonomyFacts, CommitKind, FieldPaymentKind, HandsBudget, HandsClass,
    HandsControlFacts, HandsScope, HandsVerbKind, LinkFacts, PaymentEvidence, STEP_STALE,
    ScopeRead, ShortcutFacts, StepDecision, StepWitnessFacts, classify_field_hint,
    classify_hands_action, decide_hands_step, decide_step, hands_budget, has_commit_signal,
    has_money_amount, has_pay_signal, has_strong_pay_signal, has_weak_pay_signal,
    host_matches_lease, is_wallet_button_text, may_remember, record_field_hint, url_query_acts,
};
