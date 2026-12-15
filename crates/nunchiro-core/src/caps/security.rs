//! SET-PARITY-01: the four security settings `nunchiro diagnose` reports. Each value is judged by the check the settings
//! save itself runs, so a mode added there is known here too.
use serde_json::Value;

pub const SECURITY_FLAGS: [&str; 4] = [
    super::REACH_KEY,
    crate::browser::AGENT_DEFAULT_KEY,
    crate::home_lock::MODE_KEY,
    crate::agent_permission::FEATURE_KEY,
];

/// Whether `value` is one the settings save would take for the security setting `key`; false for any other key.
/// `full-access` counts as known whether or not Allow Full access is off: this judges the shape, not the lock.
pub fn security_value_known(key: &str, value: &Value) -> bool {
    match key {
        k if k == super::REACH_KEY => super::check_reach_flag(value).is_ok(),
        k if k == crate::browser::AGENT_DEFAULT_KEY => {
            crate::browser::check_agent_default(value).is_ok()
        }
        k if k == crate::home_lock::MODE_KEY => crate::home_lock::check(value).is_ok(),
        k if k == crate::agent_permission::FEATURE_KEY => {
            crate::agent_permission::check_feature_value(value, true).is_ok()
        }
        _ => false,
    }
}
