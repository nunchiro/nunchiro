//! `nunchiro life`: Layer 1 structured bridges (Calendar, Reminders, Notes, Shortcuts) and
//! `Nunchiro Hands.app` status & main-app TCC warning inspection.
use nunchiro_core::hands::{HandsReply, HandsReq};
use nunchiro_core::server;
use serde_json::{Value, json};
use std::path::Path;

pub const USAGE: &str = "nunchiro life status [--json] (helper status and main-app TCC warning check)\n\
nunchiro life calendar list|get|create|move [--from <ISO>] [--to <ISO>] [--calendar <name>] [--json] (read calendars or stage Exact-card calendar writes)\n\
nunchiro life reminders list|add|complete [--list <name>] [--include-completed] [--json] (read reminders or stage Exact-card reminder writes)\n\
nunchiro life notes search|read <query-or-id> [--limit <n>] [--json] (read-only Apple Notes via Nunchiro Hands)\n\
nunchiro life shortcut list|allow|revoke|allowlist|run [--sha256 <hex>] [--input <text>] [--json] (list, pin, revoke, or stage hash-pinned Shortcut runs)\n\
nunchiro life execute <effect-id> --op <op> --args '<JSON>' [--json] (execute an approved Layer 1 write permit)\n\
nunchiro life reconcile <effect-id> --applied|--refused [--json] (owner-only: reconcile an unknown effect)";

/// Pure CLI argument parser returning `(HandsReq, json_output)`.
pub fn parse(args: &[String]) -> Result<(HandsReq, bool), String> {
    let mut json_out = false;
    let mut clean: Vec<String> = Vec::with_capacity(args.len());
    for a in args {
        if a == "--json" {
            json_out = true;
        } else {
            clean.push(a.clone());
        }
    }
    let req = match clean.first().map(String::as_str) {
        Some("status") if clean.len() == 1 => HandsReq::Status,
        Some("calendar") => parse_calendar(&clean[1..])?,
        Some("reminders") => parse_reminders(&clean[1..])?,
        Some("notes") => parse_notes(&clean[1..])?,
        Some("shortcut") => parse_shortcut(&clean[1..])?,
        Some("execute") => parse_execute(&clean[1..])?,
        Some("reconcile") => parse_reconcile(&clean[1..])?,
        _ => return Err(USAGE.into()),
    };
    Ok((req, json_out))
}

