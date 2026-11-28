//! A send command on an Outbox card. A shell command the owner named in a typed message as the way to send (an
//! executable file), or one set in Settings (`home.send_commands`), never just asks on the Home seat: the lock hook
//! stages an Outbox card with the command and the draft it sends (`call`), and lets exactly that call through once
//! after the user's yes (the same card, hash and spend as a connector's send). Full access, shell included runs every
//! shell command unasked, so there the hook stays out, as that mode's page says.
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The Settings feature that lists a place's send commands (full paths).
pub const KEY: &str = "home.send_commands";

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(tag: &str) -> PathBuf {
        let dir = Path::new("/private/tmp").join(format!("nunchiro-sendcmd-{tag}-{}", std::process::id()));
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
        let text = format!("Draft it; {} is the only way to send. Notes in {}.", send.display(), other.display());
        let named = named(&text, Path::new("/nonexistent-home"));
        assert_eq!(named, vec![send.clone()]);
        let draft = root.join("drafts/r.eml");
        assert!(is_send(&format!("{} {}", send.display(), draft.display()), &named));
        assert!(!is_send(&format!("{} {}", other.display(), draft.display()), &named));
        assert!(!is_send(&format!("{} {} | cat", send.display(), draft.display()), &named));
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
        assert_eq!(c["to"], json!(["Jordan Lee <jordan@partner.example.com>", "ops@partner.example.com"]));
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
