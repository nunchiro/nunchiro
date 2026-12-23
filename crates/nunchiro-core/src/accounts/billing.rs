//! Whether a pool spends the owner's plan or bills per use. `Plan` is only ever the core's own finding: the agent's
//! own status command reports a subscription sign-in, the owner did not mark the pool as costing money, and nothing
//! in the seat's environment or the agent's config sends its calls to an API bill. There is no setting that says
//! "plan". Everything else is `Metered`, or `Unknown`, which every reader treats as `Metered`.
//!
//! Only reads. The agents' sign-in files are never opened: the sign-in method comes from the status command.
use super::{Agent, SignedIn, agent_name};
use nunchiro_vocab::{Billing, PoolId};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// `settings.json` `features`: the pools `Auto` may use. Absent: the owner's default account of each signed-in
/// harness, where that pool is a verified plan (`auto_pools`).
pub const AUTO_KEY: &str = "accounts.auto";
/// `settings.json` `features`: the pools the owner says cost money. Always honoured.
pub const METERED_KEY: &str = "accounts.metered";
/// The most pools either list holds.
pub const POOLS_MAX: usize = 64;
const CONFIG_MAX: u64 = 1 << 20;

/// Variables that make Claude Code bill an API account, or send its calls elsewhere, whatever the sign-in says.
pub const CLAUDE_BILLING_ENV: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
];
/// The same for Codex.
pub const CODEX_BILLING_ENV: [&str; 2] = ["OPENAI_API_KEY", "OPENAI_BASE_URL"];

pub fn billing_env(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &CLAUDE_BILLING_ENV,
        Agent::Codex => &CODEX_BILLING_ENV,
    }
}

/// How the agent's own status command says the account signed in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SignIn {
    /// The vendor's account sign-in on a subscription.
    Subscription,
    /// An API key, a token, or another provider: billed per use.
    ApiKey,
    #[default]
    Unknown,
}

/// The sign-in method in a status command's output (`claude auth status --json` on stdout, `codex login status` on
/// stderr). Claude: a subscription only when it names the vendor's own sign-in, the vendor's own API and a plan
/// word. Codex: its "Logged in using ChatGPT" line.
pub fn sign_in(agent: Agent, stdout: &[u8], stderr: &[u8]) -> SignIn {
    match agent {
        Agent::Claude => {
            let Ok(status) = serde_json::from_slice::<Value>(stdout) else {
                return SignIn::Unknown;
            };
            if status.get("loggedIn").and_then(Value::as_bool) != Some(true) {
                return SignIn::Unknown;
            }
            let word = |key: &str| status.get(key).and_then(Value::as_str);
            match (word("authMethod"), word("apiProvider")) {
                (Some("claude.ai"), Some("firstParty"))
                    if super::parse_plan(agent, stdout).is_some() =>
                {
                    SignIn::Subscription
                }
                (Some("claude.ai"), Some("firstParty")) | (None, _) | (_, None) => SignIn::Unknown,
                _ => SignIn::ApiKey,
            }
        }
        Agent::Codex => {
            let text = String::from_utf8_lossy(stderr);
            let line = text.lines().next().unwrap_or("").trim();
            if line == "Logged in using ChatGPT" {
                SignIn::Subscription
            } else if line.starts_with("Logged in using an API key") {
                SignIn::ApiKey
            } else {
                SignIn::Unknown
            }
        }
    }
}

