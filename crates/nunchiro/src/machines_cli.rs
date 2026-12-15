//! `nunchiro machines`: read/write policy store, `when` conditions, directed links, and session proposals.
use nunchiro_core::{
    api::*,
    machines::{
        LinkAccess,
        meta::MetaTarget,
        policy::{Action, Adjust, FleetRunsOn, Pacing, Placement, PolicyPatch, When, WhenAction},
    },
};
use serde_json::json;
use std::path::Path;

pub const USAGE: &str = "use nunchiro machines [--json] | show <m> [--json] | set <m> [flags] | when <m> add|remove|reset | link <to> [--from <m>] [--access ...] | unlink <to> [--from <m>] | propose <m> [flags] --reason <text>";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => list(home, false),
        ["--json"] => list(home, true),
        ["--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["show", rest @ ..] => show(home, rest),
        ["set", rest @ ..] => set_cmd(home, rest, false),
        ["propose", rest @ ..] => set_cmd(home, rest, true),
        ["when", rest @ ..] => when_cmd(home, rest),
        ["link", rest @ ..] => link_cmd(home, rest),
        ["unlink", rest @ ..] => unlink_cmd(home, rest),
        _ => Err(USAGE.into()),
    }
}

fn parse_target(raw: &str) -> Result<MetaTarget, String> {
    if matches!(raw, "this" | "this-mac" | "local") {
        Ok(MetaTarget::ThisMac)
    } else {
        nunchiro_core::machines::valid_alias(raw)?;
        Ok(MetaTarget::Alias {
            alias: raw.to_string(),
        })
    }
}

fn list(home: &Path, json_out: bool) -> Result<(), String> {
    super::ensure_core(home)?;
    let reply = super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachineList),
    )?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let Reply::Machines {
        machines,
        local,
        totals,
        ..
    } = reply
    else {
        return Err("unexpected machines reply".into());
    };
    if let Some(local) = local {
        let cap = local.max_workers.map_or_else(
            || format!("{}/auto", local.active_workers),
            |c| format!("{}/{c}", local.active_workers),
        );
        let role = local
            .role_note
            .as_deref()
            .map_or(String::new(), |r| format!("  {r}"));
        println!("{}  local  workers:{cap}{role}", local.label);
    }
    for m in &machines {
        let access = m.access.as_cli_str();
        let cap = if m.access == LinkAccess::ReadOnly {
            "read-only".into()
        } else {
            match (m.active_workers, m.max_workers) {
                (Some(a), Some(c)) => format!("{a}/{c}"),
                (Some(a), None) => format!("{a}/auto"),
                (None, Some(c)) => format!("?/{c}"),
                (None, None) => "auto".into(),
            }
        };
        let role = m
            .role_note
            .as_deref()
            .map_or(String::new(), |r| format!("  {r}"));
        println!(
            "{}  {}  access:{access}  workers:{cap}{role}",
            m.machine, m.status
        );
    }
    if let Some(t) = totals {
        println!(
            "Fleet: {} workers on {} writable machine(s) (capacity {}; {} read-only excluded)",
            t.active_workers, t.writable_machines, t.capacity, t.read_only_machines
        );
    }
    Ok(())
}

