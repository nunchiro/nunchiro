//! Security-core `Read only` link enforcement backed by the exhaustive `access::access_row`
//! table (ADR 0002), plus the common remote send choke point covering all four send paths.
use super::policy;
use crate::api::{MachineReq, RefusalCode, Request};
use std::path::Path;

/// Exhaustive read classification for `Read only` links, delegated to `access::access_row`.
/// Only `Health`, `Links`, `List`, `Snapshot`, `FolderProbe`, session reads, owner usage reads
/// (`AccountUsage`, `UsageDetail`), and a bot's portrait (`BotFaceGet` by id), plus `Forwarded` wrapping one of
/// them, are allowed. Every other `Request` variant is refused with `read_only_link`.
pub fn is_read(request: &Request) -> bool {
    crate::access::access_row(request).peer_machine == crate::access::PeerAccess::ReadOnly
}

/// Read-only probes that must never implicitly persist an unknown alias in `settings.json`.
pub fn skips_remember(request: &Request) -> bool {
    matches!(
        request,
        Request::Machine(crate::api::MachineReq::Health)
            | Request::Machine(crate::api::MachineReq::FolderProbe { .. })
            | Request::AccountUsage { .. }
            | Request::UsageDetail { .. }
    )
}

pub fn read_only_refusal(alias: &str) -> String {
    RefusalCode::ReadOnlyLink.format(&format!(
        "The link to {alias} is Read only. Change it with `nunchiro machines link {alias} --access manual` or in Settings > Machines."
    ))
}

/// Common remote send choke point: fails closed if `machine-meta.v2.json` is corrupt/symlink,
/// and refuses every non-read `Request` when `alias` is linked as `Read only`.
pub fn check_read_only_send(home: &Path, alias: &str, request: &Request) -> Result<(), String> {
    if is_read(request) {
        return Ok(());
    }
    if policy::is_read_only(home, alias)? {
        return Err(read_only_refusal(alias));
    }
    Ok(())
}

/// Return true if `request` is a non-read mutation that must be blocked while a link is
/// in the `Updating access` transition state (starts, steers, prompts, settings writes, etc.).
pub fn blocks_during_access_update(request: &Request) -> bool {
    !is_read(request)
}

pub fn updating_access_refusal(alias: &str) -> String {
    format!("machine {alias} is updating access; wait for in-flight requests to finish")
}

/// Requests about this Mac only: never sent to another one, and refused when another one asks.
pub fn is_local_only_machine_request(request: &Request) -> bool {
    matches!(
        request,
        Request::Machine(
            MachineReq::AddMachine { .. }
                | MachineReq::ForgetMachine { .. }
                | MachineReq::MachineSet { .. }
                | MachineReq::MachineMetaSet { .. }
                | MachineReq::MachinePolicy { .. }
                | MachineReq::PlaceExplain { .. }
                | MachineReq::PlaceStart { .. }
                | MachineReq::MachineSettings { .. }
                | MachineReq::RoleSkillsSeen
                | MachineReq::MachineList
                | MachineReq::MachineDetails { .. }
                | MachineReq::MachineAliases
                | MachineReq::MachineProbe { .. }
                | MachineReq::MachineShare
                | MachineReq::MachineTrust { .. }
                | MachineReq::StorageReport
                | MachineReq::PeerRoads
                | MachineReq::MachineStatus { .. }
        )
    )
}
