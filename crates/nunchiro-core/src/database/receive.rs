//! The daily copy of the task database of another Mac of the user, kept on this one. It comes in pieces, because one
//! request holds 512 KiB at most, and it counts only after the same check as at a start.
use crate::api::{Reply, Response};
use nunchiro_store::{Arriving, Told, home as place};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// One step of `MachineReq::StoreCopyPut`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum CopyStep {
    /// What the source says of its copy: when it was made (unix ms), the size and SHA-256 of the packed file, and the id
    /// and the last number of the database in it.
    Begin {
        made: i64,
        bytes: u64,
        sha256: String,
        store: String,
        head: i64,
    },
    /// The base64 of the bytes that begin at `at`. In order, without a gap.
    Piece { at: u64, data: String },
    /// Answered when the copy is checked and on the disk.
    Finish,
}
struct Coming {
    file: Arriving,
    hash: sha2::Sha256,
    sha256: String,
    at: u64,
}
/// Only in memory: after a restart of this core the source begins again.
static COMING: Mutex<BTreeMap<(PathBuf, String), Coming>> = Mutex::new(BTreeMap::new());

/// The caller made sure that the relay of another Mac asks.
pub(crate) fn step(home: &Path, source: String, step: CopyStep) -> Response {
    if !crate::machines::health::valid_peer_id(&source) {
        return Err("invalid machine id".into());
    }
    if source == crate::machines::health::machine_id(home) {
        return Err("this is the same Mac: its copy belongs on another one".into());
    }
    // One at a time, also during the check: two would share the side files.
    let mut all = COMING.lock().unwrap_or_else(|e| e.into_inner());
    let key = (super::real(home), source);
    let none = "no copy is on its way: begin again";
    match step {
        CopyStep::Begin {
            made,
            bytes,
            sha256,
            store,
            head,
        } => {
            // Its file goes first: both have one name.
            all.remove(&key);
            let told = Told {
                at: made,
                bytes,
                store,
                head,
            };
            let coming = Coming {
                file: place::arriving(&key.0, &key.1, told)?,
                hash: sha2::Sha256::new(),
                sha256,
                at: 0,
            };
            all.insert(key, coming);
        }
        CopyStep::Piece { at, data } => {
            let coming = all.get_mut(&key).ok_or(none)?;
            if at != coming.at {
                return Err(format!("the next piece begins at {}", coming.at));
            }
            let piece = crate::images::decode(&data)?;
            if let Err(e) = coming.file.add(&piece) {
                all.remove(&key);
                return Err(e);
            }
            coming.hash.update(&piece);
            coming.at += piece.len() as u64;
        }
        CopyStep::Finish => {
            let coming = all.remove(&key).ok_or(none)?;
            let hash = coming.hash.finalize();
            let found: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            if found != coming.sha256 {
                return Err("the copy changed on its way".into());
            }
            coming.file.finish()?;
        }
    }
    Ok(Reply::Ack)
}

/// The result of the last look at the copies of one Mac, in its folder.
const LOOKED: &str = "looked.json";
const WEEK: u64 = 7 * 86_400_000;
#[derive(Serialize, Deserialize)]
struct Looked {
    at: u64,
    /// The time of the newest copy that opens.
    good: Option<i64>,
    error: Option<String>,
}
/// Each week the newest copy of each Mac is opened once more: a file can go bad on the disk after it was kept.
pub(crate) fn look_again(home: &Path, now: u64) {
    let all = place::sources(home).unwrap_or_else(|e| {
        eprintln!("{e}");
        vec![]
    });
    for (name, db) in all {
        let file = db.with_file_name(LOOKED);
        let last = looked(&file);
        if last.is_some_and(|l| l.at <= now && now - l.at < WEEK) {
            continue;
        }
        let _one = COMING.lock().unwrap_or_else(|e| e.into_inner());
        let (good, error) = match nunchiro_store::newest_good(&db) {
            Ok(Some(copy)) => (Some(copy.at), None),
            Ok(None) => (None, Some("no copy of it opens".to_string())),
            Err(e) => (None, Some(e)),
        };
        if let Some(e) = &error {
            eprintln!("copies of the Mac {name}: {e}");
        }
        let at = now;
        let bytes = serde_json::to_vec(&Looked { at, good, error });
        let kept = bytes.map_err(|e| e.to_string());
        if let Err(e) = kept.and_then(|b| crate::store::atomic_write(&file, &b)) {
            eprintln!("copies of the Mac {name}: {e}");
        }
    }
}
fn looked(file: &Path) -> Option<Looked> {
    serde_json::from_slice(&crate::store::read_regular(file).ok()?).ok()
}
/// What the user reads about the copies that stand here.
pub(crate) fn state(home: &Path) -> Result<Vec<String>, String> {
    let mut said = vec![];
    for (name, db) in place::sources(home)? {
        let newest = nunchiro_store::copies(&db)?.first().map(|c| c.at);
        let newest = newest.map_or("none".into(), super::local_time);
        let opens = match looked(&db.with_file_name(LOOKED)) {
            Some(Looked {
                at, good: Some(_), ..
            }) => {
                format!("opened in the check of {}", super::local_time(at as i64))
            }
            Some(Looked { error, .. }) => error.unwrap_or_default(),
            None => "checked when it came".into(),
        };
        said.push(format!(
            "Copies of the Mac {name}: newest from {newest}, {opens}"
        ));
    }
    Ok(said)
}
