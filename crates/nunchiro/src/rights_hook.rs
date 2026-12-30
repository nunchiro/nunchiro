//! `nunchiro hook rights`: Claude runs it before each of its edit tools. An edit of a file that holds rights asks the
//! core first: free in Full access, else the user's yes on a card for this one edit. Any other file ends it at once.
use crate::hook::{PAYLOAD_MAX, began_ms, exchange};
use nunchiro_core::{
    home_lock::hook_output,
    queue::{self, journal::Event},
    rights_files::{TOKENS, change, find, place},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};

/// The way that each refusal names, always in the same words.
const WAY: &str =
    "Change it in Settings in the window, in a terminal, or in a session in Full access.";

pub fn run(home: &Path) -> ! {
    if let Some(answer) = answer(home, Instant::now()) {
        println!("{answer}");
    }
    std::process::exit(0);
}

/// `None`: Claude decides as if this hook was not there.
fn answer(home: &Path, started: Instant) -> Option<Value> {
    let deny = |why: &str| Some(hook_output("deny", why));
    let refuse = |why: &str| {
        deny(&format!(
            "This file holds rights in Nunchiro. The edit did not run: {why}. {WAY}"
        ))
    };
    let call = read_call().unwrap_or_default();
    let both = ["file_path", "notebook_path"];
    if both.iter().all(|key| !call["tool_input"][key].is_null()) {
        return deny("The edit did not run: this tool call names two files");
    }
    let Some((name, at)) = place(&call) else {
        return deny("Nunchiro could not read this tool call, so it is refused");
    };
    let file = find(home, &at)?;
    let before = content(&file);
    let change = shown(&call, Path::new(name), &file, before.as_ref());
    // The core keeps the file for this one call.
    let mut own =
        json!({"path": file, "tool_use_id": call["tool_use_id"], "agent_id": call["agent_id"]});
    let ask = |event: &str, payload: Value, hold: Duration| {
        let id = env::var("NUNCHIRO_SESSION").map_err(|e| e.to_string());
        let event = id.and_then(|id| Event::new(id, event.into(), payload));
        let said = event.and_then(|e| exchange(home, &e, began_ms(started), hold, &mut || {}));
        let said = said.inspect_err(|e| eprintln!("nunchiro hook: {e}"));
        said.map(Option::unwrap_or_default)
    };
    let done = own.clone();
    own["permission_mode"] = call["permission_mode"].clone();
    own["refused"] = json!(change.as_ref().err());
    // Only the digest crosses to the core; unchanged private file content never enters the hook event.
    own["result"] = json!(change.as_ref().ok().map(|(_, _, result)| result));
    let said = ask("RightsEdit", own, Duration::ZERO).unwrap_or_default();
    match said["rights"].as_str() {
        Some("free") => return None,
        Some("card") => {}
        Some("refused") => return refuse(said["why"].as_str().unwrap_or("Nunchiro refused it")),
        _ => return refuse("Nunchiro did not answer"),
    }
    let (old, new, _) = match change {
        Ok(lines) => lines,
        Err(why) => return refuse(&why),
    };
    let mut card = call.clone();
    card["tool_name"] = "Edit".into();
    card["tool_input"] = json!({"file_path": file, "old_string": old, "new_string": new});
    card["nunchiro_hold"] = true.into();
    let hold = Duration::from_millis(queue::HOLD_MS).saturating_sub(started.elapsed());
    let said = ask("PermissionRequest", card, hold);
    let decision = said.map(|said| said["hookSpecificOutput"]["decision"].clone());
    let answer = match &decision {
        Err(_) => refuse("no card could be shown, or its answer did not arrive"),
        Ok(decision) => match decision["behavior"].as_str() {
            // The yes was for the file as the card showed it.
            Some("allow")
                if find(home, &file).as_ref() == Some(&file) && content(&file) == before =>
            {
                return Some(hook_output("allow", "the user allowed this edit"));
            }
            Some("allow") => deny(
                "The edit did not run: the file changed after the question. Read it and ask again.",
            ),
            Some("deny") => deny(decision["message"].as_str().unwrap_or(queue::DENY_PLAIN)),
            _ => refuse("the user gave no yes"),
        },
    };
    let _ = ask("RightsDone", done, Duration::ZERO);
    answer
}

fn read_call() -> Option<Value> {
    let mut payload = vec![];
    let read = std::io::stdin()
        .take(PAYLOAD_MAX + 1)
        .read_to_end(&mut payload);
    read.ok().filter(|n| *n as u64 <= PAYLOAD_MAX)?;
    serde_json::from_slice(&payload).ok()
}
type Content = (u64, u64, Vec<u8>);
/// The file itself and what stands in it.
fn content(file: &Path) -> Option<Content> {
    let mut open = fs::File::open(file).ok()?;
    let meta = open.metadata().ok()?;
    let mut bytes = vec![];
    open.read_to_end(&mut bytes).ok()?;
    Some((meta.dev(), meta.ino(), bytes))
}
/// The changed values, old and new, or why no card can show this edit. No reason names a word of the file.
fn shown(
    call: &Value,
    name: &Path,
    file: &Path,
    content: Option<&Content>,
) -> Result<(String, String, String), String> {
    if file.ends_with(TOKENS) {
        return Err("a card never shows this file".into());
    }
    let Some((_, _, bytes)) = content else {
        return Err("the file is not there yet, or cannot be read".into());
    };
    if name != file {
        return Err(format!(
            "the path leads to {}, so use that path",
            file.display()
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "the file is no plain text")?;
    let tool = call["tool_name"].as_str().unwrap_or_default();
    Ok(change::shown(tool, &call["tool_input"], text)?)
}
