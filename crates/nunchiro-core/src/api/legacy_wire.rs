//! Canonical `ALL_OPS`, `LEGACY_ALL_OPS`, and wire definition for remaining legacy `Request` variants.
use super::{AgentKind, LifetimePatch, RemoveStep, WorktreeLoss};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
/// Complete canonical list of all `Request` flat-wire `op` discriminators in declaration order.
pub const ALL_OPS: &[&str] = &[
    "remote_service",
    "remote",
    "add_machine",
    "forget_machine",
    "machine_set",
    "machine_list",
    "machine_meta_set",
    "machine_start",
    "machine_settings",
    "admit",
    "machine_details",
    "machine_aliases",
    "machine_probe",
    "machine_share",
    "machine_trust",
    "machine_status",
    "health",
    "links",
    "machine_policy",
    "place_explain",
    "place_start",
    "folder_probe",
    "forwarded",
    "chat_page",
    "handoff_preview",
    "handoff_send",
    "pr_chip",
    "subagents",
    "pr_live",
    "pr_live_set",
    "pr_watch",
    "pr_front",
    "pr_view",
    "pr_list",
    "pr_merge",
    "pr_branch",
    "git_push",
    "pr_draft",
    "pr_write",
    "pr_write_cancel",
    "commit_draft",
    "git_commit",
    "pr_create",
    "libs_resolve",
    "libs_entry",
    "token_create",
    "token_list",
    "token_revoke",
    "account_list",
    "account_check",
    "account_add",
    "account_rename",
    "account_usage",
    "codex_reset_read",
    "codex_reset_use",
    "codex_reset_log",
    "usage_detail",
    "session_context",
    "user_commands",
    "account_remove",
    "account_sign_in",
    "account_sign_in_code",
    "account_sign_in_cancel",
    "account_sign_in_state",
    "agent_update_start",
    "agent_update_cancel",
    "agent_update_state",
    "agent_models",
    "first_run",
    "problem_fix",
    "worktree",
    "agent_send",
    "agent_prompt",
    "folder_offer",
    "folder_remove",
    "steer_now",
    "agent_keys",
    "agent_read",
    "agent_get",
    "agent_failover",
    "events",
    "cancel_send",
    "board_snapshot",
    "board_seen",
    "board_put",
    "board_delete",
    "board_move",
    "board_resolve",
    "board_columns_put",
    "board_settings_put",
    "board_task_put",
    "board_undo",
    "board_done",
    "board_add",
    "board_self",
    "tree_get",
    "tree_edit",
    "start",
    "start_anyway",
    "start_or_wait",
    "memory_wait_list",
    "memory_wait_go",
    "memory_wait_cancel",
    "mac_run_now",
    "list",
    "snapshot",
    "read",
    "send_text",
    "send_keys",
    "resize",
    "close",
    "close_idle",
    "session_tidy",
    "close_undo",
    "label",
    "hook",
    "queue_connect",
    "answer",
    "window_answer",
    "stop",
    "exit",
    "exit_if_idle",
    "exit_blockers",
    "window_auth",
    "board_source_status",
    "board_source_grant",
    "board_source_move",
    "files_list",
    "file_read",
    "file_write",
    "files_search",
    "acp_agent_status",
    "acp_agent_grant",
    "acp_agents",
    "acp_agent_check",
    "acp_agent_add",
    "acp_agent_login",
    "acp_agent_sign_in",
    "acp_agent_sign_in_state",
    "acp_agent_sign_in_cancel",
    "acp_agent_sign_out",
    "acp_agent_try",
    "extensions_list",
    "extensions_mcp_add",
    "extensions_mcp_remove",
    "extensions_item_files",
    "extensions_item_read",
    "extensions_item_save",
    "extensions_skill_new",
    "extensions_item_remove",
    "approval_status",
    "approval_grant",
    "setup_status",
    "setup_grant",
    "diff_list",
    "diff_file",
    "quit_settings",
    "git_providers",
    "permission_answers",
    "layout",
    "widget_list",
    "widget_run",
    "widget_act",
    "widget_page",
    "widget_page_data",
    "plugin",
    "trigger",
    "switch_model",
    "set_mode",
    "agent_permission_get",
    "agent_permission_set",
    "agent_command_status",
    "agent_command_check",
    "agent_command_grant",
    "agent_command_reset",
    "image_put",
    "project_create",
    "project_clone",
    "project_clone_state",
    "project_clone_cancel",
    "open_in_editor",
    "editor_apps",
    "project_icon_set",
    "project_icon_get",
    "project_folders",
    "project_locate",
    "schedule_list",
    "schedule_add",
    "schedule_remove",
    "schedule_run_now",
    "schedule_pause",
    "schedule_precheck",
    "routine",
    "schedule_propose",
    "trigger_propose",
    "skill_propose",
    "skill_undo",
    "receipt_undo",
    "bot_offer",
    "bot_face_set",
    "bot_face_clear",
    "bot_face_upload",
    "bot_face_get",
    "bot_face_propose",
    "bot_templates",
    "bot_template_install",
    "bot_export",
    "bot_memory",
    "schedule_change",
    "outbox_stage",
    "outbox_spend",
    "agent_list",
    "limit_resume",
    "typing",
    "send_now",
    "send_later",
    "send_attach",
    "send_detach",
    "draft_taken",
    "draft_put_back",
    "take_back",
    "direct",
    "team_open",
    "task",
    "role",
    "note",
    "room_send",
    "room_reply",
    "room_check",
    "room_thread",
    "room_read",
    "room_pin",
    "room_answer",
];

