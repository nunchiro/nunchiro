//! The daily copy of this home's task database to one other Mac of the user. Off until the user names that Mac. The copy
//! is exact and goes only over the SSH link of a linked Mac.
use super::receive::CopyStep;
use crate::{
    api::{MachineReq, Reply, Request, Response},
    machines, store,
};
use nunchiro_store::{Store, Told};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    io::{Read, Seek},
    path::{Path, PathBuf},
};

/// The alias of the Mac that gets the copies. Null or missing: no copy leaves this Mac.
pub(crate) const TO_KEY: &str = "backup.to";
/// What was sent last, or why not. Its name begins as the other files of the database do, so the same rules protect it.
const SENT: &str = "store.sent";
const HOUR: u64 = 3_600_000;
/// A day, less the time that a check and a sleeping Mac take from it.
const DAILY: u64 = 20 * HOUR;
/// With base64 and its envelope one piece stays below the 512 KiB of a request.
const PIECE: u64 = 256 * 1024;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Sent {
    to: String,
    /// The last copy that the other Mac checked and kept: when it was made, and its last change.
    made: i64,
    head: i64,
    sent: u64,
    /// The last try, and why it failed.
    tried: u64,
    error: Option<String>,
}

pub(crate) fn check_to(value: &serde_json::Value, linked: &[String]) -> Result<(), String> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(to) if linked.contains(to) => Ok(()),
        _ => Err(format!("{TO_KEY}: name a linked Mac that is not Read only")),
    }
}
fn settings(home: &Path) -> Option<serde_json::Value> {
    let bytes = store::read_settings(&home.join("settings.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}
fn to(settings: &serde_json::Value) -> Option<&str> {
    settings["features"][TO_KEY].as_str()
}
/// Looked at before each copy: the link can be gone since the setting was made, and the name can still lead somewhere.
fn linked(home: &Path, settings: &serde_json::Value, to: &str) -> bool {
    settings["machines"].get(to).is_some()
        || machines::known(home).is_ok_and(|all| all.iter().any(|a| a == to))
}
fn last(home: &Path) -> Sent {
    let bytes = store::read_regular(&home.join(SENT)).ok();
    let sent = bytes.and_then(|b| serde_json::from_slice(&b).ok());
    sent.unwrap_or_default()
}
/// A time from the future means that the clock went back.
fn due(last: &Sent, to: &str, now: u64) -> bool {
    let past = |at: u64, wait| at > now || now - at >= wait;
    if last.to != to {
        return true;
    }
    match last.error {
        Some(_) => past(last.tried, HOUR),
        None => past(last.sent, DAILY),
    }
}

/// A copy that is ready to go.
pub(crate) struct Ready {
    to: String,
    last: Sent,
    copy: Result<(PathBuf, Told), String>,
}
/// None: nothing to send now. It does not touch the link, so the caller can let the store go before `send`.
pub(crate) fn ready(home: &Path, store: &Store, now: u64) -> Option<Ready> {
    let settings = settings(home)?;
    let to = to(&settings)?.to_string();
    let last = last(home);
    if !due(&last, &to, now) {
        return None;
    }
    let copy = match linked(home, &settings, &to) {
        false => Err(format!("{to} is not linked any more")),
        true => store.newest_copy().transpose()?,
    };
    // The other Mac has this one already, and there is no newer one.
    if copy
        .as_ref()
        .is_ok_and(|(_, told)| last.to == to && told.at == last.made)
    {
        return None;
    }
    Some(Ready { to, last, copy })
}
/// Sends it and keeps what came of it.
pub(crate) fn send(home: &Path, ready: Ready, now: u64, ask: impl Fn(&str, Request) -> Response) {
    let Ready { to, last, copy } = ready;
    let mut sent = match last.to == to {
        true => last,
        false => Sent::default(),
    };
    let done = copy.and_then(|(path, told)| {
        let source = machines::health::machine_id(home);
        put(&path, &told, |step| {
            let source = source.clone();
            ask(&to, MachineReq::StoreCopyPut { source, step }.into())
        })?;
        Ok((told.at, told.head))
    });
    (sent.tried, sent.error) = (now, None);
    match done {
        Ok((made, head)) => (sent.made, sent.head, sent.sent) = (made, head, now),
        Err(why) => {
            let why = match nunchiro_wire::is_unknown_variant_of(&why, "store_copy_put") {
                true => format!("{to} runs an older Nunchiro: update it there"),
                false => why.chars().take(300).collect(),
            };
            eprintln!("copy of the task database for {to}: {why}");
            sent.error = Some(why);
        }
    }
    sent.to = to;
    let kept = serde_json::to_vec(&sent).map_err(|e| e.to_string());
    let kept = kept.and_then(|bytes| store::atomic_write(&home.join(SENT), &bytes));
    if let Err(e) = kept {
        eprintln!("{SENT}: {e}");
    }
}
fn put(path: &Path, told: &Told, ask: impl Fn(CopyStep) -> Response) -> Result<(), String> {
    let io = |e: std::io::Error| format!("the copy cannot be read: {}", e.kind());
    let ask = |step| match ask(step)? {
        Reply::Ack => Ok(()),
        _ => Err("the other Mac gave an answer that is no receipt".to_string()),
    };
    // One handle for both readings: the name can go away when newer copies come.
    let mut file = store::open_regular(path).map_err(io)?;
    let (mut hash, mut piece) = (sha2::Sha256::new(), Vec::new());
    while (&mut file)
        .take(PIECE)
        .read_to_end(&mut piece)
        .map_err(io)?
        > 0
    {
        hash.update(&piece);
        piece.clear();
    }
    file.rewind().map_err(io)?;
    let sha256 = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    ask(CopyStep::Begin {
        made: told.at,
        bytes: told.bytes,
        sha256,
        store: told.store.clone(),
        head: told.head,
    })?;
    let mut at = 0;
    loop {
        piece.clear();
        let n = (&mut file)
            .take(PIECE)
            .read_to_end(&mut piece)
            .map_err(io)?;
        if n == 0 {
            return ask(CopyStep::Finish);
        }
        let data = crate::images::encode(&piece);
        ask(CopyStep::Piece { at, data })?;
        at += n as u64;
    }
}

/// What the user reads about the copies, one line for each thing.
pub(crate) fn state(home: &Path) -> Vec<String> {
    let settings = settings(home).unwrap_or_default();
    let Some(to) = to(&settings) else {
        return vec!["No copy goes to another Mac: nunchiro backup to <mac>".into()];
    };
    let last = last(home);
    let mut said = vec![format!("Daily copy of the task database to {to}")];
    if last.to == to && last.sent > 0 {
        said.push(format!(
            "last copy checked there: from {}, up to change {}",
            super::local_time(last.made),
            last.head
        ));
    } else {
        said.push("no copy has arrived there yet".into());
    }
    if let (true, Some(why)) = (last.to == to, &last.error) {
        said.push(format!(
            "last try, {}: {why}",
            super::local_time(last.tried as i64)
        ));
    }
    said
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