/// The last sign-in method each account's status command reported, by (agent, account id). In memory only.
static METHODS: Mutex<BTreeMap<(&'static str, String), SignIn>> = Mutex::new(BTreeMap::new());
const METHODS_MAX: usize = 128;

/// Keeps what a status probe of `(agent, id)` said. An account that is not signed in has no method.
pub(crate) fn record(agent: Agent, id: String, state: SignedIn, method: SignIn) {
    let Ok(mut map) = METHODS.lock() else {
        return;
    };
    let key = (agent_name(agent), id);
    match state {
        SignedIn::Yes => {
            if map.len() >= METHODS_MAX && !map.contains_key(&key) {
                map.clear();
            }
            map.insert(key, method);
        }
        SignedIn::No => {
            map.remove(&key);
        }
        SignedIn::Unknown => {}
    }
}

/// The last sign-in method seen for `(agent, id)`; `Unknown` when no probe answered yet.
pub(crate) fn sign_in_of(agent: Agent, id: &str) -> SignIn {
    METHODS
        .lock()
        .ok()
        .and_then(|m| m.get(&(agent_name(agent), id.to_string())).copied())
        .unwrap_or_default()
}

/// Forgets the sign-in method kept for `(agent, id)`. The account signed in again, signed out or was removed: the
/// next sign-in may be another account, so the old answer proves nothing until a new probe answers.
pub(crate) fn clear(agent: Agent, id: &str) {
    if let Ok(mut map) = METHODS.lock() {
        map.remove(&(agent_name(agent), id.to_string()));
    }
}

/// What decides one pool's billing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub sign_in: SignIn,
    /// The owner listed the pool in `accounts.metered`.
    pub declared_metered: bool,
    /// The names of the API-billing overrides found in the seat's environment and the agent's config. Names only,
    /// never a value.
    pub overrides: Vec<String>,
    /// A config layer is there and could not be read: it may hold an override.
    pub unread: bool,
}

/// The pool's billing. `Plan` needs every proof; one sign of per-use billing is `Metered`; anything not proved is
/// `Unknown`.
pub fn verify(facts: &Facts) -> Billing {
    if facts.declared_metered || facts.sign_in == SignIn::ApiKey || !facts.overrides.is_empty() {
        return Billing::Metered;
    }
    if facts.sign_in == SignIn::Subscription && !facts.unread {
        Billing::Plan
    } else {
        Billing::Unknown
    }
}

/// Whether a plan account keeps running past its limit at pay-as-you-go rates. `Unknown` is never "no". A router
/// does not use this to continue: an exhausted pool is blocked whatever the account allows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Overage {
    On,
    Off,
    #[default]
    Unknown,
}

/// Claude's usage answer (`api/oauth/usage`): `extra_usage.is_enabled`. A read that is off or has no such field
/// says nothing.
pub fn claude_overage(usage: &Value) -> Overage {
    match usage["extra_usage"]["is_enabled"].as_bool() {
        Some(true) => Overage::On,
        Some(false) => Overage::Off,
        None => Overage::Unknown,
    }
}

/// A Codex rate-limit record's `credits`: credits that can pay, or no limit at all, let the account run past its
/// plan limit. Codex has no field that says "overage on", so this is read as "can continue"; a record without the
/// fields says nothing.
pub fn codex_overage(rate_limits: &Value) -> Overage {
    let credits = &rate_limits["credits"];
    let flag = |snake: &str, camel: &str| credits[snake].as_bool().or(credits[camel].as_bool());
    match (
        flag("has_credits", "hasCredits"),
        flag("unlimited", "unlimited"),
    ) {
        (Some(true), _) | (_, Some(true)) => Overage::On,
        (Some(false), Some(false)) => Overage::Off,
        _ => Overage::Unknown,
    }
}

/// A variable that is set, to something other than an "off" word.
fn set(value: Option<&str>) -> bool {
    value.is_some_and(|v| !matches!(v.trim(), "" | "0" | "false"))
}

/// The billing variables of `agent` that `env` holds. `env` answers for the seat's effective environment.
pub fn env_overrides(agent: Agent, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    billing_env(agent)
        .iter()
        .filter(|name| set(env(name).as_deref()))
        .map(|name| name.to_string())
        .collect()
}

/// What a seat started now would inherit: the core's own environment and the login shell's.
pub(crate) fn effective_env(name: &str) -> Option<String> {
    let held = || {
        crate::user_env::held()
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.to_string_lossy().into_owned())
    };
    std::env::var(name).ok().or_else(held)
}

/// Claude settings (one layer, parsed): an `apiKeyHelper`, or a billing variable in its `env` block.
pub fn claude_settings_overrides(settings: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if settings.get("apiKeyHelper").is_some_and(|v| !v.is_null()) {
        out.push("apiKeyHelper".to_string());
    }
    for name in CLAUDE_BILLING_ENV {
        let value = settings.get("env").and_then(|env| env.get(name));
        let on = match value {
            Some(Value::String(s)) => set(Some(s)),
            Some(Value::Null) | None => false,
            Some(_) => true,
        };
        if on {
            out.push(format!("env.{name}"));
        }
    }
    out
}

