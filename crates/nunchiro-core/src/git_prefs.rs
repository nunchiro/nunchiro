//! SET-PARITY-01: the two `S5` values (mobile-and-approvals spec 3.3), kept in `settings.json` `features`. Nothing acts
//! on them yet: this core neither enqueues a pull request nor removes a stale worktree, so Settings shows no control for
//! them; a file that holds them still loads and keeps them. Whoever builds either reads these keys and treats a missing key as guard on, 7 days.
use serde_json::Value;

const GUARD_KEY: &str = "git.auto_enqueue_guard";
const STALE_KEY: &str = "git.stale_worktree_retention";
/// The days a stale worktree may be kept.
const STALE_DAYS: [u64; 3] = [3, 7, 14];

/// Settings save check for both keys (`null` clears one); any other key passes. A malformed value is refused, so a later
/// reader never has to guess what a string or a huge number meant.
pub(crate) fn check(key: &str, value: &Value) -> Result<(), String> {
    match (key, value) {
        (GUARD_KEY | STALE_KEY, Value::Null) => Ok(()),
        (GUARD_KEY, v) if !v.is_boolean() => Err(format!("{GUARD_KEY}: expected true or false")),
        (STALE_KEY, v) if !v.as_u64().is_some_and(|d| STALE_DAYS.contains(&d)) => {
            Err(format!("{STALE_KEY}: expected 3, 7 or 14"))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
