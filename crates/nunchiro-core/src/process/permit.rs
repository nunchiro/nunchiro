//! Consuming `OutwardPermit` enforcement for the `SubprocessSpawn` outward sink (ADR 0003).
use nunchiro_safety::outward::{
    OutwardFacts, OutwardPermit, OutwardSink, OutwardTarget, decide_outward,
};
use sha2::{Digest, Sha256};
use std::os::unix::ffi::OsStrExt;
use std::process::{Child, Command};

/// Exact target identifier bound to a `SubprocessSpawn` permit (the executable path/name).
pub(crate) fn command_target_id(command: &Command) -> String {
    command.get_program().to_string_lossy().into_owned()
}

/// Deterministic SHA-256 fingerprint over the subprocess program and exact argument vector.
pub(crate) fn command_fingerprint(command: &Command) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"subprocess-spawn-v1\0");
    hasher.update(command.get_program().as_bytes());
    hasher.update([0]);
    for arg in command.get_args() {
        hasher.update(arg.as_bytes());
        hasher.update([0]);
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Mints a target-bound, non-`Clone` `OutwardPermit` for spawning `command`.
pub(crate) fn mint_spawn_permit(command: &Command) -> Result<OutwardPermit, String> {
    let target_id = command_target_id(command);
    let payload_fingerprint = command_fingerprint(command);
    decide_outward(&OutwardFacts {
        tool: "subprocess_spawn",
        command: None,
        in_home: false,
        target: OutwardTarget {
            sink: OutwardSink::SubprocessSpawn,
            target_id,
            payload_fingerprint,
        },
        owner_approved_fingerprint: None,
    })
    .map_err(|e| e.to_string())
}

/// Consumes `permit` at the subprocess spawn sink, verifying exact sink, program target, and
/// argument fingerprint match before calling `command.spawn()`.
pub(crate) fn spawn_with_permit(
    command: &mut Command,
    permit: OutwardPermit,
) -> Result<Child, String> {
    let target = permit.consume();
    if target.sink != OutwardSink::SubprocessSpawn {
        return Err(
            "outward_sink_mismatch: subprocess spawn requires a SubprocessSpawn permit".into(),
        );
    }
    let actual_target = command_target_id(command);
    if target.target_id.trim().is_empty() || target.target_id != actual_target {
        return Err(
            "outward_target_mismatch: subprocess program does not match permit target".into(),
        );
    }
    let actual_fp = command_fingerprint(command);
    if target.payload_fingerprint != actual_fp {
        return Err(
            "outward_target_mismatch: subprocess arguments do not match permit fingerprint".into(),
        );
    }
    command.spawn().map_err(|e| e.to_string())
}
