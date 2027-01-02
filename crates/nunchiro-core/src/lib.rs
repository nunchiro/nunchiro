//! Headless session ownership, independent of clients.
pub(crate) mod access;
mod account_carry; // ticket 451 step 2
mod account_near; // ticket 1126: the card at 98% of the week, the optional automatic switch
mod account_signin; // ticket 178 finding 20
pub mod accounts; // v2-2a
pub mod acp; // V2-4a
mod agent_canary; // ticket 1100: new agent versions checked against the screen readers
pub mod agent_models; // ticket 1100: Codex's own model list
mod agent_permission; // ticket 362
mod agent_update; // ticket 358
pub mod api;
pub mod caps; // ORCH-2 K3 (O2-03): a seat's capabilities, the meet of request, parent and place
pub mod claude_quota; // OD28-01h
pub mod codex_reset; // needs 225
pub mod database; // the task database of a home, or none
mod dirfd; // ticket 452
pub mod folder_grant; // the Assistant's folders, given in the owner's message
pub mod home_lock; // ticket 1002 lane 1: the Home seat lock
pub mod outward; // ticket 1130 S1: outward actions ask in every session
pub mod send_command; // a send command the owner named runs only through its Outbox card
pub(crate) mod session_context;
pub mod storage_report; // what uses the disk, by kind, age and state of the session
pub mod usage; // v2-2c
pub mod user_commands; // ticket-98
// v1b-14
pub mod approval;
pub mod browser; // V2.5-20
pub mod delivery;
pub mod projects; // V2.5-15
// v1b-11
pub mod diff;
pub mod digest; // lead structure m5 F3: the daily Digest
pub mod events; // ticket 573 slice 2
pub mod governor; // the Mac's line for heavy work
pub mod grants;
pub mod hands;
pub mod machines; // v1a-06
// v1b-15
pub mod board;
// v1b-08
pub mod files;
pub mod holder; // v2-1a
pub mod http;
mod identity;
pub mod images; // v1b-05
pub mod login_path; // ticket 575
pub mod logs; // v2-13a
pub mod loops; // ticket 1003
mod opener; // ticket 800
pub mod outbox; // ticket 1002 lane 2
pub mod pages;
pub mod permissions;
pub mod probe; // shared OS hardware and memory-pressure probe
pub mod proc_id; // ORCH-2 O2-05: process identity
pub mod process; // V2-1b r3: `setsid` for the CLI restart helper
mod user_env; // ticket 260
// v1a-13
mod codex_sandbox; // v1b-38
mod folder_trust; // whether an agent already trusts a folder: the core's Reviewer never starts into that question
mod peer;
mod pty;
pub mod queue;
pub mod record; // counts of delivered and resent prompts and of core restarts
mod replay;
pub mod rights_files; // the files that hold rights, and what an edit changes in them
pub mod room; // ticket 571
pub mod server;
mod sessions;
pub mod staffing; // which harness, model, pool and machine a role's seat runs on
pub mod start_secrets; // ticket 457
pub(crate) mod stop;
mod store;
/// The sessions.json versions this core writes (`nunchiro diagnose` reads the same ones).
pub use store::{TOKEN_VERSION as STORE_TOKEN_VERSION, VERSION as STORE_VERSION};
pub use user_env::SUGGESTIONS as SUGGESTIONS_ENV; // the CLI clears it before it starts a core
pub mod project_notes; // lead structure F5
pub mod team; // owner 2026-11-16: teammates
pub mod templates;
pub mod tokens; // ticket 573
pub mod transcript_record;
pub mod waiting;
// v1b-02
pub mod chat;

// v1b-17
pub mod sandbox;
pub mod schedule; // V2.5-11
// v1a-40
mod scrollback;
// v1a-38b
pub mod scrollback_edit;
// v1b-19
pub mod plugins; // panels, commands and settings from one approved folder
pub mod plugins_online; // the plugin catalogue
pub mod widgets;
// v1a-47
pub mod themes_online;
// v25f F7
mod git_prefs; // SET-PARITY-01: the S5 values the Git page and, later, the phone show
pub mod git_providers;
pub mod git_write; // the Diff panel's Push, after the window's confirm
pub mod text_gen; // the Create PR form's Write with AI
// Ticket 335
mod auto_pull;
// v2-8c
pub mod pr; // V2.5-8/9
pub mod pr_live;
// V2-8a
pub mod worktree_clean;
pub mod worktree_setup; // ticket 259
pub mod worktree_shared; // ticket 253
// V2-CF5 (needs 124)
pub mod keep_awake;
// v2-9a
pub mod tree;
// ticket 276
pub mod extensions;
// v2-10c
mod judge; // the user's judge, sandboxed, never with the owner's authority
pub mod ledger; // ticket 990 slice g: the job ledger
pub mod library;
pub mod libs;
pub mod liveness; // ORCH-2 O2-05: seat state and the item stall watch (Phase 0b: shadow only)
pub mod model_intel; // 3-layer grounded model intelligence & new-model discovery
pub mod notes; // ticket 990 slice h: accepted notes
mod playbook; // the user's rules as a file in the project; an agent's edit waits for the user
pub mod policy; // the refusal by time (U3), and what is left of the work modes
pub mod roles; // ticket 990 slice i: the user's roles
// v2-5a
pub mod export; // the user's data out to one file and into a fresh home
pub mod firstrun;
pub mod import; // V2.5-12
// v2-5b
#[cfg(test)]
mod gate_memory_tests; // memory is context, not permission
pub mod pressure; // a new seat waits while the Mac is low on memory
pub mod problems;
pub mod providers;
#[cfg(test)]
mod test_alloc;
#[cfg(test)]
mod worktree_base_tests; // ticket 374 // the test binary's allocator: allocation counts and freed-secret probe
