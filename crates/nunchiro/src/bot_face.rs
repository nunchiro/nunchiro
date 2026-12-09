//! `nunchiro bot face propose`: inside a bot's session, proposes a custom portrait
//! (local image file or closed drawn words) as an owner approval card.
use nunchiro_core::api::Request;
use std::path::Path;

pub(crate) const USAGE: &str = "nunchiro bot face propose [bot] (<file> | --file <path> | --accent <word> --extra <word>) (inside a bot's session: proposes a custom portrait on a card)";

pub(crate) fn parse(args: &[String]) -> Result<Request, String> {
    let usage = || format!("usage: {USAGE}");
    if args.first().map(String::as_str) != Some("propose") {
        return Err(usage());
    }
    let rest = &args[1..];
    let mut positional: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut accent: Option<String> = None;
    let mut extra: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--file" => {
                let val = rest.get(i + 1).ok_or_else(usage)?;
                file = Some(val.clone());
                i += 2;
            }
            "--accent" => {
                let val = rest.get(i + 1).ok_or_else(usage)?;
                accent = Some(val.clone());
                i += 2;
            }
            "--extra" => {
                let val = rest.get(i + 1).ok_or_else(usage)?;
                extra = Some(val.clone());
                i += 2;
            }
            s if s.starts_with('-') => return Err(usage()),
            s => {
                positional.push(s.to_string());
                i += 1;
            }
        }
    }
    let bot = match positional.as_slice() {
        [] => String::new(),
        [only] if file.is_none() && accent.is_none() && extra.is_none() => {
            file = Some(only.clone());
            String::new()
        }
        [bot] => bot.clone(),
        [bot, path] if file.is_none() && accent.is_none() && extra.is_none() => {
            file = Some(path.clone());
            bot.clone()
        }
        _ => return Err(usage()),
    };
    let file = file.map(|raw| resolve_local_path(&raw));
    match (&file, &accent, &extra) {
        (Some(_), None, None) | (None, Some(_), Some(_)) => Ok(Request::BotFacePropose {
            bot,
            file,
            accent,
            extra,
        }),
        _ => Err(usage()),
    }
}

/// Resolves relative filesystem paths against cwd while leaving URLs untouched so core rejects them.
fn resolve_local_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("://")
        || trimmed.to_ascii_lowercase().starts_with("data:")
        || trimmed.to_ascii_lowercase().starts_with("javascript:")
        || trimmed.to_ascii_lowercase().starts_with("blob:")
    {
        return trimmed.to_string();
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        trimmed.to_string()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(p).to_string_lossy().into_owned()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_and_drawn_forms() {
        let req = parse(&[
            "propose".into(),
            "scout".into(),
            "--file".into(),
            "/tmp/a.png".into(),
        ])
        .unwrap();
        assert!(matches!(
            req,
            Request::BotFacePropose {
                bot,
                file: Some(f),
                accent: None,
                extra: None,
            } if bot == "scout" && f == "/tmp/a.png"
        ));

        let req = parse(&[
            "propose".into(),
            "scout".into(),
            "--accent".into(),
            "sky".into(),
            "--extra".into(),
            "glasses".into(),
        ])
        .unwrap();
        assert!(matches!(
            req,
            Request::BotFacePropose {
                bot,
                file: None,
                accent: Some(a),
                extra: Some(e),
            } if bot == "scout" && a == "sky" && e == "glasses"
        ));

        // URL is preserved verbatim so core refuses it cleanly.
        let req = parse(&[
            "propose".into(),
            "scout".into(),
            "--file".into(),
            "https://example.com/a.png".into(),
        ])
        .unwrap();
        assert!(matches!(
            req,
            Request::BotFacePropose {
                file: Some(f),
                ..
            } if f == "https://example.com/a.png"
        ));
    }
}
