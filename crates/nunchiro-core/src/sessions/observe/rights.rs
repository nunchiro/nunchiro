//! An edit of a file that holds rights (`nunchiro hook rights`): free in Full access, else one card for the user, or
//! refused. The mode is read here, at the moment of the edit.
use crate::{
    api::{Reply, Response},
    queue::{now_ms, rights::Edit},
    rights_files::find,
    sessions::{Sessions, model_mode::BYPASS, screen::permission_mode},
};
use serde_json::{Value, json};
use std::path::Path;

/// The answer to the hook's own events; `None` for every other event. The end of an edit gives its file back: the hook
/// says that it does not run, the same call was written, or the turn of the agent that made it ended.
pub(super) fn heard(s: &mut Sessions, id: &str, event: &str, payload: &Value) -> Option<Response> {
    let over = Edit::of(id, payload);
    match event {
        "RightsEdit" => return Some(edit(s, id, payload)),
        "RightsDone" => {
            // The very path that the hook asked for: what lies there can be another file by now.
            let file = payload["path"].as_str().unwrap_or_default();
            s.queue.rights_over(&over, Some(Path::new(file)));
            return Some(Ok(Reply::Ack));
        }
        "PostToolUse" => {
            if let Some(file) = s.queue.rights_file(payload) {
                s.queue.rights_over(&over, Some(&file));
            }
        }
        "Stop" | "SubagentStop" => s.queue.rights_over(&over, None),
        _ => {}
    }
    None
}

fn edit(s: &mut Sessions, id: &str, ask: &Value) -> Response {
    let said = |rights: &str, why: Option<&str>| {
        let decision = Some(json!({"rights": rights, "why": why}));
        Ok(Reply::HookDecision { decision })
    };
    let refused = |why| said("refused", Some(why));
    let path = Path::new(ask["path"].as_str().unwrap_or_default());
    let Some(file) = find(&s.home, path) else {
        return refused("the running core keeps no rights in it");
    };
    let mode = ask["permission_mode"].as_str().unwrap_or_default();
    let reads = s.launched_read_only(id)
        || crate::ledger::Ledger::open(&s.home).seats_read_only(&[id.to_string()])?;
    let entry = s.entry(id)?;
    let seen = &entry.observer;
    let footer = permission_mode(&seen.screen.text(), entry.meta.kind).filter(|_| !seen.behind);
    // A yes on the card would lift these two.
    if reads {
        return refused("this session may only read");
    }
    if mode == "plan" || footer.as_deref() == Some("plan") {
        return refused("this session is in plan mode");
    }
    // The Home seat in Full access runs in "accept edits": the record of its start says the rest.
    let full = match (entry.meta.home_lock, entry.meta.home_mode.as_deref()) {
        (false, _) => ("bypassPermissions", BYPASS),
        (true, Some("full-access" | "full-access-shell")) => ("acceptEdits", "accept edits"),
        _ => ("", ""),
    };
    // No change of the mode runs, was pressed a moment ago, or failed on its way.
    let steady = entry.walk.is_none()
        && entry.skip_hold.is_none()
        && entry.switch.is_none()
        && seen.mode_key.is_none();
    if steady && footer.is_some_and(|shown| (mode, &*shown) == full) {
        return said("free", None);
    }
    if let Some(why) = ask["refused"].as_str() {
        return refused(why);
    }
    match s
        .queue
        .keep_rights(file, Edit::of(id, ask), now_ms(), ask["result"].as_str())
    {
        true => said("card", None),
        false => refused("another change of this file waits"),
    }
}