/// Flat-wire `op` discriminators for the remaining legacy `Request` variants.
pub(crate) const LEGACY_ALL_OPS: &[&str] = &[
    "pr_chip",
    "pr_live",
    "pr_live_set",
    "pr_watch",
    "pr_front",
    "pr_view",
    "pr_list",
    "pr_merge",
    "pr_branch",
    "git_push",
    "pr_draft",
    "pr_write",
    "pr_write_cancel",
    "commit_draft",
    "git_commit",
    "pr_create",
    "libs_resolve",
    "libs_entry",
    "account_list",
    "account_check",
    "account_add",
    "account_rename",
    "account_usage",
    "codex_reset_read",
    "codex_reset_use",
    "codex_reset_log",
    "usage_detail",
    "user_commands",
    "account_remove",
    "account_sign_in",
    "account_sign_in_code",
    "account_sign_in_cancel",
    "account_sign_in_state",
    "agent_update_start",
    "agent_update_cancel",
    "agent_update_state",
    "agent_models",
    "first_run",
    "problem_fix",
    "worktree",
    "board_snapshot",
    "board_seen",
    "board_put",
    "board_delete",
    "board_move",
    "board_resolve",
    "board_columns_put",
    "board_settings_put",
    "board_task_put",
    "board_undo",
    "board_done",
    "board_add",
    "board_self",
    "tree_get",
    "tree_edit",
    "stop",
    "exit",
    "exit_if_idle",
    "exit_blockers",
    "window_auth",
    "board_source_status",
    "board_source_grant",
    "board_source_move",
    "files_list",
    "file_read",
    "file_write",
    "files_search",
    "acp_agent_status",
    "acp_agent_grant",
    "acp_agents",
    "acp_agent_check",
    "acp_agent_add",
    "acp_agent_login",
    "acp_agent_sign_in",
    "acp_agent_sign_in_state",
    "acp_agent_sign_in_cancel",
    "acp_agent_sign_out",
    "acp_agent_try",
    "extensions_list",
    "extensions_mcp_add",
    "extensions_mcp_remove",
    "extensions_item_files",
    "extensions_item_read",
    "extensions_item_save",
    "extensions_skill_new",
    "extensions_item_remove",
    "quit_settings",
    "git_providers",
    "layout",
    "widget_list",
    "widget_run",
    "widget_act",
    "widget_page",
    "widget_page_data",
    "plugin",
    "trigger",
    "project_create",
    "project_clone",
    "project_clone_state",
    "project_clone_cancel",
    "open_in_editor",
    "editor_apps",
    "project_icon_set",
    "project_icon_get",
    "project_folders",
    "project_locate",
    "schedule_list",
    "schedule_add",
    "schedule_remove",
    "schedule_run_now",
    "schedule_pause",
    "schedule_precheck",
    "routine",
    "schedule_propose",
    "trigger_propose",
    "skill_propose",
    "skill_undo",
    "receipt_undo",
    "bot_offer",
    "bot_face_set",
    "bot_face_clear",
    "bot_face_upload",
    "bot_face_get",
    "bot_face_propose",
    "bot_templates",
    "bot_template_install",
    "bot_export",
    "bot_memory",
    "schedule_change",
    "team_open",
    "task",
    "role",
    "note",
    "room_send",
    "room_reply",
    "room_check",
    "room_thread",
    "room_read",
    "room_pin",
    "room_answer",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum LegacyWire {
    // v2-8b: the last known PR state from the chat's `gh pr` results; window only, no network.
    PrChip {
        id: String,
    },
    // v2-8c: live PR status through the user's gh (opt-in); window only. A read, with `url` the PR it asks about.
    PrLive {
        #[serde(default)]
        url: Option<String>,
    },
    // v2-8c: the setting and its one-time offer; an absent field stays.
    PrLiveSet {
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        offered: Option<bool>,
    },
    // v2-8c: "Watch PR" (a pin, stored per machine).
    PrWatch {
        url: String,
        on: bool,
    },
    // v2-8c: the window's in-front heartbeat.
    PrFront {
        front: bool,
    },
    // V2.5-8: the PR view through the user's gh (live PR status on); window only.
    PrView {
        url: String,
    },
    // V2.5-9: the open PRs of the repositories the core knows (agent-created or pinned); window only. `issues`: their
    // open issues instead (the dialog's Issues tab, `pr::issues`); a link to one of them is read by `PrView`.
    PrList {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        issues: bool,
    },
    // V2.5-9: merge through the user's gh after the window's confirm step, which sends the head commit it showed
    // (`gh pr merge --match-head-commit`); window only.
    PrMerge {
        url: String,
        method: String,
        #[serde(default)]
        head: String,
    },
    // Ticket 373: the PR of the branch checked out in `path` (a worktree folder), through the user's gh run there (live
    // PR status on); window only.
    PrBranch {
        path: String,
    },
    // The Diff panel's Push after the window's confirm strip, which sends the head commit it showed; the core checks
    // the branch again and runs `git push <remote> <head>:refs/heads/<branch>` in the session's folder. Window only.
    GitPush {
        session: String,
        #[serde(flatten)]
        shown: crate::git_write::Shown,
    },
    // The Diff panel's Create PR form: what it starts with (commit subjects, the PR template, the bases). Window only.
    PrDraft {
        session: String,
    },
    // The form's Create PR: checked and pushed as `GitPush`, then `gh pr create` with the body on stdin. Window only.
    // The form's Write with AI: one separate run of the session's agent CLI that answers a title and a description;
    // its Cancel stops that run alone. Window only. `commit`: the Commit form's, the same run over the uncommitted
    // changes, answering a commit message.
    PrWrite {
        session: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        commit: bool,
    },
    PrWriteCancel {
        session: String,
    },
    // The Diff panel's Commit form as it opens: the commit HEAD names and the fingerprint of the changes a commit would
    // take (git_write.rs `changes`). Window only.
    CommitDraft {
        session: String,
    },
    // The Commit form's Commit (its Write with AI is `PrWrite` with `commit`): commits every change in the session's
    // repository with the message the form shows (`head`: the commit HEAD named when the form opened, empty on an
    // unborn branch; `changes`: the fingerprint from `CommitDraft` or the Write with AI that filled the message).
    // Window only.
    GitCommit {
        session: String,
        message: String,
        #[serde(default)]
        head: String,
        #[serde(default)]
        changes: String,
    },
    PrCreate {
        session: String,
        #[serde(flatten)]
        shown: crate::git_write::Shown,
        title: String,
        body: String,
        base: String,
        #[serde(default)]
        draft: bool,
    },
    // v2-10c: owner only and local (the app's `serve`), answered by the socket server before any session check.
    // Reads the library cache; Allow, auto-allow and Remove are window-only `libs::Op`, never a `Request`.
    LibsResolve {
        urls: Vec<String>,
        #[serde(default)]
        requester: String,
    },
    LibsEntry {
        sha384: String,
    },
    // v2-2a: owner and window only. The list probes each account's signed-in state; an add creates the account and
    // opens its login tab.
    AccountList,
    // v2-2a r2: probes the agent's "Your own" config, only on the owner's request (at most once a minute). Accounts probe
    // 11-10: `force` (the owner's Check or Check again) probes even within that minute; a page opening never sets it.
    AccountCheck {
        agent: crate::accounts::Agent,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        force: bool,
    },
    AccountAdd {
        agent: crate::accounts::Agent,
        label: String,
    },
    // Ticket 358: owner and window only, local only. A new name for an added account; its id and folder stay.
    AccountRename {
        agent: crate::accounts::Agent,
        id: String,
        label: String,
    },
    // v2-2c: tokens today and over 7 days per account, counted from local transcripts; window and owner only.
    // Ticket 1031: `limits` reads only the records that carry limits (Codex), for the status bar's usage block: the
    // rows keep their shape and Claude's token counts are 0. Days of Claude transcripts are not read for it.
    AccountUsage {
        #[serde(default)]
        limits: bool,
        /// When true, bypasses the quiet TTL cache on the local `agy --print /usage --output-format json` probe.
        #[serde(default)]
        refresh: bool,
    },
    // Needs 225 (codex_reset.rs): Codex reset tickets through the user's own `codex`, only while `usage.codex_resets`
    // is on. Read and log are the owner's (window, owner socket); use is the owner's confirmed click, or a session's
    // ask under the owner's agent policy. Never forwarded to or from another machine, never from a browser or widget.
    CodexResetRead {
        account: String,
    },
    CodexResetUse {
        // The owner's account pick (`own` when absent); a session names none and asks for its own.
        #[serde(default)]
        account: Option<String>,
        #[serde(default)]
        reason: String,
    },
    CodexResetLog,
    // v4 Usage page (usage.html v4): sums over the last `days` (1, 7, 30 or 90) by agent, model, folder and agent
    // session, the 42-day grid and the weekday-by-hour grid, from local transcripts; window and owner only.
    UsageDetail {
        days: u32,
        // Ticket 324: one account as `agent:id`; absent means every account.
        #[serde(default)]
        account: Option<String>,
        // Ticket 324, "Nunchiro sessions only": the agent session ids to count; absent means every record on this Mac.
        #[serde(default)]
        sessions: Option<Vec<String>>,
    },
    // ticket-98: the `/` menu's user-level commands, skills and prompts for an agent kind; read only, window and owner only.
    UserCommands {
        kind: AgentKind,
    },
    // v2-2d: owner and window only, local only. Check counts the sessions that lose their history (refused while one
    // is live or resumable); Logout opens the agent's own logout tab; Move puts the folder in `accounts/.trash/` once
    // logout exited 0 or `leftovers` confirms what it left.
    AccountRemove {
        agent: crate::accounts::Agent,
        id: String,
        step: RemoveStep,
        #[serde(default)]
        leftovers: bool,
    },
    // Ticket 178 finding 20: owner and window only, local only. A sign-in runs the agent's own login headless in a new
    // account folder (or the signed-out account `id`), opens its sign-in link in the default browser and registers a
    // new account only once its status command says signed in. Code hands a pasted code to the login's stdin; State
    // reads an attempt; Cancel stops it.
    AccountSignIn {
        agent: crate::accounts::Agent,
        label: String,
        #[serde(default)]
        id: Option<String>,
    },
    AccountSignInCode {
        attempt: String,
        code: String,
    },
    AccountSignInCancel {
        attempt: String,
    },
    AccountSignInState {
        attempt: String,
    },
    // Ticket 358: owner and window only, local only. A tool's update runs its one fixed command from the core's table
    // (agent_update.rs); the tool enum is all a caller chooses. State answers from memory; Cancel ends the update's group.
    AgentUpdateStart {
        tool: crate::agent_update::Tool,
    },
    AgentUpdateCancel {
        tool: crate::agent_update::Tool,
    },
    AgentUpdateState,
    /// Ticket 1100: the models the window offers per agent (Codex's own catalog, else the fixed list).
    AgentModels,
    // v2-5a: agents found on PATH with versions and the transcript counts of their own folders; read only, owner and window only.
    FirstRun,
    // v2-5b: a problem card's fix on an ended session (restart, or start without Nunchiro hooks); owner and window only.
    ProblemFix {
        id: String,
        fix: crate::problems::Fix,
    },
    // V2-8a: `rename` changes the label only; `restore` re-adds a removed worktree at its path from its kept branch;
    // `create` with no branch derives it from `from` (the window's one field: text, a GitHub URL, or empty).
    // `confirm` is the loss the user saw: a dirty remove without the same list removes nothing (owner only).
    Worktree {
        operation: String,
        project: Option<PathBuf>,
        path: Option<PathBuf>,
        branch: Option<String>,
        base: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm: Option<WorktreeLoss>,
    },
    // v1b-15
    BoardSnapshot,
    BoardSeen {
        id: String,
        completion_seq: u64,
    },
    BoardPut {
        id: Option<String>,
        title: String,
        #[serde(default)]
        note: String,
        session_id: Option<String>,
        column: Option<String>,
    },
    BoardDelete {
        id: String,
    },
    BoardMove {
        source: crate::board::Source,
        id: String,
        column: String,
    },
    // v1b-18: owner only; refused with "card changed" when `updated_at` is not the card's current one.
    BoardResolve {
        identity: String,
        updated_at: u64,
    },
    // v1b-16: replaces board.toml's columns; refused unless `revision` matches the last snapshot.
    BoardColumnsPut {
        revision: String,
        columns: Vec<crate::board::Column>,
    },
    // V2.5-38 (ticket 186): writes board.toml `[settings]`; the owner's and the window's only, refused unless
    // `revision` matches the last snapshot (the board_columns_put rule).
    BoardSettingsPut {
        revision: String,
        stale_minutes: u32,
        turn_end_nudge: bool,
        // Ticket 1066: absent keeps the board's current value.
        #[serde(default)]
        done_days: Option<u32>,
    },
    // V2.5-35 (ticket 183): `BoardTaskRequest` on the socket, same JSON; served by `board::rights::serve`.
    BoardTaskPut {
        id: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        #[serde(default, deserialize_with = "crate::board::present")]
        receipt: Option<Option<crate::board::Receipt>>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<crate::board::Attachment>>,
    },
    // V2.5-35: owner only.
    BoardUndo {
        id: String,
    },
    // V2.5-35: stores the receipt (when given) and moves the card into the first `proof` column.
    BoardDone {
        id: String,
        #[serde(default)]
        receipt: Option<crate::board::Receipt>,
    },
    // V2.5-35: a new card with its task fields in one write; a refused task field leaves no card.
    BoardAdd {
        title: String,
        #[serde(default)]
        group: Option<String>,
        #[serde(default, rename = "ref")]
        reference: Option<String>,
        #[serde(default)]
        waits_on: Option<Vec<String>>,
        #[serde(default)]
        attachments: Option<Vec<crate::board::Attachment>>,
    },
    // V2.5-35: the caller's attached card (a snapshot with that one card, or none); sessions only.
    BoardSelf,
    // v2-9a: owner and window only.
    TreeGet,
    TreeEdit {
        edit: crate::tree::TreeEdit,
    },
    Stop,
    // V2-1b: the core exits and leaves every agent running in its holder (`serve restart`); the next core reattaches.
    Exit,
    // F24: `exit`, refused with `server::EXIT_BUSY` while it would lose work (`Sessions::exit_blockers`). Owner only.
    // `holder_floor` is the asking binary's `frame::MIN_COMPATIBLE`: an older core cannot know the next one's.
    ExitIfIdle {
        holder_floor: u16,
    },
    // Ticket 1130 A-D3: what `exit_if_idle` would count now, without exiting, so `update install` waits before it swaps
    // the bundle instead of after. Owner only.
    ExitBlockers {
        holder_floor: u16,
    },
    // v1a-13: the window's port and token, for an owner peer outside every session (the app at page load).
    WindowAuth,
    // v1b-17
    BoardSourceStatus {
        name: String,
    },
    BoardSourceGrant {
        name: String,
        level: crate::approval::Level,
        hash: String,
    },
    BoardSourceMove {
        name: String,
        id: String,
        column: String,
    },
    // v1b-08: confined file access. `root` is a session id or `data`; `path` is relative. Ticket 820 adds the one write.
    FilesList {
        root: String,
        #[serde(default)]
        path: String,
    },
    FileRead {
        root: String,
        path: String,
    },
    /// Ticket 820: the window's one file write. Replaces a text file the window read, refused unless the file on disk
    /// still has `hash` (the `file_read` reply's). Session folders only, never `data`; owner window only.
    FileWrite {
        root: String,
        path: String,
        text: String,
        hash: String,
    },
    FilesSearch {
        root: String,
        query: String,
        #[serde(default)]
        path: String,
        /// Ticket 821 (quick open): match the relative path, any case, instead of the text.
        #[serde(default)]
        names: bool,
    },
    // V2-4a: the approval sheet of an `agents.toml` entry, and its grant at the hash the sheet showed. The grant is
    // human-only: window and owner outside every session (never a session token, the agent CLI or a remote caller).
    AcpAgentStatus {
        name: String,
    },
    AcpAgentGrant {
        name: String,
        hash: String,
    },
    // V2-4b: the setup requests of Settings > Agents. All four are the owner's and the window's alone, like the grant.
    /// Terminal agents found on the core's PATH and the ACP rows (the bundled known list plus `agents.toml`).
    AcpAgents,
    /// The pre-approval check of a typed entry: handshake only, confined, 5 s.
    AcpAgentCheck {
        entry: crate::acp::config::Entry,
        /// The owner pressed "Run check" on an entry that came from agents.toml and is not approved as it stands; the
        /// core refuses that check without it (nothing from agents.toml runs before the owner has seen it).
        #[serde(default)]
        confirmed: bool,
    },
    /// Appends one validated `[[agent]]` table to `agents.toml`; never approves.
    AcpAgentAdd {
        entry: crate::acp::config::Entry,
    },
    /// A visible shell tab running an approved entry's command with no arguments (the agent's own login).
    AcpAgentLogin {
        name: String,
        project: std::path::PathBuf,
    },
    /// Ticket 358: signs in by a method the agent reports; a terminal method opens a tab in `project`.
    AcpAgentSignIn {
        name: String,
        method: String,
        #[serde(default)]
        project: Option<std::path::PathBuf>,
    },
    /// `callback`: the redirect URL of a sign-in that was finished on another device (Antigravity); never stored.
    AcpAgentSignInState {
        attempt: String,
        #[serde(default)]
        callback: Option<String>,
    },
    AcpAgentSignInCancel {
        attempt: String,
    },
    /// Asks the agent to log out, only when it advertises that.
    AcpAgentSignOut {
        name: String,
    },
    /// The test message of an approved agent (one fixed sentence, confined as the check, 60 s); `cancel` ends a running one.
    AcpAgentTry {
        name: String,
        #[serde(default)]
        cancel: bool,
    },
    // Ticket 276: Agent extensions, the owner window's alone (refused from an agent, a remote machine and a widget).
    /// Skills and hooks, the agents' MCP servers read-only (env names only), and Nunchiro's own servers.
    ExtensionsList,
    /// Adds a server to Nunchiro's own `extensions/mcp.json` (passed per session); never the agent's config.
    ExtensionsMcpAdd {
        name: String,
        command: Vec<String>,
        /// Only sessions of this project folder get it; absent (an older window or CLI too), every project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        /// Only Home sessions get it; project sessions never mount it. Absent: false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        home_only: bool,
    },
    ExtensionsMcpRemove {
        name: String,
    },
    // Ticket 452: an item's files (bounded, links never listed or followed), one file's text, a custom item's file saved,
    // and a new custom skill (off until switched on). `id` is an item's `id` from the list.
    ExtensionsItemFiles {
        id: String,
    },
    ExtensionsItemRead {
        id: String,
        path: String,
    },
    ExtensionsItemSave {
        id: String,
        path: String,
        text: String,
        /// Q9 en-b-J13-4: the text the editor opened. When given, a file that differs on disk now is not written over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    /// A new custom item: one starting skill, or (`hook`, ticket 580) one starting `hooks/hooks.json`.
    ExtensionsSkillNew {
        name: String,
        description: String,
        #[serde(default)]
        hook: bool,
    },
    /// Ticket 991 C11: a custom item's folder moved to `extensions/.removed/<name>-<unix seconds>` (kept, never deleted);
    /// the shipped skill is not removed.
    ExtensionsItemRemove {
        id: String,
    },
    /// v1a-09: reads the lifetime settings, applying `patch` first (persisted before it takes effect).
    QuitSettings {
        #[serde(default)]
        patch: LifetimePatch,
    },
    /// v25f (F7): owner and window only. Asks each source-control CLI its state, or with `login` / `logout` opens that tab.
    GitProviders {
        #[serde(default)]
        login: Option<crate::git_providers::Id>,
        #[serde(default)]
        logout: Option<crate::git_providers::Id>,
    },
    /// v1a-07b: `nunchiro layout ...`, forwarded to a connected window (owner only).
    Layout {
        args: Vec<String>,
    },
    // v1b-19: script widgets, owner only (no session token reaches them).
    /// The folders under `~/.nunchiro/widgets/` with their approval state.
    WidgetList,
    /// Runs one approved script widget for the project of `session` (none = no project), or returns its
    /// cached run when called before its interval.
    WidgetRun {
        name: String,
        #[serde(default)]
        session: Option<String>,
    },
    /// v1b-20: a click on output row `row` of the run `ran_at_ms` the window showed for the placement on
    /// `session`. The core renders the text from its own cached run; nothing here reaches `answer`.
    WidgetAct {
        name: String,
        #[serde(default)]
        session: Option<String>,
        // v1b-22: `row`/`ran_at_ms` are the script widget's row form; a web widget sends `text` and `target` instead
        // (after the user's Send on its header confirm). A request mixing the two forms is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ran_at_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<crate::widgets::web::Target>,
        /// v1b-22 r2: the approval hash of the widget page the confirm was drawn for (web form only).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hash: Option<String>,
        /// v1b-34 r2: the frame id of the page that asked (web form only); it must be framed with act.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
    /// v1b-22: an approved web widget's entry bytes, approval hash, public approved hosts and `context` (owner only;
    /// refused while `web_widgets` is off or the folder is not approved as it is now).
    WidgetPage {
        name: String,
    },
    /// The web widget bridge's `data`: the one page its approved manifest names (`page = "<id>"`), read only. Owner
    /// only, refused as `widget_page` is.
    WidgetPageData {
        name: String,
        /// The approval hash of the page the frame was served for; another hash is refused before any read.
        hash: String,
    },
    /// Plugins (`plugins.rs`): list, on and off, settings, a command run, remove. Owner and window only.
    Plugin {
        action: crate::plugins::Action,
    },
    /// Triggers (`schedule/triggers.rs`): the owner lists, adds, removes and pauses them; the owner or a token of the
    /// `trigger` scope fires one.
    Trigger {
        action: crate::schedule::triggers::Action,
    },
    /// V2.5-20: one `nunchiro browser` verb, run in the calling session's own space (session callers only).
    /// V2.5-15 (ticket 154): the wizard's folder, a new Git repository; owner and window only.
    ProjectCreate {
        name: String,
        /// Ticket 370: `~/` or absolute, no `..`; `~/Projects` when absent.
        parent: Option<String>,
    },
    /// Ticket 370: `git clone` of a typed URL into `parent`; answers at once. Owner and window only.
    ProjectClone {
        url: String,
        parent: String,
    },
    ProjectCloneState {
        job: String,
    },
    ProjectCloneCancel {
        job: String,
    },
    /// V2.5-15: opens a known project, or a file inside one, in the user's editor (`open -t`, or `open -a` the app in
    /// `editor-app`); a path outside every known project is refused. Owner and window only. Ticket 375: also a
    /// session's folder or a managed worktree; the app chosen in Settings (`editor.app`) wins over `editor-app`; `line`
    /// jumps there in an editor with a URL handler (VS Code, Cursor, Zed), else the file opens at its top.
    OpenInEditor {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        /// The Inspector's Finder and Terminal entries: an `open -a` app for this open only, over `editor.app`; a value
        /// that is not a plain app name is refused. Absent: the stored choice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    /// Ticket 375: which known editor apps are in /Applications or ~/Applications (Settings' editor row). Owner only.
    EditorApps,
    /// V2.5-15: a chosen image (PNG, JPEG or SVG, at most 256 KiB, base64) as a known project's icon.
    ProjectIconSet {
        project: PathBuf,
        data_b64: String,
    },
    ProjectIconGet {
        project: PathBuf,
    },
    /// Ticket 1040: the folder state of every known project (Settings > Projects). Owner only.
    ProjectFolders,
    /// Ticket 1040 (Locate): the project at `from`, whose folder moved, is the folder `to` from now on; everything the
    /// core stores under `from` moves with it, all or nothing (`sessions::locate`). Owner only.
    ProjectLocate {
        from: String,
        to: String,
    },
    /// V2.5-11 (needs 136): scheduled runs, owner only (`schedule`).
    ScheduleList,
    ScheduleAdd {
        run: crate::schedule::Run,
        /// Local `HH:MM`, or `YYYY-MM-DD HH:MM` for a once-schedule with a date.
        at: String,
        #[serde(default)]
        daily: bool,
        /// Ticket 991 C3: the schedule this one replaces (Edit), in the same write; `None` adds a new one. Ticket 993:
        /// the edited entry keeps the replaced one's switch (`paused`), and its last run unless that failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: Option<String>,
        /// Ticket 993: the days of the week a daily entry runs on (0 Sunday to 6 Saturday, sorted); empty: every day.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        days: Vec<u8>,
    },
    ScheduleRemove {
        id: String,
    },
    /// Ticket 993: the entry runs once now, also when it is switched off; its next time does not move. Owner only.
    ScheduleRunNow {
        id: String,
    },
    /// Ticket 993: switches an entry off (`paused`) or on again. Owner only.
    SchedulePause {
        id: String,
        paused: bool,
    },
    /// ORCH-2 U4: the command a run of entry `id` must pass first (`nunchiro schedule set <id> --precheck`), run in
    /// the judge's sandbox; empty: none. Owner only.
    SchedulePrecheck {
        id: String,
        command: String,
    },
    /// Alongside routine configuration (owner-only mutations; lead-scoped read-only status).
    Routine {
        action: crate::schedule::routine::Action,
    },
    /// Ticket 993: the lead of a place proposes a schedule for a teammate of its place, by name
    /// (`nunchiro schedule propose`). `when` is `daily HH:MM`, `weekdays HH:MM`, `weekly <day> HH:MM` or
    /// `once YYYY-MM-DD HH:MM`. Nothing is stored: the user gets a card (`queue::OwnerAsk::Schedule`) and only its
    /// yes adds the entry. Refused to every other caller and to a session that does a scheduled run.
    SchedulePropose {
        who: String,
        when: String,
        task: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<crate::team::Level>,
    },
    /// The lead of a project's place proposes a trigger (`nunchiro trigger propose`): what fires it (`cli` or `github`,
    /// never a webhook, whose secret is the user's), the agent and the task, in its place's project. Nothing is stored:
    /// the user gets a card (`queue::OwnerAsk::Trigger`) and only its yes adds the trigger, asking first.
    TriggerPropose {
        name: String,
        on: crate::schedule::triggers::Source,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        github: Option<crate::schedule::triggers::Github>,
        kind: AgentKind,
        task: String,
    },
    /// Proposes a change (or new managed skill) to `<home>/skills/<name>/SKILL.md` (`nunchiro skill propose`).
    /// Validates frontmatter, size, diff size (<= 60 lines), secrets, and total always-loaded frontmatter (< 4000 B).
    /// Writes nothing to the live skill; enqueues an `OwnerAsk::SkillDiff` card for the owner's yes. Reply: `Text`.
    SkillPropose {
        name: String,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
    },
    /// Restores the latest saved backup of `<home>/skills/<name>/SKILL.md` (`nunchiro skill undo`).
    /// Owner-only: refused to sessions, outside tokens, remote forwarding, and paired browsers. Reply: `Text`.
    SkillUndo {
        name: String,
    },
    /// Undoes one reversible Receipt in Digest within its 24-hour window if the target data has not moved.
    /// Owner-only: refused to sessions, outside tokens, remote forwarding, and paired browsers. Reply: `Ack`.
    ReceiptUndo {
        id: String,
    },
    /// A bot's seat offers the user a new bot for work it saw come back (`nunchiro bot offer`): `why` is what it
    /// counted. Nothing is made: the user gets a card (`queue::OwnerAsk::Bot`) and only its yes makes the bot, in the
    /// offering bot's place. Refused to every caller that is no bot's seat.
    BotOffer {
        name: String,
        job: String,
        why: String,
    },
    /// Owner-only direct update of a bot's portrait sidecar (`team/<id>/face.{png,json}`).
    /// Refused to session callers, tokens, and remote browsers. Reply: `BotFace`.
    BotFaceSet {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image_b64: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extra: Option<String>,
    },
    /// Owner-only removal of a bot's portrait sidecar. Refused to sessions, tokens, and browsers. Reply: `BotFace`.
    BotFaceClear {
        id: String,
    },
    /// Owner-only chunked portrait upload (<= 10 MiB). Refused to sessions, tokens, and browsers. Reply: `BotFaceUpload`.
    BotFaceUpload {
        id: String,
        upload: String,
        offset: u64,
        chunk_b64: String,
        last: bool,
        sha256: String,
    },
    /// Reads a verified portrait PNG as base64 (`id` or Mac-only `stage` + `sha16`). Reply: `BotFacePng`.
    BotFaceGet {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage: Option<String>,
        sha16: String,
    },
    /// A bot's seat proposes a custom portrait (local file or closed drawn words) as an owner card (`FaceOffer`).
    /// Nothing is written to `team/<bot>/face.{png,json}` before owner approval. Reply: `Ack`.
    BotFacePropose {
        #[serde(default)]
        bot: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extra: Option<String>,
    },
    /// Lists the shipped declarative starter templates (read-only).
    BotTemplates,
    /// Stages a declarative bot template install card (`item: None`) or applies checked parts on an approved card
    /// (`item: Some(id)`, `confirmed: true`). Mac-only, card-only; sessions may stage cards but never apply them.
    BotTemplateInstall {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<Vec<String>>,
        #[serde(default)]
        confirmed: bool,
        #[serde(default)]
        import: bool,
        #[serde(default)]
        review_all: bool,
    },
    /// Exports a bot's declarative `bot.toml` and `SOUL.md` (and optionally memory, owner-only) into an empty or new folder.
    BotExport {
        bot: String,
        out_dir: PathBuf,
        #[serde(default)]
        with_memory: bool,
    },
    /// Built-in pages (`pages.rs`): the list and one page (with the core's own numbers) for the owner and agents.
    /// A bot's seat reads or changes its own memory (`nunchiro memory`): `operation` is `add` (`text` one fact;
    /// `topic` a topic file; `user` the shared USER.md; `from_user` the user said it), `forget` (`text`: words of the
    /// line) or `read` (`topic`, or the index). Nunchiro adds the date and the source; once the seat read outside
    /// content (mail, web, another MCP server) an add waits as a proposal. Refused to every caller that is no bot's
    /// seat. Reply: `Text`.
    BotMemory {
        operation: String,
        #[serde(default)]
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        topic: Option<String>,
        #[serde(default)]
        user: bool,
        #[serde(default)]
        from_user: bool,
    },
    /// Ticket 993: a lead asks to `pause`, `resume` or `remove` (`change`) a schedule it may read; a card, as above.
    ScheduleChange {
        id: String,
        change: String,
    },
    /// Ticket 990: a lead opens the seat of a teammate of its place, by name (`nunchiro team open <name>`). Only the
    /// place's lead seat may; the seat starts as its worker, with the teammate's own brief as its first prompt.
    TeamOpen {
        name: String,
        /// Ticket 992: the level the lead asks for this task (`--level`); absent asks none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<crate::team::Level>,
    },
    /// Ticket 990 slice g: the job ledger (`ledger.rs`). `operation`: `new` (`text` is the outcome, `accept` its
    /// conditions), `list`, `show`, `attach` (a worktree at `path` to task `id`), `assign` (`session` sits on a task
    /// that uses no worktree), `pass` / `changes` (a review of what the worktrees hold now, `text` its note), `learn`
    /// (a seat's lesson, `text`, for the merge card), `staff` (`text` is a role's name: what to
    /// start for that seat), `way` / `grant` (the owner's choice for the place, `text`), `merge` (the lead asks the user to merge an approved task: a
    /// card), `done`, `drop`, `package-<part>` and `brief` (ticket 1095). The owner and a place's lead make and close tasks; only a seat that does not write, or the owner,
    /// reviews. `project` is read for the owner only; a session's place is its lead's.
    Task {
        operation: String,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        accept: Vec<String>,
        #[serde(default)]
        project: Option<PathBuf>,
        #[serde(default)]
        path: Option<PathBuf>,
        #[serde(default)]
        session: Option<String>,
        /// `learn`: a repo-relative file the lesson is about.
        #[serde(default)]
        cites: Option<String>,
        /// `list`: closed tasks too.
        #[serde(default)]
        all: bool,
        /// Ticket 993 rule 9, `staff`: the level the seat opens at (`--level`); absent asks none, which is standard.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<crate::team::Level>,
        /// Ticket 1003, `promise` and `waiting` (an open loop, `loops.rs`): who it is owed to or awaited from, and its
        /// due date as `YYYY-MM-DD`. `text` is what; `loop-close` names the loop with `id` and says why in `text`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        who: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<String>,
        /// Ticket 1054, `staff`: the effort the seat opens at (`--effort`), one of its agent's efforts; absent keeps
        /// the level's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// Ticket 1095, `package-<part>` (`nunchiro task package`): what the verb carries besides `text`: who said a
        /// quote and when, its images, a link's kind and whether a mockup is approved. `brief` (`seat_up`) needs none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        package: Option<crate::ledger::package::Fill>,
        /// `direction-start` from the window: the judge the user picked on the Direction card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        /// Ticket 1120, `staff`: the account label the seat starts on (`--account`); absent: the place's account,
        /// else the caller's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        /// `new` and `after`: the ids of the tasks of the same place it waits for; `after` with none clears them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        after: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<Box<crate::ledger::ItemParams>>,
    },
    /// Ticket 990 slice i: the user's roles (`roles.rs`). `list`: anyone. `save` (`role`) and `remove` (`name`): the
    /// owner's only. `propose` (`role`, `why`): a place's lead asks the user on a card.
    Role {
        operation: String,
        #[serde(default)]
        role: Option<crate::roles::Role>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        why: Option<String>,
    },
    /// Ticket 990 slice h: accepted notes (`notes.rs`). `list`: the owner reads every note (flagged when its cited file
    /// is gone); a session reads the ones for its place and role. The owner's only: `keep` (lesson `lesson` of task
    /// `task` becomes a note in `scope`, or `text` with no task is the user's own note), `edit` (`id`, `text` and/or
    /// `scope`), `remove` (`id`).
    Note {
        operation: String,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        scope: Option<crate::notes::Scope>,
        #[serde(default)]
        task: Option<String>,
        #[serde(default)]
        lesson: Option<usize>,
    },
    /// Ticket 571: the project's message room. The sender is the calling session (the person outside every session),
    /// stamped by the core; no field names it. `project` is read for the person only; a session's room is its own.
    RoomSend {
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        thread: Option<String>,
        body: String,
        #[serde(default)]
        ask: bool,
        #[serde(default)]
        project: Option<PathBuf>,
    },
    RoomReply {
        message: String,
        body: String,
        #[serde(default)]
        project: Option<PathBuf>,
    },
    RoomCheck {
        #[serde(default)]
        project: Option<PathBuf>,
    },
    RoomThread {
        thread: String,
        #[serde(default)]
        project: Option<PathBuf>,
    },
    /// Ticket 571c: the window's room panel reads the newest `ROOM_READ_MAX` messages of a project's room, read or not,
    /// with no cursor moved. The owner's only: an agent reads its own inbox and threads, never the whole room.
    /// `since` and `log` (the last message number and the log id a reply gave) ask only for what came after; a log that is
    /// no longer that log, or a gap past the read cap, gets the newest messages again with `reset` set.
    RoomRead {
        #[serde(default)]
        project: Option<PathBuf>,
        #[serde(default)]
        since: Option<usize>,
        #[serde(default)]
        log: Option<u64>,
    },
    /// Ticket 593: the person pins (`pinned`) or unpins one message of a project's room; the owner's only, as `RoomRead`.
    RoomPin {
        #[serde(default)]
        project: Option<PathBuf>,
        message: String,
        pinned: bool,
    },
    /// The reply to the caller's own ask, if any; `give_up` with none logs the ask's timeout event.
    RoomAnswer {
        ask: String,
        #[serde(default)]
        give_up: bool,
        #[serde(default)]
        project: Option<PathBuf>,
    },
}
