//! v1a-06: public status command and the SSH stdin relay (owner authority on that host).
use nunchiro_core::{api::*, machines};
use std::{
    io::{BufRead, Read, Write},
    path::Path,
    time::Duration,
};
pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    if args == ["relay", "--stream"] {
        return stream(home);
    }
    if args == ["relay"] {
        return relay(home);
    }
    if let Some(first) = args.first().map(String::as_str) {
        if first == "list" {
            return list_cmd(home, &args[1..]);
        }
        if first == "meta" {
            return meta_cmd(home, &args[1..]);
        }
    }
    let label = match args {
        [status] if status == "status" => None,
        [status, label] if status == "status" => Some(label.clone()),
        _ => {
            return Err(
                "use nunchiro machine list [--json] | status [<label>] | meta (--this-mac | <alias>) [--role <text>|--clear-role] [--max-workers <n>|--clear-max-workers]"
                    .into(),
            );
        }
    };
    super::ensure_core(home)?;
    let reply = super::call(
        home,
        Request::Machine(MachineReq::MachineStatus {
            label,
            retry: false,
        }),
    )?;
    println!(
        "{}",
        serde_json::to_string(&reply).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn parse_relay_request(bytes: &[u8]) -> Result<Request, String> {
    // V2-12m-a: the newer side checks the window, so this side takes its own protocol and the next one; a request
    // without a protocol (v1a) still needs the exact package version.
    machines::parse_relay_envelope(bytes, env!("CARGO_PKG_VERSION"))
}

fn relay(home: &Path) -> Result<(), String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(512 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let request = parse_relay_request(&bytes)?;
    if matches!(
        request,
        Request::Machine(MachineReq::Remote { .. })
            | Request::Machine(MachineReq::MachineStatus { .. })
    ) || (machines::is_local_only_machine_request(&request)
        && !matches!(&request, Request::Machine(MachineReq::MachineSettings { machine, .. }) if machine.is_empty()))
    {
        return Err("nested remote request refused".into());
    }
    // Service requests are reachable only over the owner-authorized SSH transport.
    if let Request::Machine(MachineReq::RemoteService { restart }) = request {
        if restart {
            let output =
                std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                    .args(["serve", "restart"])
                    .output()
                    .map_err(|e| e.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).into());
            }
        } else {
            super::ensure_core(home)?;
        }
        println!(
            "{}",
            serde_json::to_string(&Ok::<_, String>(Reply::Ack)).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    super::ensure_core(home)?;
    // V2-12m-a r2/r3: one answer per item id. A claim left by an earlier relay means "already answered" only when
    // the item is no longer pending: that relay may have died before applying it, and the queue removes an item
    // before acting on it, so a still-pending item was not applied and its answer goes ahead (the queue's own
    // pending check still stops a second apply). The claim is released whenever the answer did not apply.
    let claim = match answer_item(&request).map(|item| claim(home, item)) {
        Some(Err(e)) => {
            println!(
                "{}",
                serde_json::to_string(&Err::<Reply, _>(e)).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        Some(Ok(path)) => Some(path),
        None => None,
    };
    let response = super::call_once(home, request); // the caller gives up at `machines::ssh_limit` (ticket 305)
    if response.is_err()
        && let Some(path) = claim
    {
        let _ = std::fs::remove_file(path);
    }
    println!(
        "{}",
        serde_json::to_string(&response).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn list_cmd(home: &Path, args: &[String]) -> Result<(), String> {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => return Err("use nunchiro machine list [--json]".into()),
    };
    super::ensure_core(home)?;
    let reply = super::call(home, Request::Machine(MachineReq::MachineList))?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let Reply::Machines {
        machines, local, ..
    } = reply
    else {
        return Err("unexpected machine list reply".into());
    };
    if let Some(local) = local {
        let cap = local.max_workers.map_or_else(
            || format!("{}/unlimited", local.active_workers),
            |c| format!("{}/{c}", local.active_workers),
        );
        let role = local
            .role_note
            .as_deref()
            .map_or(String::new(), |r| format!("  {r}"));
        println!("{}  local  workers:{cap}{role}", local.label);
    }
    for m in machines {
        let cap = match (m.active_workers, m.max_workers) {
            (Some(a), Some(c)) => format!("{a}/{c}"),
            (Some(a), None) => format!("{a}/unlimited"),
            (None, Some(c)) => format!("?/{c}"),
            (None, None) => "unlimited".into(),
        };
        let role = m
            .role_note
            .as_deref()
            .map_or(String::new(), |r| format!("  {r}"));
        println!("{}  {}  workers:{cap}{role}", m.machine, m.status);
    }
    Ok(())
}

fn meta_cmd(home: &Path, args: &[String]) -> Result<(), String> {
    let mut target: Option<machines::meta::MetaTarget> = None;
    let mut role_note: Option<Option<String>> = None;
    let mut max_workers: Option<Option<u32>> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--this-mac" => {
                if target.is_some() {
                    return Err("specify only one target (--this-mac or <alias>)".into());
                }
                target = Some(machines::meta::MetaTarget::ThisMac);
            }
            "--role" => {
                let v = it.next().ok_or("missing value for --role")?;
                role_note = Some(Some(v.clone()));
            }
            "--clear-role" => role_note = Some(None),
            "--max-workers" => {
                let v = it.next().ok_or("missing value for --max-workers")?;
                let n: u32 = v
                    .parse()
                    .map_err(|_| format!("invalid --max-workers value: {v}"))?;
                max_workers = Some(Some(n));
            }
            "--clear-max-workers" => max_workers = Some(None),
            other if other.starts_with("--") => {
                return Err(format!("unknown machine meta option {other}"));
            }
            alias => {
                if target.is_some() {
                    return Err("specify only one target (--this-mac or <alias>)".into());
                }
                target = Some(machines::meta::MetaTarget::Alias {
                    alias: alias.to_string(),
                });
            }
        }
    }
    let target = target.ok_or("specify --this-mac or <alias>")?;
    super::ensure_core(home)?;
    super::call(
        home,
        Request::Machine(MachineReq::MachineMetaSet {
            target: target.clone(),
            role_note,
            max_workers,
            display_name: None,
        }),
    )?;
    let file = machines::meta::load(home)?;
    let meta = match &target {
        machines::meta::MetaTarget::ThisMac => file.this_mac,
        machines::meta::MetaTarget::Alias { alias } => file.for_alias(alias),
    };
    println!("{}", format_meta_confirmation(&target, &meta));
    Ok(())
}

fn format_meta_confirmation(
    target: &machines::meta::MetaTarget,
    meta: &machines::meta::Meta,
) -> String {
    let label = match target {
        machines::meta::MetaTarget::ThisMac => machines::meta::local_label(),
        machines::meta::MetaTarget::Alias { alias } => alias.clone(),
    };
    let cap = meta
        .max_workers
        .map_or_else(|| "unlimited".into(), |c| c.to_string());
    let role = meta
        .role_note
        .as_deref()
        .map_or(String::new(), |r| format!("  {r}"));
    format!("{label}  workers:{cap}{role}")
}
// V2-12m-a: the long-lived relay on the ControlMaster. It says hello first, then pushes this core's rows whenever
// they change. The optional first input line names the only reverse link to report.
// An old master sends nothing. Its open stdin still controls the relay lifetime.
fn stream(home: &Path) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    let hello = serde_json::json!({
        "type": "hello",
        "protocol": machines::PROTOCOL,
        "version": env!("CARGO_PKG_VERSION"),
        "capabilities": ["remote_chat"],
    });
    writeln!(out, "{hello}")
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut id = String::new();
        if input.by_ref().take(82).read_line(&mut id).is_ok() && id.ends_with('\n') {
            let _ = tx.send(id.trim().to_owned());
        }
        let _ = std::io::copy(&mut input, &mut std::io::sink());
        std::process::exit(0);
    });
    super::ensure_core(home)?;
    let mut last = String::new();
    let mut peer = None;
    let mut last_link = String::new();
    let mut next_check = std::time::Instant::now();
    loop {
        // shortcut: the core has no push API, so this reads it over the local socket every 200 ms (never an SSH
        // request); upgrade to a core event stream when one exists.
        let Reply::Snapshot { sessions, .. } =
            super::call(home, Request::Session(SessionReq::List))?
        else {
            return Err("unexpected list reply".into());
        };
        // `ssh_login`: this core cannot read the login keychain; the other side tells the owner (it is read each
        // time, since a restart may have moved the core into the login session).
        let line = serde_json::json!({"type":"sessions","sessions":sessions,"ssh_login":machines::core_in_ssh_login(home)}).to_string();
        if line != last {
            writeln!(out, "{line}")
                .and_then(|()| out.flush())
                .map_err(|e| e.to_string())?;
            last = line;
        }
        if let Ok(id) = rx.try_recv() {
            peer = Some(id);
        }
        if let Some(id) = &peer
            && std::time::Instant::now() >= next_check
        {
            let line = peer_link(home, id);
            if line != last_link {
                writeln!(out, "{line}")
                    .and_then(|()| out.flush())
                    .map_err(|e| e.to_string())?;
                last_link = line;
            }
            next_check = std::time::Instant::now() + Duration::from_secs(5);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

// Only the local socket is queried. Never echo received links or disclose other aliases.
fn peer_link(home: &Path, id: &str) -> String {
    let machine_id = machines::health::machine_id(home);
    let link = match super::call_local(home, Request::Machine(MachineReq::Links)) {
        Ok(Reply::Links { links, .. }) => links
            .into_iter()
            .find(|l| l.editable && l.to == id && l.alias.as_deref() != Some(id))
            .map(|mut l| {
                l.alias = None;
                l
            }),
        _ => None,
    };
    serde_json::json!({"type":"peer", "machine_id":machine_id, "link":link}).to_string()
}

fn answer_item(request: &Request) -> Option<&str> {
    match request {
        Request::Approval(ApprovalReq::Answer { item, .. })
        | Request::Approval(ApprovalReq::WindowAnswer { item, .. }) => Some(item),
        Request::Machine(MachineReq::Forwarded { request, .. }) => answer_item(request),
        _ => None,
    }
}
// `relay-answered/<item>` is created once (create_new), so two relays cannot both forward one answer.
fn claim(home: &Path, item: &str) -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::OpenOptionsExt;
    if item.is_empty()
        || item.len() > 80
        || !item.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("invalid decision id".into());
    }
    let dir = home.join("relay-answered");
    machines::private_dir(&dir)?;
    // shortcut: markers older than a day are swept on each answer; upgrade when the queue records answered ids itself.
    for entry in std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        if entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
            t.elapsed()
                .is_ok_and(|age| age > Duration::from_secs(86_400))
        }) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let path = dir.join(item);
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
    {
        Ok(_) => Ok(path),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let Reply::Snapshot { sessions, .. } =
                super::call_once(home, Request::Session(SessionReq::List))?
            else {
                return Err("unexpected list reply".into());
            };
            if sessions
                .iter()
                .any(|s| s.pending.iter().any(|d| d.id == item))
            {
                Ok(path)
            } else {
                Err(machines::ALREADY_ANSWERED.into())
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::{format_meta_confirmation, parse_relay_request};
    use nunchiro_core::api::{Request, SessionReq};
    use nunchiro_core::machines::meta::{Meta, MetaTarget};

    #[test]
    fn meta_confirmation_formats_this_mac_and_alias_with_role_and_cap() {
        let meta = |role: Option<&str>, max_workers| Meta {
            role_note: role.map(str::to_owned),
            max_workers,
        };
        let mbp = MetaTarget::Alias {
            alias: "mbp".into(),
        };
        assert_eq!(
            format_meta_confirmation(&MetaTarget::ThisMac, &meta(Some("orchestrator"), Some(4))),
            "This Mac  workers:4  orchestrator"
        );
        assert_eq!(
            format_meta_confirmation(&MetaTarget::ThisMac, &Meta::default()),
            "This Mac  workers:unlimited"
        );
        assert_eq!(
            format_meta_confirmation(&mbp, &meta(Some("heavy builds"), None)),
            "mbp  workers:unlimited  heavy builds"
        );
        assert_eq!(
            format_meta_confirmation(&mbp, &meta(None, Some(2))),
            "mbp  workers:2"
        );
    }

    #[test]
    fn relay_rejects_duplicate_keys_in_request_payload() {
        let v = env!("CARGO_PKG_VERSION");
        let ok = format!(r#"{{"version":"{v}","request":{{"op":"list"}}}}"#);
        assert!(matches!(
            parse_relay_request(ok.as_bytes()),
            Ok(Request::Session(SessionReq::List))
        ));
        let dup_op = format!(r#"{{"version":"{v}","request":{{"op":"list","op":"health"}}}}"#);
        assert!(parse_relay_request(dup_op.as_bytes()).is_err());
        let dup_nested = format!(
            r#"{{"version":"{v}","request":{{"op":"forwarded","caller":{{"id":"c","id":"x","project":"/p"}},"request":{{"op":"list"}}}}}}"#
        );
        assert!(parse_relay_request(dup_nested.as_bytes()).is_err());
    }
}
