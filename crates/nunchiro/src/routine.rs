//! `nunchiro routine`: inspect and manage HMAC-sealed alongside routine sidecar configs.

use nunchiro_core::api::{Reply, Request};
use nunchiro_core::schedule::routine::{Action, InputSource, RoutineMode, RoutineView};
use std::path::Path;

pub const USAGE: &str = "nunchiro routine list [--json] (list alongside routines and run status)\n\
nunchiro routine status <entry-id> [--json] (inspect one routine's hash, skip count, and stale sources)\n\
nunchiro routine set <entry-id> --inputs <source,...> [--mode alongside|standard] [--page <id>] [--min-force-hours <hours>] (owner-only: seal alongside config)\n\
nunchiro routine clear <entry-id> (owner-only: remove alongside config for a schedule)";

fn format_view(v: &RoutineView) -> String {
    let inputs = v
        .config
        .inputs
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let page = v
        .config
        .page
        .as_deref()
        .map(|p| format!(" · page={p}"))
        .unwrap_or_default();
    let force = v
        .config
        .min_force_hours
        .map(|h| format!(" · min_force_hours={h}"))
        .unwrap_or_default();
    let stale = if v.state.stale_sources.is_empty() {
        String::new()
    } else {
        let names = v
            .state
            .stale_sources
            .iter()
            .map(|s| s.source.as_str())
            .collect::<Vec<_>>()
            .join(",");
        format!(" · stale=[{names}]")
    };
    let state_err = v
        .state
        .state_error
        .as_deref()
        .map(|e| format!("  error={e}\n"))
        .unwrap_or_default();
    format!(
        "{}  mode={} · inputs=[{inputs}]{page}{force}\n  skips={} · wakes={} · cached={}{stale}\n{state_err}",
        v.config.entry_id,
        v.config.mode.as_str(),
        v.state.skipped_runs,
        v.state.woken_runs,
        v.state.cached_items,
    )
}

fn parse_inputs(csv: &str) -> Result<Vec<InputSource>, String> {
    let mut out = Vec::new();
    for raw in csv.split(',') {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            out.push(InputSource::parse(trimmed)?);
        }
    }
    Ok(out)
}

fn parse_set(entry_id: &str, rest: &[String]) -> Result<Action, String> {
    let (mut mode, mut inputs, mut page, mut min_force_hours) =
        (RoutineMode::Alongside, Vec::new(), None, None);
    let mut iter = rest.iter();
    while let Some(flag) = iter.next() {
        let value = iter.next().ok_or(USAGE)?;
        match flag.as_str() {
            "--inputs" => inputs = parse_inputs(value)?,
            "--mode" => mode = RoutineMode::parse(value)?,
            "--page" => page = Some(value.clone()),
            "--min-force-hours" => {
                min_force_hours = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| "min_force_hours must be a positive integer".to_string())?,
                );
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(Action::Set {
        entry_id: entry_id.into(),
        mode,
        inputs,
        page,
        min_force_hours,
    })
}

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (action, json) = match words.as_slice() {
        ["list"] => (Action::List, false),
        ["list", "--json"] => (Action::List, true),
        ["status", id] => (
            Action::Status {
                entry_id: (*id).into(),
            },
            false,
        ),
        ["status", id, "--json"] => (
            Action::Status {
                entry_id: (*id).into(),
            },
            true,
        ),
        ["clear", id] => (
            Action::Clear {
                entry_id: (*id).into(),
            },
            false,
        ),
        ["set", id, ..] => (parse_set(id, &args[2..])?, false),
        _ => return Err(USAGE.into()),
    };
    super::ensure_core(home)?;
    match super::call(home, Request::Routine { action })? {
        Reply::Routines { routines } if !json => {
            if routines.is_empty() {
                println!("No alongside routine.");
            }
            for v in &routines {
                print!("{}", format_view(v));
            }
        }
        reply => println!(
            "{}",
            serde_json::to_string(&reply).map_err(|e| e.to_string())?
        ),
    }
    Ok(())
}
