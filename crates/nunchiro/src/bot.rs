//! `nunchiro bot`: offer a bot, list starter templates, stage an install or inert import card, or export a bot.
use super::{call, ensure_core};
use nunchiro_core::api::{Reply, Request};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
nunchiro bot templates [--json]
nunchiro bot install <key-or-dir> [--project <dir>] [--json]
nunchiro bot import <dir> [--project <dir>] [--json]
nunchiro bot export <bot> <out-dir> [--with-memory]
nunchiro bot offer \"<name>\" --job \"<one sentence>\" --why \"<what you counted>\"";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = || format!("usage:\n{USAGE}");
    let Some((verb, rest)) = args.split_first() else {
        return Err(usage());
    };
    match verb.as_str() {
        "templates" => run_templates(home, rest, &usage()),
        "install" => run_install(home, rest, &usage(), false),
        "import" => run_install(home, rest, &usage(), true),
        "export" => run_export(home, rest, &usage()),
        "offer" => run_offer(home, rest, &usage()),
        _ => Err(usage()),
    }
}

fn run_templates(home: &Path, args: &[String], usage: &str) -> Result<(), String> {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => return Err(usage.into()),
    };
    ensure_core(home)?;
    let Reply::BotTemplates { templates } = call(home, Request::BotTemplates)? else {
        return Err("unexpected reply to bot templates".into());
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&templates).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    for t in templates {
        let group = serde_json::to_value(t.group)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let grants = format_grants(&t.details.grants);
        if grants.is_empty() {
            println!("{:<16} {:<10} {} — {}", t.key, group, t.name, t.description);
        } else {
            println!(
                "{:<16} {:<10} {} — {} [grants: {grants}]",
                t.key, group, t.name, t.description
            );
        }
    }
    Ok(())
}

fn resolve_cli_target(target: &str, force_path: bool) -> String {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return target.to_string();
    }
    if !force_path && nunchiro_core::templates::catalog::get(trimmed).is_some() {
        return target.to_string();
    }
    let path = Path::new(trimmed);
    let looks_like_path = force_path
        || path.is_absolute()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains(std::path::MAIN_SEPARATOR)
        || path.exists();
    if looks_like_path && let Ok(abs) = std::path::absolute(path) {
        return abs.to_string_lossy().into_owned();
    }
    target.to_string()
}

fn run_install(home: &Path, args: &[String], usage: &str, import: bool) -> Result<(), String> {
    let Some((target, rest)) = args.split_first() else {
        return Err(usage.into());
    };
    if target.starts_with('-') {
        return Err(usage.into());
    }
    let mut place: Option<PathBuf> = None;
    let mut json = false;
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--project" => {
                let Some(dir) = words.next() else {
                    return Err(usage.into());
                };
                let p = Path::new(dir);
                place = Some(std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
            }
            "--json" => json = true,
            _ => return Err(usage.into()),
        }
    }
    ensure_core(home)?;
    let resolved_target = resolve_cli_target(target, import);
    let reply = call(
        home,
        Request::BotTemplateInstall {
            target: Some(resolved_target.clone()),
            place,
            item: None,
            parts: None,
            confirmed: false,
            import,
            review_all: false,
        },
    )?;
    let Reply::BotTemplateInstall {
        item,
        hash,
        dropped,
        ..
    } = reply
    else {
        return Err("unexpected reply to bot install".into());
    };
    if json {
        if import {
            println!(
                "{}",
                serde_json::json!({
                    "item": item,
                    "hash": hash,
                    "installed": false,
                    "imported": true,
                    "dropped": dropped,
                })
            );
        } else {
            println!(
                "{}",
                serde_json::json!({ "item": item, "hash": hash, "installed": false })
            );
        }
    } else if import {
        println!(
            "Import card staged ({item}, hash {}). Nothing is written until you review and approve it on the card in Decisions.",
            &hash[..hash.len().min(12)]
        );
        if !dropped.is_empty() {
            println!("Dropped (not read): {}", dropped.join(", "));
        }
    } else {
        println!(
            "Install card staged ({item}, hash {}). Nothing is written until you approve it on the card in Decisions.",
            &hash[..hash.len().min(12)]
        );
        if let Some(grants) = nunchiro_core::templates::preview_grants(&resolved_target) {
            let summary = format_grants(&grants);
            if !summary.is_empty() {
                println!("Requested grants: {summary}");
            }
        }
    }
    Ok(())
}

fn format_grants(g: &nunchiro_core::templates::GrantsSpec) -> String {
    let mut parts = Vec::new();
    if g.home_connectors {
        parts.push("home_connectors".to_string());
    }
    if !g.mcp.is_empty() {
        parts.push(format!("mcp={}", g.mcp.join(",")));
    }
    if let Some(nm) = g.native_mcp {
        let label = match nm {
            nunchiro_core::api::NativeMcp::Inherit => "inherit",
            nunchiro_core::api::NativeMcp::Off => "off",
        };
        parts.push(format!("native_mcp={label}"));
    }
    parts.join(", ")
}

fn run_export(home: &Path, args: &[String], usage: &str) -> Result<(), String> {
    let [bot, out_dir, rest @ ..] = args else {
        return Err(usage.into());
    };
    if bot.starts_with('-') || out_dir.starts_with('-') {
        return Err(usage.into());
    }
    let with_memory = match rest {
        [] => false,
        [flag] if flag == "--with-memory" => true,
        _ => return Err(usage.into()),
    };
    let out_path = Path::new(out_dir);
    let abs_out = std::path::absolute(out_path).unwrap_or_else(|_| out_path.to_path_buf());
    ensure_core(home)?;
    let reply = call(
        home,
        Request::BotExport {
            bot: bot.clone(),
            out_dir: abs_out,
            with_memory,
        },
    )?;
    let Reply::BotExport {
        name,
        out_dir,
        files,
        ..
    } = reply
    else {
        return Err("unexpected reply to bot export".into());
    };
    println!(
        "Exported {name} to {} ({}).",
        out_dir.display(),
        files.join(", ")
    );
    Ok(())
}

fn run_offer(home: &Path, args: &[String], usage: &str) -> Result<(), String> {
    let [name, rest @ ..] = args else {
        return Err(usage.into());
    };
    let (mut job, mut why) = (None, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match (word.as_str(), words.next()) {
            ("--job", Some(value)) => job = Some(value.clone()),
            ("--why", Some(value)) => why = Some(value.clone()),
            _ => return Err(usage.into()),
        }
    }
    let (Some(job), Some(why)) = (job, why) else {
        return Err(usage.into());
    };
    ensure_core(home)?;
    call(
        home,
        Request::BotOffer {
            name: name.clone(),
            job,
            why,
        },
    )?;
    println!(
        "The user is asked on a card. Nothing is made before their yes; go on with your work."
    );
    Ok(())
}
