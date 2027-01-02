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
    if !super::READY {
        return Err("this version keeps no copies of other Macs yet".into());
    }
    if !crate::machines::health::valid_peer_id(&source) {
        return Err("invalid machine id".into());
    }
    if source == crate::machines::health::machine_id(home) {
        return Err("this is the same Mac: its copy belongs on another one".into());
    }
    // At both ends: the link can go away in between. An open SSH connection alone is no link.
    if !matches!(step, CopyStep::Piece { .. }) && !crate::machines::meta::may_write(home, &source)?
    {
        return Err("that Mac is not linked here with the right to write".into());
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
