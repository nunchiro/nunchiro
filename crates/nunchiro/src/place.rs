//! `nunchiro place explain`: read-only dry run of `place()` showing the decision and every candidate with its reasons.
use nunchiro_core::{
    api::{AgentKind, Reply, Request},
    machines::{
        place::{ExplainResult, PermissionMode, SeatClass, reason_sentence},
        policy::validate_needs,
    },
};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "nunchiro place explain --project DIR [--machine <m>|auto|local] [--needs x,y] [--mode manual|accept-edits|auto|full-access] [--class <class>] [--continues ID] [--json]";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["--help"] | [] => {
            println!("{USAGE}");
            Ok(())
        }
        ["explain", rest @ ..] => explain(home, rest),
        _ => Err(format!("usage: {USAGE}")),
    }
}

struct ExplainCli {
    project: Option<PathBuf>,
    machine: Option<String>,
    needs: Vec<String>,
    mode: Option<PermissionMode>,
    kind: Option<AgentKind>,
    continues: Option<String>,
    class: Option<SeatClass>,
    json: bool,
}

fn parse_explain_args(args: &[&str]) -> Result<ExplainCli, String> {
    let mut out = ExplainCli {
        project: None,
        machine: None,
        needs: Vec::new(),
        mode: None,
        kind: None,
        continues: None,
        class: None,
        json: false,
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i];
        match flag {
            "--json" => {
                out.json = true;
                i += 1;
            }
            "--project" | "--machine" | "--needs" | "--mode" | "--kind" | "--continues"
            | "--class" => {
                i += 1;
                let val = *args
                    .get(i)
                    .ok_or_else(|| format!("missing value for {flag}"))?;
                match flag {
                    "--project" => out.project = Some(PathBuf::from(val)),
                    "--machine" => out.machine = Some(val.to_string()),
                    "--needs" => {
                        for part in val.split(',') {
                            out.needs.push(part.trim().to_string());
                        }
                    }
                    "--mode" => out.mode = Some(PermissionMode::parse_cli(val)?),
                    "--kind" => {
                        out.kind = Some(match val.trim() {
                            "claude" => AgentKind::Claude,
                            "codex" => AgentKind::Codex,
                            "shell" => AgentKind::Shell,
                            "acp" => AgentKind::Acp,
                            other => {
                                return Err(format!(
                                    "invalid kind {other:?}; use claude, codex, shell, or acp"
                                ));
                            }
                        });
                    }
                    "--continues" => out.continues = Some(val.to_string()),
                    "--class" => out.class = Some(SeatClass::parse_cli(val)?),
                    _ => unreachable!(),
                }
                i += 1;
            }
            other => return Err(format!("unknown place explain option {other}")),
        }
    }
    out.needs = validate_needs(&out.needs)?;
    Ok(out)
}

fn print_human(explain: &ExplainResult) {
    if let Some(d) = &explain.decision {
        println!("Decision: {} (rule: {})", d.machine.as_label(), d.rule);
    } else if let Some(r) = &explain.refusal {
        println!("Refused: {}", r.format_wire());
    }
    for c in &explain.candidates {
        let name = c.machine.as_label();
        let used = c
            .active
            .unwrap_or(0)
            .saturating_add(c.starting.unwrap_or(0));
        let load = match c.owner_max {
            Some(cap) => format!("{used}/{cap}"),
            None => format!("{used}/auto"),
        };
        if c.eligible {
            let tier = match c.tier {
                0 => "prefer",
                1 => "normal",
                2 => "avoid",
                _ => "off",
            };
            let notes: Vec<&str> = c
                .applied_conditions
                .iter()
                .chain(&c.demoted_by)
                .map(String::as_str)
                .collect();
            if notes.is_empty() {
                println!("  {name}: ready ({tier}, workers {load})");
            } else {
                println!(
                    "  {name}: ready ({tier}, workers {load}; {})",
                    notes.join(", ")
                );
            }
        } else {
            let reasons: Vec<String> = c
                .blocked_by
                .iter()
                .map(|code| format!("{code}: {}", reason_sentence(code)))
                .collect();
            println!(
                "  {name}: blocked (workers {load}) — {}",
                reasons.join("; ")
            );
        }
    }
}

fn explain(home: &Path, args: &[&str]) -> Result<(), String> {
    let parsed = parse_explain_args(args)?;
    let project = match parsed.project {
        Some(p) => std::path::absolute(p).map_err(|e| e.to_string())?,
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    super::ensure_core(home)?;
    let reply = super::call_local(
        home,
        Request::Machine(nunchiro_core::api::MachineReq::PlaceExplain {
            project,
            machine: parsed.machine,
            needs: parsed.needs,
            mode: parsed.mode,
            kind: parsed.kind,
            continues: parsed.continues,
            class: parsed.class,
        }),
    )?;
    let Reply::PlaceExplain { explain } = reply else {
        return Err("unexpected place explain reply".into());
    };
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string(&explain).map_err(|e| e.to_string())?
        );
    } else {
        print_human(&explain);
    }
    Ok(())
}