fn show(home: &Path, args: &[&str]) -> Result<(), String> {
    let (mut target_raw, mut json_out) = (None::<&str>, false);
    for &arg in args {
        match arg {
            "--json" => json_out = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown machines show option {other}"));
            }
            name => {
                if target_raw.is_some() {
                    return Err("use nunchiro machines show <m> [--json]".into());
                }
                target_raw = Some(name);
            }
        }
    }
    let name = target_raw.ok_or("use nunchiro machines show <m> [--json]")?;
    let target = parse_target(name)?;
    super::ensure_core(home)?;
    let Reply::Machines {
        machines,
        local,
        health,
        fleet,
        ..
    } = super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachineList),
    )?
    else {
        return Err("unexpected machines reply".into());
    };
    let links = match super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::Links),
    )? {
        Reply::Links { links, .. } => links,
        _ => vec![],
    };
    match target {
        MetaTarget::ThisMac => {
            let out = json!({
                "machine": "this",
                "local": local,
                "health": health,
                "fleet": fleet,
                "links": links,
            });
            if json_out {
                println!("{out}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
            }
            Ok(())
        }
        MetaTarget::Alias { alias } => {
            let found = machines
                .into_iter()
                .find(|m| m.machine == alias)
                .ok_or_else(|| format!("unknown machine {alias}"))?;
            let machine_links: Vec<_> = links
                .into_iter()
                .filter(|l| l.alias.as_deref() == Some(alias.as_str()))
                .collect();
            let out = json!({ "machine": found, "links": machine_links });
            if json_out {
                println!("{out}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
            }
            Ok(())
        }
    }
}

fn parse_u32_or_auto(flag: &str, raw: &str) -> Result<Option<u32>, String> {
    if matches!(raw, "auto" | "automatic" | "none" | "clear") {
        return Ok(None);
    }
    let n: u32 = raw
        .parse()
        .map_err(|_| format!("invalid {flag} value {raw:?}: use a number or auto"))?;
    Ok(Some(n))
}

fn parse_policy_flags(
    args: &[&str],
    allow_reason: bool,
) -> Result<(MetaTarget, PolicyPatch, Option<String>), String> {
    let target_raw = *args
        .first()
        .ok_or("specify a machine alias or `this` for This Mac")?;
    let target = parse_target(target_raw)?;
    let mut patch = PolicyPatch::default();
    let mut reason = None::<String>;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i];
        let next_val = |i: &mut usize, f: &str| -> Result<&str, String> {
            *i += 1;
            args.get(*i)
                .copied()
                .ok_or_else(|| format!("missing value for {f}"))
        };
        match flag {
            "--max-workers" => {
                patch.max_workers = Some(parse_u32_or_auto(flag, next_val(&mut i, flag)?)?);
            }
            "--heavy" => {
                patch.heavy_jobs = Some(parse_u32_or_auto(flag, next_val(&mut i, flag)?)?);
            }
            "--placement" => {
                patch.placement = Some(Placement::parse_cli(next_val(&mut i, flag)?)?);
            }
            "--pacing" => {
                patch.pacing = Some(Pacing::parse_cli(next_val(&mut i, flag)?)?);
            }
            "--disk-low-gb" => {
                patch.disk_low_gb = Some(parse_u32_or_auto(flag, next_val(&mut i, flag)?)?);
            }
            "--label" => {
                let raw = next_val(&mut i, flag)?;
                if let Some(add) = raw.strip_prefix('+') {
                    patch.labels_add.push(add.to_string());
                } else if let Some(rem) = raw.strip_prefix('-') {
                    patch.labels_remove.push(rem.to_string());
                } else {
                    patch.labels_add.push(raw.to_string());
                }
            }
            "--role-note" => {
                let raw = next_val(&mut i, flag)?;
                patch.role_note = if raw.trim().is_empty() {
                    Some(None)
                } else {
                    Some(Some(raw.to_string()))
                };
            }
            "--fleet-runs-on" => {
                let raw = next_val(&mut i, flag)?;
                patch.fleet_runs_on = Some(match raw {
                    "this" | "this-mac" => FleetRunsOn::This,
                    "any" => FleetRunsOn::Any,
                    other => {
                        return Err(format!(
                            "invalid --fleet-runs-on {other:?}; use this or any"
                        ));
                    }
                });
            }
            "--reason" if allow_reason => {
                reason = Some(next_val(&mut i, flag)?.to_string());
            }
            other => return Err(format!("unknown machines option {other}")),
        }
        i += 1;
    }
    Ok((target, patch, reason))
}

fn set_cmd(home: &Path, args: &[&str], propose: bool) -> Result<(), String> {
    let (target, patch, reason) = parse_policy_flags(args, propose)?;
    super::ensure_core(home)?;
    let action = if propose {
        let reason = reason.ok_or("machines propose requires --reason <text>")?;
        Action::Propose {
            target,
            patch,
            reason,
        }
    } else {
        Action::Set { target, patch }
    };
    let reply = super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachinePolicy { action }),
    )?;
    if let Reply::Waiting { item } = reply {
        println!("proposed (waiting for owner approval: {item})");
    } else {
        println!("updated");
    }
    Ok(())
}

