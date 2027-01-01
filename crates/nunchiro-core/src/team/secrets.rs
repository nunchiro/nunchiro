//! Masking secrets in a teammate's memory before a brief quotes it: apart from team.rs for its size.

use super::*;

/// Ticket 1005: `text` with what the log redaction masks (`logs::mask`: known tokens, key-shaped words, values of
/// secret keys) and, per word, a secret variable's value (`NAME=value`, `start_secrets::is_secret`) and a URL that
/// carries a password (`start_secrets::has_url_password`); and how many it masked. Masked text masks to itself.
pub(crate) fn mask_secrets(text: &str) -> (String, usize) {
    const MARK: &str = "[redacted:";
    let logged = String::from_utf8_lossy(&crate::logs::mask(
        crate::logs::private_keys(text).as_bytes(),
    ))
    .into_owned();
    // A secret name with `=` at a line's end: its value is the next word.
    let mut next_is_value = false;
    let out: String = logged
        .split_inclusive(char::is_whitespace)
        .map(|word| {
            let body = word.trim_end();
            let rest = &word[body.len()..];
            if body.is_empty() {
                return word.to_string();
            }
            if std::mem::take(&mut next_is_value) && !body.starts_with(MARK) {
                return format!("{MARK}secret]{rest}");
            }
            match body.split_once('=') {
                // `KEY=` or `KEY=\` (a shell's line continuation): the value is the next word.
                Some((name, "" | "\\")) if crate::start_secrets::is_secret(name) => {
                    next_is_value = true;
                    word.to_string()
                }
                Some((name, value))
                    if crate::start_secrets::is_secret(name) && !value.starts_with(MARK) =>
                {
                    format!("{name}={MARK}secret]{rest}")
                }
                _ if crate::start_secrets::has_url_password(body) => format!("{MARK}url]{rest}"),
                _ => word.to_string(),
            }
        })
        .collect();
    let masked = out
        .matches(MARK)
        .count()
        .saturating_sub(text.matches(MARK).count());
    (out, masked)
}

/// Ticket 1005: what `check_memory` found, said where the owner sees it: one line in the teammate's room with how many
/// secrets were masked (never one of them), and one tidy card per file past the quote limit (`ask_owner` keeps the one
/// already waiting).
pub(crate) fn memory_found(
    sessions: &mut crate::sessions::Sessions,
    mate: &Teammate,
    place: &Path,
    check: &MemoryCheck,
) {
    if check.masked > 0 {
        let n = check.masked;
        let s = if n == 1 { "" } else { "s" };
        sessions.team_note(
            place,
            &mate.id,
            None,
            format!(
                "Nunchiro masked {n} secret{s} in {}'s memory before its brief; the files now say [redacted] there.",
                mate.name
            ),
            crate::room::TeamNote {
                what: "memory_masked".into(),
                worktree: None,
                name: Some(mate.name.clone()),
                branch: None,
                merged: None,
                seat: None,
            },
        );
    }
    for file in &check.over {
        let Ok(receipt_id) = crate::store::new_id() else {
            continue;
        };
        let receipt = crate::queue::receipt::Receipt::new(
            receipt_id,
            crate::queue::now_ms(),
            format!("{}'s {file} is over the 6 KB its brief quotes", mate.name),
            None,
            Some(place.to_path_buf()),
            None,
            crate::queue::receipt::Effect::Tidy {
                teammate: mate.id.clone(),
                name: mate.name.clone(),
                file: (*file).into(),
                place: place.to_path_buf(),
                before: None,
                after_hash: None,
            },
        );
        if let Err(e) = sessions.queue.record_receipt(receipt) {
            crate::digest::faults::record(
                sessions.queue.home(),
                crate::digest::faults::Place::Receipts,
                format_args!("teammate {}: tidy receipt not recorded: {e}", mate.name),
            );
        }
    }
}
