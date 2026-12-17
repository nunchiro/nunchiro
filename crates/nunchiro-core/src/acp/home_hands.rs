//! An ACP Home seat's `nunchiro hands` line: the same strict rule as the Claude hook and the Codex hook
//! (`home_lock::hands_unasked`). Its safe sub-verbs run unasked because the core asks the owner on its own card; every
//! other ask of a Home seat stays a card.
use super::{extract_raw_commands, is_truncated};
use serde_json::Value;
use std::path::Path;

/// The `allow_once` option of `params`, a `session/request_permission` of the Home seat `id`, when it asks to run
/// exactly one such line.
pub(super) fn allow_option<'a>(
    home: &Path,
    id: &str,
    params: &Value,
    options: &'a [Value],
) -> Option<&'a str> {
    allow_option_on(
        home,
        id,
        params,
        options,
        std::env::var_os("PATH").as_deref(),
    )
}

fn allow_option_on<'a>(
    home: &Path,
    id: &str,
    params: &Value,
    options: &'a [Value],
    path: Option<&std::ffi::OsStr>,
) -> Option<&'a str> {
    let command = only_command(params)?;
    let grants = crate::folder_grant::load(home, id);
    let folders = crate::send_command::seat_folders(home, grants.start.as_deref(), &grants.granted);
    let exe = std::env::current_exe().ok()?;
    crate::home_lock::hands_unasked(&command, path, &exe, &folders)
        .then(|| options.iter().find(|o| o["kind"] == "allow_once"))
        .flatten()
        .and_then(|o| o["optionId"].as_str())
        .filter(|id| !id.is_empty())
}

/// The one command a permission request runs. None for a cut request, an unknown shape, a second command, or an
/// environment of its own (a PATH that names another `nunchiro`).
fn only_command(params: &Value) -> Option<String> {
    let call = &params["toolCall"];
    let (mut commands, bad_shape) = extract_raw_commands(&call["rawInput"]);
    let whole = !is_truncated(params) && !is_truncated(call) && !names_env(&call["rawInput"]);
    (whole && !bad_shape && commands.len() == 1)
        .then(|| commands.pop())
        .flatten()
}

/// A tool call that sets an environment, at any depth.
fn names_env(raw: &Value) -> bool {
    match raw {
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| k.to_ascii_lowercase().contains("env") || names_env(v)),
        Value::Array(items) => items.iter().any(names_env),
        _ => false,
    }
}

#[cfg(test)]
#[path = "home_hands_tests.rs"]
mod tests;
