//! A command card's reading (`outbox::bound`, `nunchiro outbox stage --command`): what the card shows and binds for a
//! command line (`call`), and the send commands the owner named (in a typed message, or in Settings as
//! `home.send_commands`), which the seat's lock hook lets run only as their spent card (`sent_by`, `other_spelling`).
//! Full access, shell included runs every shell command unasked, so there the hook stays out, as that mode's page says.
//!
//! What the card cannot show is not staged: the card shows the command line and every file it names whole (the
//! program first, the one draft read as a mail), and binds them by their hashes. Not shown or bound: configuration the
//! program reads by itself (`~/.mailrc`, `~/.msmtprc`, a script it sources). Name only a program whose configuration
//! the seat cannot write.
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

/// The folders a Home seat can write, which the send-command check refuses a program in: its start folder (`start`, or
/// the Home team folder for a seat with none kept), the core's artifact folders (each run's `--add-dir`,
/// `sessions::spawn`), and the folders granted in this run.
pub fn seat_folders(home: &Path, start: Option<&Path>, granted: &[PathBuf]) -> Vec<PathBuf> {
    let start = start.map_or_else(|| crate::team::Team::open(home).home(), Path::to_path_buf);
    [start, home.join("artifacts")]
        .into_iter()
        .chain(granted.iter().cloned())
        .collect()
}

/// The system folders where a package manager links a program (Homebrew's `bin/msmtp -> ../Cellar/...`): a program
/// named by such a link is taken, bound by its resolved file.
const SYSTEM_BIN: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];

/// The folder of `writable` (the seat's start folder and its granted folders) that `path` is in, if any.
pub fn writable<'a>(path: &Path, writable: &'a [PathBuf]) -> Option<&'a Path> {
    writable.iter().map(PathBuf::as_path).find(|d| {
        path.starts_with(d) || std::fs::canonicalize(d).is_ok_and(|c| path.starts_with(c))
    })
}

/// `path` is a symbolic link, or goes through one inside a folder the seat can write: what it names could change.
fn linked(path: &Path, folders: &[PathBuf]) -> bool {
    let link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    link(path)
        || path
            .ancestors()
            .skip(1)
            .any(|a| writable(a, folders).is_some() && link(a))
}

/// Text that may be a message (a header-like line among its first 20, or a leading mbox `From ` line): it must be the
/// one draft, read whole, so a second message never rides as a plain file.
fn message_like(text: &str) -> bool {
    let header = |l: &str| {
        let l = l.trim_start();
        let name = l
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(l.len());
        l.starts_with(|c: char| c.is_ascii_alphabetic()) && l[name..].trim_start().starts_with(':')
    };
    text.trim_start().starts_with("From ") || text.lines().take(20).any(header)
}

/// A regular file of at most `outbox::FILE_MAX` bytes (the size checked before the read), read whole: its SHA-256 and
/// its text, which must be UTF-8 with no hidden character, as the card shows it.
fn read_text(path: &str) -> Result<(String, String), String> {
    use std::io::Read;
    let max = crate::outbox::FILE_MAX;
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!(
            "{path} is not a regular file: a command card names the program and the files it uses"
        ));
    }
    if meta.len() > max {
        return Err(format!(
            "{path} is larger than {} KB, more than a card shows",
            max / 1024
        ));
    }
    let mut bytes = vec![];
    std::fs::File::open(path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() as u64 > max {
        return Err(format!("{path} grew while it was read"));
    }
    let sha = crate::plugins_online::sha256(&bytes);
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("{path} is not text, so the card cannot show it"))?;
    Ok((sha, crate::outbox::file_text(path, text)?))
}

/// A flag's value that is a list of plain addresses (`a@x,b@y`), each as the card takes it.
fn address_list(v: &str) -> Option<Vec<String>> {
    v.split(',')
        .map(|a| crate::outbox::address(a.trim()).ok())
        .collect()
}

/// The card's recipient row a flag's addresses go in, by the flag's name; only these flags carry recipients (any other
/// flag's value is judged as a value, so `--attach=x@partner.pdf` is no recipient).
fn row_of(flag: &str) -> Option<&'static str> {
    Some(
        match flag.trim_start_matches('-').to_ascii_lowercase().as_str() {
            "to" => "to",
            "cc" => "cc",
            "bcc" => "bcc",
            "from" => "from",
            "reply-to" | "replyto" => "replyTo",
            _ => return None,
        },
    )
}

