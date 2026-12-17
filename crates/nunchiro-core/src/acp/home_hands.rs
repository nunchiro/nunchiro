//! An ACP Home seat's `nunchiro hands` line: the same strict rule as the Claude hook and the Codex hook
//! (`home_lock::hands_unasked`). Its safe sub-verbs run unasked because the core asks the owner on its own card; every
//! other ask of a Home seat stays a card. The agent writes the whole request, so it is taken only in the shapes below:
//! a field this file does not know can mean another call than the one it shows.
use super::{is_outward_permission_with, is_truncated};
use serde_json::{Map, Value};
use std::ffi::OsStr;
use std::path::Path;

/// The `allow_once` option of `params` when it is a `session/request_permission` of the Home seat `id` to run exactly
/// one such line. `path` is the PATH the agent was started with. An agent without one gets its shell's own default,
/// which the core does not know, so it asks.
pub(super) fn allow_option<'a>(
    home: &Path,
    id: &str,
    method: &str,
    params: &Value,
    options: &'a [Value],
    path: Option<&OsStr>,
) -> Option<&'a str> {
    if method != "session/request_permission" || is_outward_permission_with(params, true) {
        return None;
    }
    let run = shell_run(params)?;
    let grants = crate::folder_grant::load(home, id);
    let folders = crate::send_command::seat_folders(home, grants.start.as_deref(), &grants.granted);
    let exe = std::env::current_exe().ok()?;
    let unasked = match run {
        Run::Line(line) => crate::home_lock::hands_unasked(line, path, &exe, &folders),
        Run::Args(args) => crate::home_lock::hands_args_unasked(&args, path, &exe, &folders),
    };
    unasked
        .then(|| options.iter().find(|o| o["kind"] == "allow_once"))
        .flatten()
        .and_then(|o| o["optionId"].as_str())
        .filter(|id| !id.is_empty())
}

/// What a shell call runs.
enum Run<'a> {
    Line(&'a str),
    /// `nunchiro` with these arguments.
    Args(Vec<&'a str>),
}

/// The one thing a permission request runs. None for a cut request, a call that is not the agent's shell (another kind,
/// or one that names its tool), and an input that is not one of the two known shapes.
fn shell_run(params: &Value) -> Option<Run<'_>> {
    let call = params["toolCall"].as_object()?;
    let shell = call.get("kind").and_then(Value::as_str) == Some("execute")
        && !call.contains_key("name")
        && !call.contains_key("toolName");
    if !shell || is_truncated(params) || is_truncated(&params["toolCall"]) {
        return None;
    }
    raw_run(call.get("rawInput")?.as_object()?)
}

/// `{"command": line}`, `{"CommandLine": line}` or `{"command": "nunchiro", "args": [..]}`, each with words for a
/// reader beside it and nothing else: a folder, an environment or a key nobody knows here makes it another call.
fn raw_run(raw: &Map<String, Value>) -> Option<Run<'_>> {
    let is_text = |k: &str| raw.get(k).is_none_or(Value::is_string);
    if !is_text("description") || !is_text("toolSummary") {
        return None;
    }
    let mut fields: Vec<(&str, &Value)> = raw
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .filter(|(k, _)| !matches!(*k, "description" | "toolSummary"))
        .collect();
    fields.sort_by_key(|(k, _)| *k);
    match fields[..] {
        [("command" | "CommandLine", line)] => line.as_str().map(Run::Line),
        [("args", args), ("command", program)] if program == "nunchiro" => args
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect::<Option<_>>()
            .map(Run::Args),
        _ => None,
    }
}

#[cfg(test)]
#[path = "home_hands_tests.rs"]
mod tests;
