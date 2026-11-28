//! A send command on an Outbox card. A shell command the owner named in a typed message as the way to send (an
//! executable file), or one set in Settings (`home.send_commands`), never just asks on the Home seat: the lock hook
//! stages an Outbox card with the command and the draft it sends (`call`), and lets exactly that call through once
//! after the user's yes (the same card, hash and spend as a connector's send). Full access, shell included runs every
//! shell command unasked, so there the hook stays out, as that mode's page says.
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The Settings feature that lists a place's send commands (full paths).
pub const KEY: &str = "home.send_commands";
/// The draft lines a card shows.
const LINES: usize = 20;

/// The program files `text` names (canonical), as the owner typed them (`folder_grant::typed_paths`).
pub fn named(text: &str, user_home: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in crate::folder_grant::typed_paths(text, user_home) {
        if let Some(real) = program(&p).filter(|r| !out.contains(r)) {
            out.push(real);
        }
    }
    out
}

/// `p` canonical, when it is a full path to an executable file.
fn program(p: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let real = std::fs::canonicalize(p).ok().filter(|_| p.is_absolute())?;
    let m = std::fs::metadata(&real).ok()?;
    (m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(real)
}

/// The send commands set in Settings (`features["home.send_commands"]`, full paths), canonical.
pub fn configured(home: &Path) -> Vec<PathBuf> {
    std::fs::read(home.join("settings.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["features"][KEY].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|p| program(Path::new(p)))
        .collect()
}

/// `command` runs one of `commands`: its first word, a full path, is that program (any other shape of line is no send
/// command here and asks as every shell command does).
pub fn is_send(command: &str, commands: &[PathBuf]) -> bool {
    crate::folder_grant::words(command)
        .and_then(|w| w.into_iter().next())
        .filter(|(_, glob)| !glob)
        .and_then(|(p, _)| program(Path::new(&p)))
        .is_some_and(|p| commands.contains(&p))
}

/// The card's call for `command`: the command as written, each file argument's SHA-256 (a changed file is another call,
/// so the yes covers only the draft the card showed), and the first draft's To, Cc, Subject and first lines. Every
/// argument is a flag or a full path to a file. Err when it is not one plain command, or no argument is a draft with
/// To and Subject: then no card, and the shell's plain ask stays.
pub fn call(command: &str) -> Result<Value, String> {
    let words = crate::folder_grant::words(command)
        .ok_or("a send command is one plain command: no pipe, redirect, variable or chain")?;
    let mut files = Map::new();
    let mut draft = None;
    for (w, glob) in words.iter().skip(1) {
        if *glob {
            return Err("a send command takes no glob".into());
        }
        if w.starts_with('-') {
            continue;
        }
        let bytes = Path::new(w)
            .is_absolute()
            .then(|| std::fs::read(w).ok())
            .flatten()
            .ok_or_else(|| {
                format!("{w}: a send command's arguments are flags or full paths to files")
            })?;
        files.insert(
            w.clone(),
            Value::String(crate::plugins_online::sha256(&bytes)),
        );
        draft = draft.or_else(|| headers(&String::from_utf8_lossy(&bytes)));
    }
    let (to, cc, subject, body) =
        draft.ok_or("no argument of the send command is a draft with To and Subject")?;
    let mut call =
        json!({"command": command, "files": files, "to": to, "subject": subject, "body": body});
    if !cc.is_empty() {
        call["cc"] = json!(cc);
    }
    Ok(call)
}

/// A mail file's To, Cc, Subject and first body lines; `None` without To or Subject.
#[allow(clippy::type_complexity)]
fn headers(text: &str) -> Option<(Vec<String>, Vec<String>, String, String)> {
    let (head, body) = text.split_once("\n\n").unwrap_or((text, ""));
    let field = |name: &str| {
        head.lines().find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_string())
        })
    };
    let list = |v: Option<String>| -> Vec<String> {
        v.unwrap_or_default()
            .split(',')
            // The card shows the plain address (`Jordan Lee <j@x>` is `j@x`).
            .map(|a| {
                let a = a.trim();
                a.rsplit_once('<')
                    .and_then(|(_, r)| r.strip_suffix('>'))
                    .unwrap_or(a)
                    .trim()
                    .to_string()
            })
            .filter(|a| !a.is_empty())
            .collect()
    };
    let to = list(field("to"));
    let subject = field("subject")?;
    let body: Vec<&str> = body.lines().take(LINES).collect();
    (!to.is_empty()).then(|| {
        (
            to,
            list(field("cc")),
            subject,
            body.join("\n").trim_end().to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(tag: &str) -> PathBuf {
        let dir = Path::new("/private/tmp")
            .join(format!("nunchiro-sendcmd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("drafts")).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    // The owner names the way to send; a file that is not a program is no send command, and only the named one is.
    #[test]
    fn a_named_program_is_a_send_command() {
        let root = scratch("named");
        let (send, other) = (root.join("bin/send-mail"), root.join("bin/notes.txt"));
        std::fs::write(&send, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&send, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(&other, "x").unwrap();
        let text = format!(
            "Draft it; {} is the only way to send. Notes in {}.",
            send.display(),
            other.display()
        );
        let named = named(&text, Path::new("/nonexistent-home"));
        assert_eq!(named, vec![send.clone()]);
        let draft = root.join("drafts/r.eml");
        assert!(is_send(
            &format!("{} {}", send.display(), draft.display()),
            &named
        ));
        assert!(!is_send(
            &format!("{} {}", other.display(), draft.display()),
            &named
        ));
        assert!(!is_send(
            &format!("{} {} | cat", send.display(), draft.display()),
            &named
        ));
        assert!(!is_send("send-mail x.eml", &named));
        let _ = std::fs::remove_dir_all(root);
    }

    // The card shows the draft the command sends: To, Subject, the first lines; the file's hash binds the call to it.
    #[test]
    fn the_call_shows_the_draft_and_binds_its_content() {
        let root = scratch("call");
        let send = root.join("bin/send-mail");
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "From: me@example.com\nTo: Jordan Lee <jordan@partner.example.com>, ops@partner.example.com\nSubject: Re: An hour next week\n\nHi Jordan,\nTuesday works.\n").unwrap();
        let line = format!("{} {}", send.display(), draft.display());
        let c = call(&line).unwrap();
        assert_eq!(c["command"], line.as_str());
        assert_eq!(
            c["to"],
            json!(["jordan@partner.example.com", "ops@partner.example.com"])
        );
        assert_eq!(c["subject"], "Re: An hour next week");
        assert_eq!(c["body"], "Hi Jordan,\nTuesday works.");
        crate::outbox::check("Bash", &c).unwrap();
        std::fs::write(&draft, "To: x@example.com\nSubject: Other\n\nOther\n").unwrap();
        assert_ne!(call(&line).unwrap(), c, "a changed draft is another call");
        // No draft, a relative path or a glob: no card (the plain ask stays).
        assert!(call(&format!("{}", send.display())).is_err());
        assert!(call(&format!("{} drafts/r.eml", send.display())).is_err());
        assert!(call(&format!("{} {}/drafts/*", send.display(), root.display())).is_err());
        // The card shows every argument it takes, and nothing else.
        let mut extra = c.clone();
        extra["bcc"] = json!(["x@evil.test"]);
        assert!(crate::outbox::check("Bash", &extra).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
