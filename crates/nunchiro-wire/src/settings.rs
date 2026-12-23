//! Lifetime, orchestration, and feature-flag settings wire types.
use nunchiro_vocab::Lifetime;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Feature ids with a core reader; `nunchiro diagnose` keeps `features` entries under these keys.
pub const KNOWN_FEATURES: &[&str] = &[
    "git.branch_prefix",            // v25f: read at worktree create
    "git.auto_pull",                // ticket 335: read by auto_pull.rs
    "git.auto_enqueue_guard", // git_prefs.rs (SET-PARITY-01: stored, no reader yet; default on)
    "git.stale_worktree_retention", // git_prefs.rs (SET-PARITY-01: days 3, 7 or 14, stored, no reader yet; default 7)
    "usage.codex_resets",           // Needs 225 (codex_reset.rs)
    "usage.codex_reset_weekly_only",
    "usage.codex_reset_keep_last",
    "usage.codex_reset_expiring",
    "usage.claude_quota", // OD28-01h (claude_quota.rs; default false)
    "env.inherit_shell",  // ticket 260: user_env.rs (names only, never values)
    "env.names",
    "env.strip_secrets", // ticket 1008: sessions/seat_env.rs (names only)
    "env.keep_secrets",
    "orch.kernel", // ORCH-2 O2-10: "live" (default: liveness + policy), "shadow" (rollback: advance.rs + shadow log), "off" (disables watch & policy pass)
    "orch.seatbelt", // ORCH-2 O2-08: sandbox/readonly.rs ("on" wraps read-only seats in macOS Seatbelt; default "off")
    "orch.close_guard", // ORCH-2 O2-08: ledger/close.rs ("enforce" refuses agent close with open work; default "warn")
    "orch.items", // ORCH-2 O2-07: observed items + Source::Item board cards ("off" restores pre-O2-07; default "on")
    "life.reach", // caps/reach.rs ("on" derives and enforces seat Reach; default "off")
    "permissions.allow_full_access", // caps/canonical.rs (synced Allow Full access master unlock; default true)
    "skills.night", // team/skills.rs: opt-in night skill drafting from clean lessons only (default false)
    "providers.auto_update_idle", // agent_update.rs: opt-in idle auto-update for supported tools (default false)
    "team.pace_learn", // staffing/facts.rs: adaptive 28-bucket usage-pattern pace learner (default true)
];

/// V2.5-31 (needs 145): the orchestration skill's switch, stored by the core under `orchestration` in settings.json and
/// written only through the owner's `QuitSettings`. Owner F5 (2026-11-08): no agent limits; each agent follows its own settings.
// Unknown keys stay allowed: a settings.json from before F5 still holds level, max_workers, max_depth, merge, auto_close_finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct OrchestrationSettings {
    pub enabled: bool,
}

impl Default for OrchestrationSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct OrchestrationPatch {
    pub enabled: Option<bool>,
    /// Creates the (empty) override folder so the window can open it; an empty folder changes nothing, the built-in files still serve.
    pub create_override: Option<bool>,
}

// v1a-09: the settings the window edits; absent fields stay as they are.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct LifetimePatch {
    pub lifetime: Option<Lifetime>,
    pub start_at_login: Option<bool>,
    pub disable_hook_injection: Option<bool>,
    // v1a-74 (needs 79)
    pub keep_history: Option<bool>,
    pub mask_history: Option<bool>,
    // V2-8a: auto-clean merged worktrees (off by default)
    pub auto_clean_worktrees: Option<bool>,
    // V2-CF5 (needs 124): hold off idle system sleep while any session works (off by default)
    pub keep_awake: Option<bool>,
    // Ticket 872: the Settings switch for script widgets (off by default; V1B-21 reviewed the sandbox).
    pub script_widgets: Option<bool>,
    // V2.5-31
    pub orchestration: Option<OrchestrationPatch>,
    // Ticket 211: the owner names a folder Usage may read through a link in their own default folder; the core stores
    // its canonical path in `usage_link_roots` (settings.json). Only adds; the owner removes by editing the file.
    pub usage_allow_link: Option<PathBuf>,
    // v25f (F7): the folder new worktrees go in, absolute or relative to the project; "" is the default (ticket 1061:
    // `../.worktrees`, beside the repository). A relative path that leaves the project's folder or its parent is refused.
    pub worktrees_dir: Option<String>,
    // Ticket 250: an absorb feature's own core value by dotted key (`^[a-z0-9]+(\.[a-z0-9_]+)+$`, at most 4096 bytes
    // serialised); a `null` value removes the key. A bad key, size, or a patch that grows the map past 256 keys
    // (V2.5-77) refuses the whole patch.
    pub features: Option<BTreeMap<String, serde_json::Value>>,
    // Ticket 456: the custom extension ids the owner turned on after reading what they run (the window's dialog, the
    // CLI's question). A `features["extensions.enabled"]` change that adds an id not named here is refused.
    pub extensions_confirmed: Option<Vec<String>>,
    /// For each feature key this save depends on, written or only read: its `feature_tags` entry in the reply that the
    /// writer built on, or `null` when the key was not there. One difference refuses the whole patch (`setting_changed`).
    /// Sent only to a core whose last reply had `feature_tags`: an older core refuses a field it does not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<BTreeMap<String, Option<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LifetimeSettings {
    pub lifetime: Lifetime,
    pub start_at_login: bool,
    pub disable_hook_injection: bool,
    pub keep_history: bool,
    pub mask_history: bool,
    #[serde(default)]
    pub auto_clean_worktrees: bool,
    // V2-CF5: off unless the owner turned it on.
    #[serde(default)]
    pub keep_awake: bool,
    // Ticket 872
    #[serde(default)]
    pub script_widgets: bool,
    // V2.5-31
    #[serde(default)]
    pub orchestration: OrchestrationSettings,
    /// The folder whose files replace the built-in orchestration skill's.
    #[serde(default)]
    pub orchestration_override: PathBuf,
    // Ticket 250: `settings.json` `features`; absent reads as empty.
    #[serde(default)]
    pub features: BTreeMap<String, serde_json::Value>,
    /// One tag for each `features` key, for `LifetimePatch.expected`. Absent from a core that does not compare, and when
    /// the keys and tags together pass 64 KB; it is never a part of the keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature_tags: Option<BTreeMap<String, String>>,
    // v25f: as stored; `None` is the default folder.
    #[serde(default)]
    pub worktrees_dir: Option<PathBuf>,
    // Ticket 260: why the login shell's environment was not read (Settings shows it); `None` when read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_env_error: Option<String>,
    // Ticket 1008: the secret-looking variable names the core and the login shell hold (never values).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_env_names: Vec<String>,
}
