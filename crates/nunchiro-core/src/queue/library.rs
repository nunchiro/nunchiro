//! Structured diffs are derived from the settings the owner would edit.
use super::OwnerAsk;
use nunchiro_wire::staffing::{ConfigProposal, Style};
use serde_json::{Value, json};
use std::path::Path;
pub(crate) fn etag(file: &Value) -> String {
    crate::library::scan::sha256_hex(file.to_string().as_bytes())
}
pub(crate) fn propose(file: &Value, proposal: ConfigProposal) -> Result<OwnerAsk, String> {
    let ConfigProposal::Style { value: after, why } = proposal;
    if why.trim().is_empty() || why.chars().count() > 160 || why.chars().any(char::is_control) {
        return Err("config_reason_invalid".into());
    }

    let before =
        serde_json::from_value(file["features"]["team.style"].clone()).unwrap_or(Style::Balanced);
    Ok(OwnerAsk::ConfigChange {
        before,
        after,
        why,
        expected: etag(file),
    })
}

pub(crate) fn forget_pace(home: &Path) -> Result<Value, String> {
    crate::usage::history::forget(home)?;
    Ok(json!({ "forgotten": true }))
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