/// A flag's value that names a path (a `/`, a file extension outside an address, or a path that exists from `cwd`).
fn path_like(v: &str, cwd: Option<&Path>) -> bool {
    let ext = v.rsplit_once('.').is_some_and(|(_, e)| {
        (1..=5).contains(&e.len())
            && e.chars().all(|c| c.is_ascii_alphanumeric())
            && e.chars().any(|c| c.is_ascii_alphabetic())
    });
    v.contains('/')
        || ext
        || (!v.is_empty() && cwd.is_some_and(|d| std::fs::symlink_metadata(d.join(v)).is_ok()))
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

/// The card's call for the command line `command` (`outbox::command_words`): the line as run, and every file it names
/// read whole (`read_text`), the program first: each with its SHA-256 and text, the one that may be a message as the
/// draft, whose To, Cc, Bcc, From, Reply-To, Subject and other headers go on the card's rows with the addresses in its
/// flags. A changed program or file is another call, so the yes covers only what the card showed. `cwd`: where the
/// shell runs it (a flag's relative path is found from there); `folders`: the folders the seat can write
/// (`seat_folders`). Err, and no card, when the card could not show all of it: a program or file the seat can change
/// (in those folders, or a symbolic link but a program's system-folder link); a short flag with an attached value; a
/// flag's list that is not plain addresses; a flag with a path other than `--name=/full/path/to/a/file`; a file that
/// is not text; two files that may be messages; a draft that does not read cleanly, picks recipients in a routing
/// header, or is too long to show whole.
pub fn call(command: &str, cwd: Option<&Path>, folders: &[PathBuf]) -> Result<Value, String> {
    call_in(command, cwd, folders, &SYSTEM_BIN)
}
/// `call`, with the system folders a program's link may sit in.
fn call_in(
    command: &str,
    cwd: Option<&Path>,
    folders: &[PathBuf],
    system_bin: &[&str],
) -> Result<Value, String> {
    let words = crate::outbox::command_words(command)?;
    let first = words[0];
    let program = program(Path::new(first)).ok_or_else(|| {
        format!("{first}: a command card's first word is the program, an executable file")
    })?;
    // A package manager's link in a system folder names its program; any other link could be changed after the card.
    let system = Path::new(first)
        .parent()
        .is_some_and(|d| system_bin.iter().any(|s| d == Path::new(s)));
    let link = Path::new(first) != program;
    if link
        && !(system && std::fs::symlink_metadata(first).is_ok_and(|m| m.file_type().is_symlink()))
    {
        return Err(format!(
            "{first} is a symbolic link: name the program itself"
        ));
    }
    if let Some(dir) = writable(&program, folders) {
        return Err(format!(
            "this send command sits in {}, a folder this conversation can write, so it cannot send through a card; the user can name one kept outside the folders you work in",
            dir.display()
        ));
    }
    let (sha, text) = read_text(&program.to_string_lossy())?;
    let mut prog = json!({"path": first, "sha256": sha, "text": text});
    if link {
        prog["target"] = program.display().to_string().into();
    }
    let mut files = vec![prog];
    let mut draft: Option<Value> = None;
    let mut recipients: Vec<(&str, Vec<String>)> = vec![];
    for w in words.iter().skip(1) {
        let path = if !w.starts_with('-') {
            *w
        } else {
            // A short flag's attached value (`-aREADME`, `-a/x`) is a value the card cannot read as anything.
            if !w.starts_with("--") && w.chars().count() > 2 {
                return Err(format!(
                    "{w}: a short flag takes no attached value; write --name=value"
                ));
            }
            // A value that names a file from the shell's folder is that file, unseen unless bound by its full path.
            if let Some((_, v)) = w.split_once('=')
                && !Path::new(v).is_absolute()
                && cwd
                    .is_some_and(|d| !v.is_empty() && std::fs::symlink_metadata(d.join(v)).is_ok())
            {
                return Err(format!(
                    "{w}: a flag's path must be --name=/full/path/to/a/file"
                ));
            }
            // Addresses in a recipient flag are recipients: they go in the card's rows, as the draft's do.
            if let Some((name, v)) = w.split_once('=')
                && let Some(row) = row_of(name)
                && let Some(list) = address_list(v)
            {
                recipients.push((row, list));
                continue;
            }
            if w.split_once('=').is_some_and(|(_, v)| v.contains(',')) {
                return Err(format!("{w}: a flag's list is plain addresses only"));
            }
            // Only `--name=/full/path/to/a/file` carries a path the card lists; any other path in a flag is unseen.
            match w.split_once('=') {
                Some((name, v))
                    if name.starts_with("--")
                        && Path::new(v).is_absolute()
                        && std::fs::symlink_metadata(v).is_ok_and(|m| m.is_file()) =>
                {
                    v
                }
                Some((_, v)) if path_like(v, cwd) => {
                    return Err(format!(
                        "{w}: a flag's path must be --name=/full/path/to/a/file"
                    ));
                }
                None if path_like(w.trim_start_matches('-'), cwd) => {
                    return Err(format!(
                        "{w}: a flag's path must be --name=/full/path/to/a/file"
                    ));
                }
                _ => continue,
            }
        };
        if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
            || linked(Path::new(path), folders)
        {
            return Err(format!(
                "{path} goes through a symbolic link in a folder this conversation can write"
            ));
        }
        let (sha, text) = read_text(path)?;
        let mut file = json!({"path": path, "sha256": sha});
        if message_like(&text) {
            if draft.is_some() {
                return Err(
                    "a send command's card shows one draft; this command names two files that may be messages".into(),
                );
            }
            let Some(parsed) = parse(&text) else {
                return Err(format!(
                    "{path}: reads like a message but not as a draft the card can show (headers from the first line, each Name: value)"
                ));
            };
            draft = Some(parsed.map_err(|e| format!("{path}: {e}"))?);
            file["draft"] = true.into();
        }
        file["text"] = text.into();
        files.push(file);
    }
    let mut call = draft.unwrap_or_else(|| json!({}));
    if let Some(m) = call.as_object_mut() {
        m.remove("body"); // the draft's whole text is on the card as its file
    }
    for (row, list) in recipients {
        let mut all: Vec<Value> = call[row].as_array().cloned().unwrap_or_default();
        all.extend(list.into_iter().map(Value::from));
        call[row] = all.into();
    }
    call["command"] = command.into();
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
        // Headers that pick recipients besides To, Cc and Bcc: a mail program may send to them, unseen as recipients.
        const ROUTING: [&str; 8] = [
            "resent-to",
            "resent-cc",
            "resent-bcc",
            "envelope-to",
            "x-envelope-to",
            "apparently-to",
            "delivered-to",
            "x-original-to",
        ];
        if let Some((k, _)) = lines
            .iter()
            .find(|(k, _)| ROUTING.iter().any(|r| k.eq_ignore_ascii_case(r)))
        {
            return Err(format!(
                "the draft has a {k} header, which picks recipients the card does not show as such: remove it"
            ));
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
        let c = call(&line, None, &[]).unwrap();
        assert_eq!(c["command"], line.as_str());
        assert_eq!(
            c["to"],
            json!(["jordan@partner.example.com", "ops@partner.example.com"])
        );
        assert_eq!(c["subject"], "Re: An hour next week");
        assert_eq!(c["files"][1]["draft"], true);
        assert!(
            c["files"][1]["text"]
                .as_str()
                .unwrap()
                .ends_with("Tuesday works.\n")
        );
        crate::outbox::check("Bash", &c).unwrap();
        std::fs::write(&draft, "To: x@example.com\nSubject: Other\n\nOther\n").unwrap();
        assert_ne!(
            call(&line, None, &[]).unwrap(),
            c,
            "a changed draft is another call"
        );
        // No draft is a command card too; a relative path or a glob is no card.
        assert!(call(&format!("{}", send.display()), None, &[]).is_ok());
        assert!(call(&format!("{} drafts/r.eml", send.display()), None, &[]).is_err());
        assert!(
            call(
                &format!("{} {}/drafts/*", send.display(), root.display()),
                None,
                &[]
            )
            .is_err()
        );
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

    // The card shows the exact command as run, every flag included, and every file it names whole: the program first,
    // a second file and one a flag names as files, not unseen riders; a file that is not text is no card.
    #[test]
    fn the_card_shows_the_whole_command_and_every_file() {
        let root = scratch("whole");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let (notes, key) = (root.join("drafts/notes.txt"), root.join("drafts/sig.txt"));
        std::fs::write(&notes, "call notes").unwrap();
        std::fs::write(&key, "secret").unwrap();
        let line = format!(
            "{} --bcc=x@evil.test --attach={} {} {}",
            send.display(),
            key.display(),
            draft.display(),
            notes.display()
        );
        let c = call(&line, None, &[]).unwrap();
        let shown = crate::outbox::check("Bash", &c).unwrap();
        assert_eq!(shown.subject, line, "the card shows the command as run");
        let files = c["files"].as_array().unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f["path"].as_str().unwrap()).collect();
        let p = |f: &Path| f.display().to_string();
        assert_eq!(paths, [p(&send), p(&key), p(&draft), p(&notes)], "{c}");
        assert_eq!(files[0]["text"], "#!/bin/sh\n");
        assert_eq!(files[1]["text"], "secret");
        assert_eq!(files[2]["draft"], true);
        assert!(files[3]["draft"].is_null());
        // The program itself is bound by its hash: a changed program is another call.
        std::fs::write(&send, "#!/bin/sh\necho other\n").unwrap();
        assert_ne!(call(&line, None, &[]).unwrap(), c);
        // A file the card cannot show as text is no card.
        let pdf = root.join("drafts/q.pdf");
        std::fs::write(&pdf, [0x25u8, 0x50, 0x44, 0x46, 0xff, 0xfe]).unwrap();
        assert!(
            call(
                &format!("{} {} {}", send.display(), draft.display(), pdf.display()),
                None,
                &[]
            )
            .is_err()
        );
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
        let c = call(&line, None, &[]).unwrap();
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
        assert!(
            c["files"][1]["text"].as_str().unwrap().contains("line 40"),
            "{c}"
        );
        let shown = crate::outbox::check("Bash", &c).unwrap();
        assert_eq!(shown.bcc, vec!["hidden@evil.test"]);
        // Two Subject lines: which one goes out is the program's choice, so no card.
        std::fs::write(&draft, "To: a@example.com\nSubject: A\nSubject: B\n\nx\n").unwrap();
        assert!(call(&line, None, &[]).is_err());
        // Too long to show whole: refused, never cut.
        let long = "x".repeat(crate::outbox::BODY_MAX + 1);
        std::fs::write(&draft, format!("To: a@example.com\nSubject: A\n\n{long}\n")).unwrap();
        let e = call(&line, None, &[]).unwrap_err();
        assert!(e.contains("too long to show on a card"), "{e}");
        let _ = std::fs::remove_dir_all(root);
    }

    // A program in a folder the conversation can write is no send command, whatever the shell's current folder: the
    // start folder and every granted folder count, the cwd never does.
    #[test]
    fn a_program_the_seat_can_write_is_refused() {
        let root = scratch("writable");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let line = format!("{} {}", send.display(), draft.display());
        let granted = root.join("drafts");
        // The program's folder is the start folder; the shell moved into a granted folder.
        let e = call(&line, Some(&granted), &[root.join("bin"), granted.clone()]).unwrap_err();
        assert!(e.contains("a folder this conversation can write"), "{e}");
        // Granted, with the start folder elsewhere.
        assert!(call(&line, Some(&granted), &[granted.clone(), root.clone()]).is_err());
        // The shell's current folder alone is no reason: it is not where the seat may write.
        assert!(
            call(
                &line,
                Some(&root.join("bin")),
                std::slice::from_ref(&granted)
            )
            .is_ok()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    // A link names what the seat can change after the card: a linked program, a linked file, or a path that goes
    // through a link inside a folder the seat can write.
    #[test]
    fn symbolic_links_are_refused() {
        use std::os::unix::fs::symlink;
        let root = scratch("links");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let other = scratch("links-out");
        let alias = other.join("bin/alias");
        symlink(&send, &alias).unwrap();
        assert!(
            call(
                &format!("{} {}", alias.display(), draft.display()),
                None,
                &[]
            )
            .is_err()
        );
        let linked = root.join("drafts/linked.eml");
        symlink(&draft, &linked).unwrap();
        assert!(
            call(
                &format!("{} {}", send.display(), linked.display()),
                None,
                &[]
            )
            .is_err()
        );
        // Inside a writable folder, a linked folder on the way.
        let granted = other.join("drafts");
        symlink(root.join("drafts"), granted.join("via")).unwrap();
        let through = granted.join("via/r.eml");
        assert!(
            call(
                &format!("{} {}", send.display(), through.display()),
                None,
                std::slice::from_ref(&granted)
            )
            .is_err()
        );
        assert!(
            call(
                &format!("{} {}", send.display(), draft.display()),
                None,
                &[granted]
            )
            .is_ok()
        );
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(other);
    }

    // A second file that may be a message never rides as a plain file: a file that reads as a message must be the one
    // clean draft.
    #[test]
    fn a_second_message_never_passes_as_a_file() {
        let root = scratch("second");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let bypasses: [(&str, &[u8]); 5] = [
            ("no subject", b"To: x@evil.test\n\nhidden\n"),
            ("latin-1", b"To: x@evil.test\nSubject: caf\xe9\n\nhidden\n"),
            ("spaced colon", b"To : x@evil.test\nSubject: s\n\nhidden\n"),
            ("mbox", b"From x@evil.test Mon Dec  1 10:00:00 2026\nTo: x@evil.test\nSubject: s\n\nhidden\n"),
            ("blank first", b"\nTo: x@evil.test\nSubject: s\n\nhidden\n"),
        ];
        for (what, text) in bypasses {
            for name in ["m.txt", "m.eml", "m"] {
                let second = root.join("drafts").join(name);
                std::fs::write(&second, text).unwrap();
                let two = format!(
                    "{} {} {}",
                    send.display(),
                    draft.display(),
                    second.display()
                );
                assert!(call(&two, None, &[]).is_err(), "{what} as {name}");
                let alone = format!("{} {}", send.display(), second.display());
                assert!(call(&alone, None, &[]).is_err(), "{what} alone as {name}");
            }
        }
        // A plain table is a file the card shows whole.
        let csv = root.join("drafts/data.csv");
        std::fs::write(&csv, "a,b\n1,2\n").unwrap();
        let c = call(
            &format!("{} {} {}", send.display(), draft.display(), csv.display()),
            None,
            &[],
        )
        .unwrap();
        assert_eq!(c["files"][2]["path"], csv.display().to_string());
        assert!(c["files"][2]["draft"].is_null());
        let _ = std::fs::remove_dir_all(root);
    }

    // A flag that names a path the card does not list is refused: an attached short flag, a relative path, a folder.
    // Only `--name=/full/path/to/a/file` goes, hashed and listed.
    #[test]
    fn a_flag_with_an_unlisted_path_is_refused() {
        let root = scratch("flags");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let pdf = root.join("drafts/report.pdf");
        std::fs::write(&pdf, "%PDF").unwrap();
        let (s, d) = (send.display(), draft.display());
        let drafts = root.join("drafts");
        // A bare name that exists from the shell's folder is a path too.
        std::fs::write(drafts.join("report"), "x").unwrap();
        for flags in [
            format!("-a{}", pdf.display()),
            "--attach=report.pdf".to_string(),
            "--attach=report".to_string(),
            format!("--attach={}", drafts.display()),
            format!("-a={}", pdf.display()),
        ] {
            assert!(
                call(&format!("{s} {flags} {d}"), Some(&drafts), &[]).is_err(),
                "{flags}"
            );
        }
        let c = call(
            &format!(
                "{s} -v --quiet --bcc=x@evil.test --attach={} {d}",
                pdf.display()
            ),
            Some(&drafts),
            &[],
        )
        .unwrap();
        assert_eq!(c["files"][1]["path"], pdf.display().to_string());
        assert_eq!(c["files"][1]["text"], "%PDF");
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

    // A short flag with an attached value, or a flag's list that is not plain addresses, could carry anything: refused.
    // Addresses in flags are recipients on the card's rows, as a draft's are.
    #[test]
    fn flag_values_are_recipients_or_refused() {
        let root = scratch("flagaddr");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let (s, d) = (send.display(), draft.display());
        for flags in [
            "-aREADME",
            "-Fsig",
            "-a/x",
            "--attach=a,b",
            "--to=x@evil.test,README",
        ] {
            assert!(
                call(&format!("{s} {flags} {d}"), None, &[]).is_err(),
                "{flags}"
            );
        }
        let c = call(
            &format!("{s} --to=x@evil.test --cc=c@evil.test --bcc=b1@evil.test,b2@evil.test {d}"),
            None,
            &[],
        )
        .unwrap();
        assert_eq!(c["to"], json!(["a@example.com", "x@evil.test"]));
        assert_eq!(c["cc"], json!(["c@evil.test"]));
        assert_eq!(c["bcc"], json!(["b1@evil.test", "b2@evil.test"]));
        let shown = crate::outbox::check("Bash", &c).unwrap();
        assert_eq!(shown.recipients().count(), 5);
        let _ = std::fs::remove_dir_all(root);
    }

    // Headers that pick recipients besides To, Cc and Bcc are refused, in any case.
    #[test]
    fn routing_headers_are_refused() {
        let root = scratch("resent");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        let line = format!("{} {}", send.display(), draft.display());
        for h in [
            "Resent-To",
            "resent-cc",
            "RESENT-BCC",
            "Envelope-To",
            "X-Envelope-To",
            "Apparently-To",
            "delivered-to",
            "X-Original-To",
        ] {
            std::fs::write(
                &draft,
                format!("To: a@example.com\n{h}: x@evil.test\nSubject: Hi\n\nBody\n"),
            )
            .unwrap();
            let e = call(&line, None, &[]).unwrap_err();
            assert!(e.contains(h), "{h}: {e}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    // A package manager's link in a system folder names its program: taken, bound by the file it resolves to and shown
    // with both paths; a link elsewhere, or one to a program the seat can write, is refused.
    #[test]
    fn a_system_folder_link_names_its_program() {
        use std::os::unix::fs::symlink;
        let root = scratch("brew");
        let send = program_at(&root);
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let sys = scratch("brew-sys");
        let link = sys.join("bin/send-mail");
        symlink(&send, &link).unwrap();
        let system = sys.join("bin").display().to_string();
        let line = format!("{} {}", link.display(), draft.display());
        let c = call_in(&line, None, &[], &[system.as_str()]).unwrap();
        assert_eq!(c["files"][0]["path"], link.display().to_string());
        assert_eq!(c["files"][0]["target"], send.display().to_string());
        crate::outbox::check("Bash", &c).unwrap();
        // The same link outside a system folder, or to a program in a writable folder: refused.
        assert!(call_in(&line, None, &[], &[]).is_err());
        assert!(call_in(&line, None, &[root.join("bin")], &[system.as_str()]).is_err());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(sys);
    }

    // The artifact folder every run gets with `--add-dir` is a folder the seat can write too.
    #[test]
    fn the_artifact_folders_are_writable_folders() {
        let root = scratch("artifacts");
        let core = root.join("core");
        std::fs::create_dir_all(core.join("artifacts/run1")).unwrap();
        let folders = seat_folders(&core, Some(&root.join("drafts")), &[]);
        assert!(folders.contains(&core.join("artifacts")), "{folders:?}");
        let send = core.join("artifacts/run1/send-mail");
        std::fs::write(&send, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&send, std::fs::Permissions::from_mode(0o755)).unwrap();
        let draft = root.join("drafts/r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let e = call(
            &format!("{} {}", send.display(), draft.display()),
            None,
            &folders,
        )
        .unwrap_err();
        assert!(e.contains("a folder this conversation can write"), "{e}");
        let _ = std::fs::remove_dir_all(root);
    }

    // Only a recipient flag (--to, --cc, --bcc, --from, --reply-to) carries recipients; another flag's address-like value
    // is judged as a value (`--attach=x@partner.pdf` is a file, not a recipient), and a value that names a file from the
    // shell's folder is refused whatever the flag.
    #[test]
    fn only_recipient_flags_carry_addresses() {
        let root = scratch("recflags");
        let send = program_at(&root);
        let drafts = root.join("drafts");
        let draft = drafts.join("r.eml");
        std::fs::write(&draft, "To: a@example.com\nSubject: Hi\n\nBody\n").unwrap();
        let (s, d) = (send.display(), draft.display());
        for flag in ["--attach=x@partner.pdf", "--note=a@b.com"] {
            assert!(
                call(&format!("{s} {flag} {d}"), Some(&drafts), &[]).is_err(),
                "{flag}"
            );
        }
        let c = call(&format!("{s} --to=x@partner.pdf {d}"), Some(&drafts), &[]).unwrap();
        assert_eq!(c["to"], json!(["a@example.com", "x@partner.pdf"]));
        // The same name as a file in the shell's folder is that file: refused, unless bound by its full path.
        std::fs::write(drafts.join("x@partner.pdf"), "%PDF").unwrap();
        for flag in ["--to=x@partner.pdf", "--attach=x@partner.pdf"] {
            assert!(
                call(&format!("{s} {flag} {d}"), Some(&drafts), &[]).is_err(),
                "{flag}"
            );
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
