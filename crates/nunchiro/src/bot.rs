//! `nunchiro bot`: offer a bot, list starter templates, or stage a declarative template install card.
use super::{call, ensure_core};
use nunchiro_core::api::{Reply, Request};
use std::path::{Path, PathBuf};

pub const USAGE: &str = "\
nunchiro bot templates [--json]
nunchiro bot install <key-or-dir> [--project <dir>] [--json]
nunchiro bot offer \"<name>\" --job \"<one sentence>\" --why \"<what you counted>\"";

pub fn run(home: &Path, args: &[String]) -> Result<(), String> {
    let usage = || format!("usage:\n{USAGE}");
    let Some((verb, rest)) = args.split_first() else {
        return Err(usage());
    };
    match verb.as_str() {
        "templates" => run_templates(home, rest, &usage()),
        "install" => run_install(home, rest, &usage()),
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
        println!("{:<16} {:<10} {} — {}", t.key, group, t.name, t.description);
    }
    Ok(())
}

fn resolve_cli_target(target: &str) -> String {
    let trimmed = target.trim();
    if trimmed.is_empty() || nunchiro_core::templates::catalog::get(trimmed).is_some() {
        return target.to_string();
    }
    let path = Path::new(trimmed);
    let looks_like_path = path.is_absolute()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains(std::path::MAIN_SEPARATOR)
        || path.exists();
    if looks_like_path && let Ok(abs) = std::path::absolute(path) {
        return abs.to_string_lossy().into_owned();
    }
    target.to_string()
}

fn run_install(home: &Path, args: &[String], usage: &str) -> Result<(), String> {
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
    let reply = call(
        home,
        Request::BotTemplateInstall {
            target: Some(resolve_cli_target(target)),
            place,
            item: None,
            parts: None,
            confirmed: false,
            import: false,
            review_all: false,
        },
    )?;
    let Reply::BotTemplateInstall { item, hash, .. } = reply else {
        return Err("unexpected reply to bot install".into());
    };
    if json {
        println!(
            "{}",
            serde_json::json!({ "item": item, "hash": hash, "installed": false })
        );
    } else {
        println!(
            "Install card staged ({item}, hash {}). Nothing is written until you approve it on the card in Decisions.",
            &hash[..hash.len().min(12)]
        );
    }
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