/// Codex `config.toml` (parsed): another model provider, at the top or in the picked profile, or the API-key
/// sign-in preference.
pub fn codex_config_overrides(config: &toml::Value) -> Vec<String> {
    let mut out = Vec::new();
    let other = |v: Option<&toml::Value>| v.is_some_and(|p| p.as_str() != Some("openai"));
    if other(config.get("model_provider")) {
        out.push("model_provider".to_string());
    }
    if let Some(profile) = config.get("profile").and_then(toml::Value::as_str) {
        let picked = config.get("profiles").and_then(|all| all.get(profile));
        if other(picked.and_then(|p| p.get("model_provider"))) {
            out.push("profile.model_provider".to_string());
        }
    }
    if config
        .get("preferred_auth_method")
        .and_then(toml::Value::as_str)
        == Some("apikey")
    {
        out.push("preferred_auth_method".to_string());
    }
    out
}

/// One config layer: `Ok(None)` when nothing is at `file`, `Err` when something is there that cannot be read. A
/// link is followed, as the agent follows it.
fn layer(file: &Path) -> Result<Option<Vec<u8>>, ()> {
    match std::fs::symlink_metadata(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(_) => {}
    }
    let meta = std::fs::metadata(file).map_err(drop)?;
    if !meta.is_file() || meta.len() > CONFIG_MAX {
        return Err(());
    }
    let handle = crate::store::open_regular_following(file).map_err(drop)?;
    crate::store::read_capped(handle, CONFIG_MAX)
        .map(Some)
        .map_err(drop)
}

/// The overrides in the agent's own config files under `config` (its config folder) and, for Claude, the seat's
/// folder `cwd`. The second value is true when a layer is there and could not be read or parsed, and when the
/// agent's config folder is not known: its config may hold an override.
pub fn config_overrides(
    agent: Agent,
    config: Option<&Path>,
    cwd: Option<&Path>,
) -> (Vec<String>, bool) {
    let files: Vec<PathBuf> = match agent {
        Agent::Claude => config
            .map(|c| c.join("settings.json"))
            .into_iter()
            .chain(cwd.map(|c| c.join(".claude/settings.json")))
            .chain(cwd.map(|c| c.join(".claude/settings.local.json")))
            .collect(),
        Agent::Codex => config.map(|c| c.join("config.toml")).into_iter().collect(),
    };
    let (mut found, mut unread) = (Vec::new(), config.is_none());
    for file in files {
        let bytes = match layer(&file) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(()) => {
                unread = true;
                continue;
            }
        };
        let parsed = match agent {
            Agent::Claude => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .map(|v| claude_settings_overrides(&v)),
            Agent::Codex => std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| toml::from_str::<toml::Value>(text).ok())
                .map(|v| codex_config_overrides(&v)),
        };
        match parsed {
            Some(names) => found.extend(names),
            None => unread = true,
        }
    }
    found.sort();
    found.dedup();
    (found, unread)
}

/// The pool id of `agent`'s account `id`: `claude:own`, `codex:<id>`.
pub fn pool_id(agent: Agent, id: &str) -> PoolId {
    PoolId(format!("{}:{id}", agent_name(agent)))
}

/// A pool id as the settings store it: `claude:<id>`, `codex:<id>`, `acp:<name>` or `openrouter`.
pub fn valid_pool(id: &str) -> bool {
    match id.split_once(':') {
        None => id == "openrouter",
        Some(("claude" | "codex", account)) => crate::store::valid_id(account),
        Some(("acp", name)) => crate::approval::valid_name(name),
        Some(_) => false,
    }
}