fn parse_calendar(args: &[String]) -> Result<HandsReq, String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let (mut from, mut to, mut calendar) = (None, None, None);
            let mut it = args[1..].iter();
            while let Some(f) = it.next() {
                let v = it.next().ok_or(USAGE)?.clone();
                match f.as_str() {
                    "--from" => from = Some(v),
                    "--to" => to = Some(v),
                    "--calendar" => calendar = Some(v),
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(HandsReq::CalendarList { from, to, calendar })
        }
        Some("get") => {
            let event_id = args.get(1).ok_or(USAGE)?.clone();
            let mut calendar = None;
            let mut it = args[2..].iter();
            while let Some(f) = it.next() {
                let v = it.next().ok_or(USAGE)?.clone();
                match f.as_str() {
                    "--calendar" => calendar = Some(v),
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(HandsReq::CalendarGet { event_id, calendar })
        }
        Some("create") => parse_calendar_create(&args[1..]),
        Some("move") => parse_calendar_move(&args[1..]),
        _ => Err(USAGE.into()),
    }
}

fn parse_calendar_create(args: &[String]) -> Result<HandsReq, String> {
    let (mut summary, mut start, mut end, mut desc, mut loc, mut cal, mut source) =
        (None, None, None, None, None, None, None);
    let mut it = args.iter();
    while let Some(f) = it.next() {
        let v = it.next().ok_or(USAGE)?.clone();
        match f.as_str() {
            "--summary" => summary = Some(v),
            "--start" => start = Some(v),
            "--end" => end = Some(v),
            "--description" => desc = Some(v),
            "--location" => loc = Some(v),
            "--calendar" => cal = Some(v),
            "--source" => source = Some(v),
            _ => return Err(USAGE.into()),
        }
    }
    let mut map = serde_json::Map::new();
    map.insert("summary".into(), Value::String(summary.ok_or(USAGE)?));
    map.insert("startTime".into(), Value::String(start.ok_or(USAGE)?));
    map.insert("endTime".into(), Value::String(end.ok_or(USAGE)?));
    if let Some(d) = desc {
        map.insert("description".into(), Value::String(d));
    }
    if let Some(l) = loc {
        map.insert("location".into(), Value::String(l));
    }
    if let Some(c) = cal {
        map.insert("calendar".into(), Value::String(c));
    }
    Ok(HandsReq::BridgeStage {
        op: "calendar_create".into(),
        args: Value::Object(map),
        source,
    })
}

fn parse_calendar_move(args: &[String]) -> Result<HandsReq, String> {
    let event_id = args.first().ok_or(USAGE)?.clone();
    let (mut start, mut end, mut cal, mut source) = (None, None, None, None);
    let mut it = args[1..].iter();
    while let Some(f) = it.next() {
        let v = it.next().ok_or(USAGE)?.clone();
        match f.as_str() {
            "--start" => start = Some(v),
            "--end" => end = Some(v),
            "--calendar" => cal = Some(v),
            "--source" => source = Some(v),
            _ => return Err(USAGE.into()),
        }
    }
    let mut map = serde_json::Map::new();
    map.insert("event_id".into(), Value::String(event_id));
    map.insert("startTime".into(), Value::String(start.ok_or(USAGE)?));
    map.insert("endTime".into(), Value::String(end.ok_or(USAGE)?));
    if let Some(c) = cal {
        map.insert("calendar".into(), Value::String(c));
    }
    Ok(HandsReq::BridgeStage {
        op: "calendar_move".into(),
        args: Value::Object(map),
        source,
    })
}

fn parse_reminders(args: &[String]) -> Result<HandsReq, String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let (mut list, mut include_completed) = (None, false);
            let mut it = args[1..].iter();
            while let Some(f) = it.next() {
                match f.as_str() {
                    "--list" => list = Some(it.next().ok_or(USAGE)?.clone()),
                    "--include-completed" => include_completed = true,
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(HandsReq::RemindersList {
                list,
                include_completed,
            })
        }
        Some("add") => {
            let (mut title, mut due, mut notes, mut list, mut source) =
                (None, None, None, None, None);
            let mut it = args[1..].iter();
            while let Some(f) = it.next() {
                let v = it.next().ok_or(USAGE)?.clone();
                match f.as_str() {
                    "--title" => title = Some(v),
                    "--due" => due = Some(v),
                    "--notes" => notes = Some(v),
                    "--list" => list = Some(v),
                    "--source" => source = Some(v),
                    _ => return Err(USAGE.into()),
                }
            }
            let mut map = serde_json::Map::new();
            map.insert("title".into(), Value::String(title.ok_or(USAGE)?));
            if let Some(d) = due {
                map.insert("due".into(), Value::String(d));
            }
            if let Some(n) = notes {
                map.insert("notes".into(), Value::String(n));
            }
            if let Some(l) = list {
                map.insert("list".into(), Value::String(l));
            }
            Ok(HandsReq::BridgeStage {
                op: "reminder_add".into(),
                args: Value::Object(map),
                source,
            })
        }
        Some("complete") => {
            let reminder_id = args.get(1).ok_or(USAGE)?.clone();
            let (mut title, mut list, mut source) = (None, None, None);
            let mut it = args[2..].iter();
            while let Some(f) = it.next() {
                let v = it.next().ok_or(USAGE)?.clone();
                match f.as_str() {
                    "--title" => title = Some(v),
                    "--list" => list = Some(v),
                    "--source" => source = Some(v),
                    _ => return Err(USAGE.into()),
                }
            }
            let mut map = serde_json::Map::new();
            map.insert("reminder_id".into(), Value::String(reminder_id));
            if let Some(t) = title {
                map.insert("title".into(), Value::String(t));
            }
            if let Some(l) = list {
                map.insert("list".into(), Value::String(l));
            }
            Ok(HandsReq::BridgeStage {
                op: "reminder_complete".into(),
                args: Value::Object(map),
                source,
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn parse_notes(args: &[String]) -> Result<HandsReq, String> {
    match args.first().map(String::as_str) {
        Some("search") => {
            let query = args.get(1).ok_or(USAGE)?.clone();
            let mut limit = None;
            let mut it = args[2..].iter();
            while let Some(f) = it.next() {
                match f.as_str() {
                    "--limit" => {
                        let raw = it.next().ok_or(USAGE)?;
                        limit = Some(raw.parse::<u32>().map_err(|_| USAGE.to_string())?);
                    }
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(HandsReq::NotesSearch { query, limit })
        }
        Some("read") if args.len() == 2 => Ok(HandsReq::NotesRead {
            note_id: args[1].clone(),
        }),
        _ => Err(USAGE.into()),
    }
}

fn parse_shortcut(args: &[String]) -> Result<HandsReq, String> {
    match args.first().map(String::as_str) {
        Some("list") if args.len() == 1 => Ok(HandsReq::ShortcutList),
        Some("allowlist") if args.len() == 1 => Ok(HandsReq::ShortcutAllowlist),
        Some("allow") => {
            let name = args.get(1).ok_or(USAGE)?.clone();
            let mut sha = None;
            let mut it = args[2..].iter();
            while let Some(f) = it.next() {
                match f.as_str() {
                    "--sha256" => sha = Some(it.next().ok_or(USAGE)?.clone()),
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(HandsReq::ShortcutAllow {
                name,
                content_sha256: sha.ok_or(USAGE)?,
            })
        }
        Some("revoke") if args.len() == 2 => Ok(HandsReq::ShortcutRevoke {
            name: args[1].clone(),
        }),
        Some("run") => {
            let name = args.get(1).ok_or(USAGE)?.clone();
            let (mut sha, mut input, mut source) = (None, None, None);
            let mut it = args[2..].iter();
            while let Some(f) = it.next() {
                let v = it.next().ok_or(USAGE)?.clone();
                match f.as_str() {
                    "--sha256" => sha = Some(v),
                    "--input" => input = Some(v),
                    "--source" => source = Some(v),
                    _ => return Err(USAGE.into()),
                }
            }
            let mut map = serde_json::Map::new();
            map.insert("name".into(), Value::String(name));
            map.insert("content_sha256".into(), Value::String(sha.ok_or(USAGE)?));
            if let Some(i) = input {
                map.insert("input".into(), Value::String(i));
            }
            Ok(HandsReq::BridgeStage {
                op: "shortcut_run".into(),
                args: Value::Object(map),
                source,
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn parse_execute(args: &[String]) -> Result<HandsReq, String> {
    let effect_id = args.first().ok_or(USAGE)?.clone();
    let (mut op, mut raw_args) = (None, None);
    let mut it = args[1..].iter();
    while let Some(f) = it.next() {
        let v = it.next().ok_or(USAGE)?.clone();
        match f.as_str() {
            "--op" => op = Some(v),
            "--args" => raw_args = Some(v),
            _ => return Err(USAGE.into()),
        }
    }
    let parsed_args: Value = serde_json::from_str(&raw_args.ok_or(USAGE)?)
        .map_err(|e| format!("--args is not JSON: {e}"))?;
    Ok(HandsReq::BridgeExecute {
        effect_id,
        op: op.ok_or(USAGE)?,
        args: parsed_args,
    })
}

fn parse_reconcile(args: &[String]) -> Result<HandsReq, String> {
    let effect_id = args.first().ok_or(USAGE)?.clone();
    let applied = match args.get(1).map(String::as_str) {
        Some("--applied") if args.len() == 2 => true,
        Some("--refused") if args.len() == 2 => false,
        _ => return Err(USAGE.into()),
    };
    Ok(HandsReq::BridgeReconcile { effect_id, applied })
}

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let (req, json_out) = parse(args)?;
    super::ensure_core(home)?;
    if matches!(req, HandsReq::Status) {
        let status = server::call_hands(home, HandsReq::Status)?;
        let tcc = server::call_hands(home, HandsReq::TccCheck)?;
        if json_out {
            println!(
                "{}",
                serde_json::to_string(&json!({ "status": status, "tcc": tcc }))
                    .map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        if let HandsReply::Status {
            available,
            helper_version,
            granted_apps,
        } = status
        {
            let ver = helper_version.as_deref().unwrap_or("offline");
            println!(
                "hands helper: {} ({ver}) · granted: [{}]",
                if available { "online" } else { "offline" },
                granted_apps.join(", ")
            );
        }
        if let HandsReply::TccCheck {
            warning,
            held,
            grants,
        } = tcc
        {
            let unchecked: Vec<&str> = grants
                .get("unchecked")
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if warning {
                println!(
                    "WARNING: main app holds macOS permissions [{}] — revoke them from Nunchiro.app",
                    held.join(", ")
                );
            } else if !unchecked.is_empty() {
                println!(
                    "main app TCC isolation: clean for checked apps (unchecked while not running: [{}])",
                    unchecked.join(", ")
                );
            } else {
                println!("main app TCC isolation: clean (0 forbidden grants held)");
            }
        }
        return Ok(());
    }
    let reply = server::call_hands(home, req)?;
    if json_out {
        println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    match reply {
        HandsReply::BridgeStaged {
            card_id,
            effect_id,
            op,
            ..
        } => println!(
            "Staged {op} as card {card_id} (effect {effect_id}). Nothing ran before the owner's yes."
        ),
        other => println!(
            "{}",
            serde_json::to_string(&other).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}