fn parse_when_kv(kv: &str) -> Result<Adjust, String> {
    let (k, v) = kv
        .split_once('=')
        .ok_or_else(|| format!("expected <key>=<value>, got {kv:?}"))?;
    let mut adj = Adjust::default();
    match k {
        "placement" => adj.placement = Some(Placement::parse_cli(v)?),
        "heavy_jobs" | "heavy" => {
            let n: u32 = v
                .parse()
                .map_err(|_| format!("invalid heavy_jobs value {v:?}"))?;
            adj.heavy_jobs = Some(n);
        }
        "max_workers" => {
            let n: u32 = v
                .parse()
                .map_err(|_| format!("invalid max_workers value {v:?}"))?;
            adj.max_workers = Some(n);
        }
        other => {
            return Err(format!(
                "unknown condition key {other:?}; use placement, heavy_jobs, or max_workers"
            ));
        }
    }
    Ok(adj)
}

fn when_cmd(home: &Path, args: &[&str]) -> Result<(), String> {
    let target_raw = *args.first().ok_or(
        "use nunchiro machines when <m> add <condition> <key>=<value> | remove <n> | reset",
    )?;
    let target = parse_target(target_raw)?;
    let action = match &args[1..] {
        ["add", cond, kv] => WhenAction::Add {
            rule: When {
                r#if: (*cond).to_string(),
                set: parse_when_kv(kv)?,
                extra: serde_json::Map::new(),
            },
        },
        ["remove", idx] => {
            let index: usize = idx
                .parse()
                .map_err(|_| format!("invalid rule index {idx:?}"))?;
            WhenAction::Remove { index }
        }
        ["reset"] => WhenAction::Reset,
        _ => {
            return Err(
                "use nunchiro machines when <m> add <condition> <key>=<value> | remove <n> | reset"
                    .into(),
            );
        }
    };
    super::ensure_core(home)?;
    super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachinePolicy {
            action: Action::When { target, action },
        }),
    )?;
    println!("updated");
    Ok(())
}

fn link_cmd(home: &Path, args: &[&str]) -> Result<(), String> {
    let to = *args
        .first()
        .ok_or("use nunchiro machines link <to> [--from <m>] [--access read-only|manual|accept-edits|auto|full-access]")?;
    let mut from = None::<String>;
    let mut access = LinkAccess::Manual;
    let mut host = None::<String>;
    let mut user = None::<String>;
    let mut port = None::<u32>;
    let mut transport = None::<String>;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i];
        let next_val = |i: &mut usize, f: &str| -> Result<&str, String> {
            *i += 1;
            args.get(*i)
                .copied()
                .ok_or_else(|| format!("missing value for {f}"))
        };
        match flag {
            "--from" => from = Some(next_val(&mut i, flag)?.to_string()),
            "--access" => access = LinkAccess::parse_cli(next_val(&mut i, flag)?)?,
            "--host" => host = Some(next_val(&mut i, flag)?.to_string()),
            "--user" => user = Some(next_val(&mut i, flag)?.to_string()),
            "--port" => {
                let raw = next_val(&mut i, flag)?;
                port = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid --port value {raw:?}"))?,
                );
            }
            "--transport" => transport = Some(next_val(&mut i, flag)?.to_string()),
            other => return Err(format!("unknown machines link option {other}")),
        }
        i += 1;
    }
    super::ensure_core(home)?;
    // Interim rule: CLI link has no check block, so preview_folders is empty (never auto-maps).
    super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachinePolicy {
            action: Action::Link {
                from,
                to: to.to_string(),
                access,
                host,
                user,
                port,
                transport,
                preview_folders: Default::default(),
            },
        }),
    )?;
    println!("linked {to} ({})", access.as_cli_str());
    Ok(())
}

fn unlink_cmd(home: &Path, args: &[&str]) -> Result<(), String> {
    let to = *args
        .first()
        .ok_or("use nunchiro machines unlink <to> [--from <m>]")?;
    let mut from = None::<String>;
    match &args[1..] {
        [] => {}
        ["--from", origin] => from = Some((*origin).to_string()),
        _ => return Err("use nunchiro machines unlink <to> [--from <m>]".into()),
    }
    super::ensure_core(home)?;
    super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::MachinePolicy {
            action: Action::Unlink {
                from,
                to: to.to_string(),
            },
        }),
    )?;
    println!("unlinked {to}");
    Ok(())
}