/// Settings save check for `accounts.auto` and `accounts.metered`: null, or a list of pool ids, each once.
pub(crate) fn check_pools(key: &str, value: &Value) -> Result<(), String> {
    if value.is_null() {
        return Ok(());
    }
    if key == AUTO_KEY && value.as_array().is_some_and(|l| l.len() > POOLS_MAX) {
        return Err(format!("Auto can use at most {POOLS_MAX} accounts."));
    }
    let listed = value
        .as_array()
        .filter(|list| list.len() <= POOLS_MAX)
        .map(|list| list.iter().map(Value::as_str).collect::<Option<Vec<_>>>());
    match listed {
        Some(Some(ids))
            if ids.iter().all(|id| valid_pool(id))
                && ids.iter().collect::<std::collections::BTreeSet<_>>().len() == ids.len() =>
        {
            Ok(())
        }
        _ => Err(format!(
            "{key}: expected a list of at most {POOLS_MAX} account pools, each once, like claude:own"
        )),
    }
}

/// The pools a stored list names; none when the key is absent or not a list of pool ids.
pub fn listed(features: &BTreeMap<String, Value>, key: &str) -> Option<Vec<PoolId>> {
    let value = features.get(key).filter(|v| !v.is_null())?;
    check_pools(key, value).ok()?;
    Some(
        value
            .as_array()?
            .iter()
            .filter_map(|v| Some(PoolId(v.as_str()?.to_string())))
            .collect(),
    )
}

/// What the owner stored as `accounts.auto`. A value that cannot be read is no "not set": it starts nothing, neither a
/// plan nor paid use (`facts::overflow`), until the owner chooses again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoList {
    Unset,
    Pools(Vec<PoolId>),
    Unreadable,
}

pub fn auto_list(features: &BTreeMap<String, Value>) -> AutoList {
    match listed(features, AUTO_KEY) {
        Some(pools) => AutoList::Pools(pools),
        None if unreadable(features.get(AUTO_KEY)) => AutoList::Unreadable,
        None => AutoList::Unset,
    }
}

/// A stored `accounts.auto` that is there and is no list of accounts.
pub(crate) fn unreadable(auto: Option<&Value>) -> bool {
    auto.is_some_and(|v| check_pools(AUTO_KEY, v).is_err())
}

/// The pool new sessions of `agent` use: the owner's picked account (`accounts.default.<agent>`), else "Your own".
pub fn default_pool(features: &BTreeMap<String, Value>, agent: Agent) -> PoolId {
    let key = format!("accounts.default.{}", agent_name(agent));
    let id = features
        .get(&key)
        .and_then(Value::as_str)
        .filter(|id| crate::store::valid_id(id))
        .unwrap_or(super::OWN);
    pool_id(agent, id)
}

/// The pools `Auto` may use. A stored `accounts.auto` list is taken as it is. Absent: the default pool of each
/// harness, and only where `plan_and_signed_in` says that pool is signed in on a verified plan. So with nothing set,
/// `Auto` runs where the owner's own sessions already run, and never on a pool that bills per use. Unreadable: none.
pub fn auto_pools(
    features: &BTreeMap<String, Value>,
    plan_and_signed_in: &dyn Fn(&PoolId) -> bool,
) -> Vec<PoolId> {
    match auto_list(features) {
        AutoList::Pools(pools) => pools,
        AutoList::Unreadable => vec![],
        AutoList::Unset => [Agent::Claude, Agent::Codex]
            .into_iter()
            .map(|agent| default_pool(features, agent))
            .filter(|pool| plan_and_signed_in(pool))
            .collect(),
    }
}

/// The billing of `agent`'s account `id` on this Mac, from the last status probe, the owner's metered list, the
/// environment a seat would inherit and the agent's own config. `cwd`: the seat's folder, when one is known.
pub fn of(
    features: &BTreeMap<String, Value>,
    agent: Agent,
    id: &str,
    config: Option<&Path>,
    cwd: Option<&Path>,
) -> Billing {
    let pool = pool_id(agent, id);
    let mut overrides = env_overrides(agent, &effective_env);
    let (in_config, unread) = config_overrides(agent, config, cwd);
    overrides.extend(in_config);
    let metered = listed(features, METERED_KEY);
    // The owner's list is there and is not a list of pools: it may have named this pool.
    let unlisted = metered.is_none() && features.get(METERED_KEY).is_some_and(|v| !v.is_null());
    verify(&Facts {
        sign_in: sign_in_of(agent, id),
        declared_metered: metered.is_some_and(|l| l.contains(&pool)),
        overrides,
        unread: unread || unlisted,
    })
}

#[cfg(test)]
#[path = "billing_tests.rs"]
mod tests;
