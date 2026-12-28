//! Machine settings use SSH only for read-only configuration and known-host discovery.
use super::{Channel, Config};
use crate::{
    api::{Reply, Response},
    sessions::Sessions,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ffi::OsString, path::Path, sync::Mutex, time::Duration};

pub(crate) fn validate(host: &str, user: Option<&str>, port: Option<u32>) -> Result<(), String> {
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 255
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-:".contains(&b))
    };
    if !valid(host) || user.is_some_and(|u| !valid(u)) {
        return Err("invalid machine host or user".into());
    }
    if port.is_some_and(|p| !(1..=65535).contains(&p)) {
        return Err("invalid machine port (1-65535)".into());
    }
    Ok(())
}
/// With `link`, the `link_key` a request was checked under, another saved address is refused.
pub(crate) fn options(
    home: &Path,
    alias: &str,
    link: Option<&str>,
) -> Result<Vec<OsString>, String> {
    #[derive(Default, Deserialize)]
    struct Settings {
        #[serde(default)]
        machines: BTreeMap<String, Config>,
    }
    let config = match crate::store::read_settings(&home.join("settings.json")) {
        Ok(b) => serde_json::from_slice::<Settings>(&b)
            .map_err(|e| format!("invalid machines settings: {e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e.to_string()),
    };
    // Compared with what ssh gets, not with the core's own copy: no edit fits in between.
    let saved = super::channel::address(&config.machines.get(alias).cloned().unwrap_or_default());
    if link.is_some_and(|l| {
        l.split_once(' ')
            .is_none_or(|(_, checked)| checked != saved)
    }) {
        return Err(format!(
            "machine {alias} has another address since the request was checked; nothing was sent"
        ));
    }
    let mut options = Vec::new();
    // Ticket 1050: a host key trusted from a share link; the user's ~/.ssh files are read too and never written.
    let known = super::share::known_hosts(home, alias);
    if known.exists() {
        options.extend(["-o".into(), known_hosts_option(&known)?.into()]);
    }
    let conn = if let Some(c) = config.machines.get(alias) {
        Some((c.host.clone(), c.user.clone(), c.port))
    } else {
        super::policy::load_v2(home)?
            .machines
            .iter()
            .find(|(k, e)| e.read_only.is_some() && k.eq_ignore_ascii_case(alias))
            .and_then(|(_, e)| e.read_only.as_ref())
            .map(|ro| (ro.host.clone(), ro.user.clone(), ro.port))
    };
    if let Some((host_opt, user, port)) = conn {
        if let Some(host) = &host_opt {
            validate(host, user.as_deref(), port)?;
        } else if user.is_some() || port.is_some() {
            validate(alias, user.as_deref(), port)?;
        }
        for (name, value) in [
            ("HostName", host_opt.filter(|h| h != alias)),
            ("User", user),
            ("Port", port.map(|p| p.to_string())),
        ] {
            if let Some(v) = value {
                options.extend(["-o".into(), format!("{name}={v}").into()]);
            }
        }
    }
    Ok(options)
}
/// UserKnownHostsFile replaces ssh's default list, so the user's two files stay first. ssh splits the value on
/// spaces: a path with one is refused rather than quoted.
pub(crate) fn known_hosts_option(path: &Path) -> Result<String, String> {
    let path = path
        .to_str()
        .filter(|p| !p.contains(char::is_whitespace) && !p.contains('"'));
    let path =
        path.ok_or("the Nunchiro home path has a space; a link's host key cannot be used")?;
    Ok(format!(
        "UserKnownHostsFile=~/.ssh/known_hosts ~/.ssh/known_hosts2 {path}"
    ))
}
/// What settings.json holds for the alias, without what `ssh -G` adds: the Edit form starts from these.
#[derive(Debug, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Saved {
    pub host: Option<String>,
    pub user: Option<String>,
    pub port: Option<u32>,
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Details {
    pub machine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub host: Option<String>,
    pub user: Option<String>,
    pub port: Option<u32>,
    pub keys: Vec<String>,
    pub fingerprint: Option<String>,
    pub channel: Option<Channel>,
    pub error: Option<String>,
    #[serde(default)]
    pub saved: Saved,
    #[serde(default)]
    pub access: super::MachineAccess,
    #[serde(default)]
    pub projects: BTreeMap<std::path::PathBuf, std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_workers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
}
pub(super) fn read(program: &str, args: &[&str]) -> Result<String, String> {
    let mut command = crate::process::command(program);
    command.args(args);
    let output =
        super::transport::output(command, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("{program} discovery failed: {}", output.status));
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}
pub(crate) fn reply(registry: &Mutex<Sessions>, alias: Option<String>) -> Response {
    let unfiltered = alias.is_none();
    // Validate against the registry's listed aliases before spawning anything, then release its lock.
    let (v2, meta_file, inputs, mut local, active_counts) = {
        let s = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let home = s.remote_home();
        let v2 = super::policy::load_v2_or_default(&home);
        let meta_file = super::meta::load_or_default(&home);
        let inputs = s.machine_details(alias)?;
        let mut local = unfiltered.then(|| s.local_machine(&meta_file));
        v2.apply_local(&mut local);
        let active_counts: BTreeMap<String, Option<u32>> = inputs
            .iter()
            .map(|(a, _, _)| (a.clone(), s.remote_active_workers(a)))
            .collect();
        (v2, meta_file, inputs, local, active_counts)
    };
    super::meta::populate_local_name(&mut local);
    let read_only_inputs: Vec<(String, Option<String>)> = if unfiltered {
        v2.machines
            .iter()
            .filter_map(|(a, e)| e.read_only.as_ref().map(|ro| (a.clone(), ro.host.clone())))
            .collect()
    } else {
        Vec::new()
    };
    let ts_peers = if inputs.is_empty() && read_only_inputs.is_empty() {
        Vec::new()
    } else {
        super::tailscale::discover_peers_cached()
    };
    let machines: Vec<Details> = inputs
        .into_iter()
        .map(|(alias, c, channel)| {
            let m = meta_file.for_alias(&alias);
            let display_name = v2.status_display_and_policy(&alias).0;
            let active = active_counts.get(&alias).copied().flatten();
            probe_details(alias, display_name, c, channel, m, active, &ts_peers)
        })
        .collect();
    let ro_transports: Vec<(String, String)> = read_only_inputs
        .into_iter()
        .filter_map(|(alias, host)| {
            let tr = probe_read_only_transport(&alias, host.as_deref(), &ts_peers)?;
            Some((alias, tr))
        })
        .collect();
    if (!machines.is_empty() || !ro_transports.is_empty())
        && let Ok(mut s) = registry.lock()
    {
        for m in &machines {
            if let Some(tr) = &m.transport {
                s.remote.transports.insert(m.machine.clone(), tr.clone());
            }
        }
        for (alias, tr) in ro_transports {
            s.remote.transports.insert(alias, tr);
        }
    }
    Ok(Reply::MachineDetails { machines, local })
}

pub(crate) fn parse_ssh_g_hostname(text: &str) -> Option<String> {
    for line in text.lines() {
        let Some((key, value)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        if key == "hostname" {
            let value = value.trim();
            if !value.is_empty() && value != "none" {
                return Some(value.into());
            }
        }
    }
    None
}

fn probe_read_only_transport(
    alias: &str,
    saved_host: Option<&str>,
    ts_peers: &[super::tailscale::TailscalePeer],
) -> Option<String> {
    super::valid_alias(alias).ok()?;
    let explicit = saved_host.filter(|h| !h.trim().is_empty() && *h != alias);
    validate(explicit.unwrap_or(alias), None, None).ok()?;
    let resolved = match explicit {
        Some(h) => Some(h.to_string()),
        None => read("ssh", &["-G", alias])
            .ok()
            .and_then(|text| parse_ssh_g_hostname(&text)),
    };
    Some(super::tailscale::classify_transport(resolved.as_deref(), alias, ts_peers).into())
}
fn probe_details(
    alias: String,
    display_name: Option<String>,
    c: super::Config,
    channel: Option<Channel>,
    m: super::meta::Meta,
    active_workers: Option<u32>,
    ts_peers: &[super::tailscale::TailscalePeer],
) -> Details {
    let mut d = Details {
        saved: Saved {
            host: c.host.clone(),
            user: c.user.clone(),
            port: c.port,
        },
        machine: alias.clone(),
        display_name,
        access: c.access,
        projects: c.projects,
        role_note: m.role_note,
        max_workers: m.max_workers,
        active_workers,
        transport: None,
        host: c.host.filter(|host| host != &alias),
        user: c.user,
        port: c.port,
        keys: vec![],
        fingerprint: None,
        channel,
        error: None,
    };
    if let Err(error) = super::valid_alias(&alias).and_then(|()| {
        validate(
            d.host.as_deref().unwrap_or(&alias),
            d.user.as_deref(),
            d.port,
        )
    }) {
        d.error = Some(error);
        return d;
    }
    match read("ssh", &["-G", &alias]) {
        Ok(text) => {
            for line in text.lines() {
                let Some((key, value)) = line.split_once(char::is_whitespace) else {
                    continue;
                };
                let value = value.trim();
                if value.is_empty() || value == "none" {
                    continue;
                }
                match key {
                    "hostname" if d.host.is_none() => d.host = Some(value.into()),
                    "user" if d.user.is_none() => d.user = Some(value.into()),
                    "port" if d.port.is_none() => {
                        d.port = value
                            .parse::<u32>()
                            .ok()
                            .filter(|p| (1..=65535).contains(p))
                    }
                    "identityfile" => d.keys.push(value.into()),
                    _ => {}
                }
            }
            if let Some(host) = &d.host {
                // OpenSSH indexes non-default ports as [host]:port. It reads known_hosts; it never adds a key.
                let lookup = match d.port {
                    Some(p) if p != 22 => format!("[{host}]:{p}"),
                    _ => host.clone(),
                };
                if lookup.starts_with('-') || lookup.chars().any(char::is_control) {
                    d.error = Some("invalid discovered host".into());
                } else {
                    match read("ssh-keygen", &["-lF", &lookup]) {
                        Ok(output) => {
                            d.fingerprint =
                                output
                                    .lines()
                                    .filter(|l| !l.starts_with('#'))
                                    .find_map(|line| {
                                        let fields: Vec<_> = line.split_whitespace().collect();
                                        (fields.len() >= 2 && fields[1].starts_with("SHA256:"))
                                            .then(|| {
                                                format!(
                                                    "{}{}",
                                                    fields[1],
                                                    fields
                                                        .last()
                                                        .filter(|s| s.starts_with('('))
                                                        .map_or(String::new(), |s| format!(" {s}"))
                                                )
                                            })
                                    })
                        }
                        // Look v9 C1: `ssh-keygen -F` exits 1 for a host not in known_hosts yet. That is no
                        // fingerprint, not a failure; the row showed "ssh-keygen discovery failed: exit status: 1".
                        Err(e) if e.ends_with("exit status: 1") => {}
                        Err(e) => d.error = Some(e),
                    }
                }
            }
        }
        Err(e) => d.error = Some(e),
    }
    d.transport =
        Some(super::tailscale::classify_transport(d.host.as_deref(), &d.machine, ts_peers).into());
    d
}
