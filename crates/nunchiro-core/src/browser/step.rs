//! Witnessed Steps, Leases and the Pay hand-off: what an agent's browser verb may do only with the owner's word.
//!
//! - A Step (`OwnerAsk::Step`): the app saw that a click or a key would commit (send, post, delete, confirm...). It
//!   pressed nothing and answered with what it saw on the live page (control label, up to `FIELDS_MAX` plain fields, a
//!   PNG crop, a state hash), never the agent's claim. The agent's one line is kept apart (`note`). A yes lets the same
//!   verb run once, only while the page's state hash still matches (the app checks it right before the act; else
//!   `step_stale`).
//! - A Lease (`OwnerAsk::Lease`): non-commit acting on one host of a bound profile for at most `LEASE_MS` and
//!   `LEASE_ACTIONS` actions; a commit still raises a Step. The core writes the card's sentence. It ends at once when
//!   the owner takes control of the page, or when the seat closes.
//! - Pay: a commit that can move money never gets a yes anywhere. The app gives the owner the real page and the core
//!   raises `OwnerAsk::Handoff { reason: pay }`, whose link carries only the page address (https, a host of the bound
//!   profile's list, no query or fragment). Nunchiro presses nothing.
//!
//! Step and Lease cards expire as No after `STEP_EXPIRE_MS`. The verb never waits for the answer: it returns at once,
//! so the seat ends its turn and rests (its terminal and browser slots stay free), and a line wakes it on the answer or
//! the expiry.
use super::{ProfileRef, Verb};
use crate::queue::OwnerAsk;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// A Step or Lease card (and a pay hand-off row) unanswered this long counts as No.
pub const STEP_EXPIRE_MS: u64 = 30 * 60 * 1000;
/// How long the seat may use the owner's yes to a Step: it runs the same verb again once, within this.
pub const STEP_SPEND_MS: u64 = 10 * 60 * 1000;
/// A lease's life from the owner's yes, and the most actions it covers.
pub const LEASE_MS: u64 = 30 * 60 * 1000;
pub const LEASE_ACTIONS: u32 = 20;
/// The most fields a Step shows; the app lists no password and no payment field.
pub const FIELDS_MAX: usize = 20;
/// The largest PNG crop kept for a Step card.
pub const SHOT_MAX: usize = 512 * 1024;
const NOTE_MAX: usize = 200;
const TEXT_MAX: usize = 200;
/// The longest page address a card or link carries.
const URL_MAX: usize = 1000;
/// The folder of the Step cards' pictures, by their SHA-256.
const SHOTS: &str = "browser-steps";

/// The refusal of a yes that no longer fits the page (the app's words start with it too).
pub const STEP_STALE: &str = "step_stale";
pub const PAY_NO_YES: &str =
    "a payment has no yes in Nunchiro: pay by hand on the page, then close this card";
/// A No with words on a Step, Lease or pay card: its words would reach no one, so it is refused, not dropped.
pub const STEP_NO_TEXT: &str =
    "this card's No takes no words: press its No, then tell the bot in its chat";
pub const LEASE_UNBOUND: &str = "lease_not_needed: this seat's browser has no bound profile, so it acts without a lease; a commit still asks the owner";

/// One plain field the app read on the page: its label and value as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// Why the owner's hand is on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HandoffReason {
    Pay,
}

struct Yes {
    space: String,
    verb: Verb,
    state: String,
    until: u64,
}

struct Lease {
    space: String,
    host: String,
    until: u64,
    left: u32,
}

/// The yeses not yet spent and the leases in force, in memory only: a core restart ends them all (fail closed).
#[derive(Default)]
struct Book {
    yes: Vec<Yes>,
    leases: Vec<Lease>,
}

fn book(home: &Path) -> Arc<Mutex<Book>> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<Book>>>>> = OnceLock::new();
    let mut all = ALL
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    all.entry(home.to_path_buf()).or_default().clone()
}

fn with_book<T>(home: &Path, f: impl FnOnce(&mut Book) -> T) -> T {
    let b = book(home);
    let mut b = b.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut b)
}

/// A verb that changes the page (a commit among them); reading, scrolling and moving between pages are not, but going
/// to an address with a query is: a GET can confirm an action.
pub fn acts(verb: &Verb) -> bool {
    match verb {
        Verb::Click { .. } | Verb::Fill { .. } | Verb::Select { .. } | Verb::Press { .. } => true,
        Verb::Open { url } | Verb::Goto { url } => url.contains('?'),
        _ => false,
    }
}

/// A verb whose answer carries page content (each act answers with the page after it): its seat has read the web.
pub(crate) fn reads(verb: &Verb) -> bool {
    !matches!(verb, Verb::Lease { .. } | Verb::Handoff { .. })
}

/// A verb that leaves the page the owner saw.
fn moves(verb: &Verb) -> bool {
    matches!(
        verb,
        Verb::Open { .. } | Verb::Goto { .. } | Verb::Tab { .. }
    )
}

/// What the core adds to `space`'s `verb` now: the state hash of the owner's yes to this exact verb (spent here, so
/// it runs once), and the host of the lease in force. Any other acting or moving verb of the space voids its yes. A
/// lease action is used only once the verb ran (`spend`).
pub(crate) fn grant(
    home: &Path,
    space: &str,
    verb: &Verb,
    now: u64,
) -> (Option<String>, Option<String>) {
    with_book(home, |b| {
        b.yes.retain(|y| now < y.until);
        b.leases.retain(|l| now < l.until && l.left > 0);
        let witness = b
            .yes
            .iter()
            .position(|y| y.space == space && y.verb == *verb)
            .map(|at| b.yes.remove(at).state);
        if acts(verb) || moves(verb) {
            b.yes.retain(|y| y.space != space);
        }
        let lease = b
            .leases
            .iter()
            .find(|l| l.space == space && acts(verb))
            .map(|l| l.host.clone());
        (witness, lease)
    })
}

/// A non-commit acting `verb` of `space` ran: its lease has one action fewer. A commit that raised a card, a refusal
/// and a hand-off use none.
pub(crate) fn spend(home: &Path, space: &str, verb: &Verb) {
    if !acts(verb) {
        return;
    }
    with_book(home, |b| {
        if let Some(l) = b.leases.iter_mut().find(|l| l.space == space) {
            l.left = l.left.saturating_sub(1);
        }
    });
}

fn approve(home: &Path, space: &str, verb: &Verb, state: &str, now: u64) {
    with_book(home, |b| {
        b.yes.retain(|y| y.space != space);
        b.yes.push(Yes {
            space: space.into(),
            verb: verb.clone(),
            state: state.into(),
            until: now + STEP_SPEND_MS,
        });
    });
}

fn lease(home: &Path, space: &str, host: &str, now: u64) {
    with_book(home, |b| {
        b.leases.retain(|l| l.space != space);
        b.leases.push(Lease {
            space: space.into(),
            host: host.into(),
            until: now + LEASE_MS,
            left: LEASE_ACTIONS,
        });
    });
}

/// The owner took control of `space`'s page (or closed its seat): its lease and any yes not yet spent end now.
/// Whether a lease was in force.
pub fn end(home: &Path, space: &str) -> bool {
    with_book(home, |b| {
        b.yes.retain(|y| y.space != space);
        let before = b.leases.len();
        b.leases.retain(|l| l.space != space);
        before != b.leases.len()
    })
}

/// A lease in force for `space`: its host, the actions left and when it ends.
pub fn lease_of(home: &Path, space: &str, now: u64) -> Option<(String, u32, u64)> {
    with_book(home, |b| {
        b.leases
            .iter()
            .find(|l| l.space == space && now < l.until && l.left > 0)
            .map(|l| (l.host.clone(), l.left, l.until))
    })
}

/// One line, hidden characters out, capped.
fn line(s: &str, max: usize) -> String {
    let flat: String = s
        .chars()
        .filter(|c| !crate::board::rights::hidden(*c))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// The agent's one line for the card, cleaned; `None` when it says nothing.
pub fn note(note: Option<&str>) -> Option<String> {
    note.map(|n| line(n, NOTE_MAX)).filter(|n| !n.is_empty())
}

/// Whether `host` is one of `hosts` or under one of them (`example.com` holds `app.example.com`).
fn on_hosts(host: &str, hosts: &[String]) -> bool {
    hosts.iter().any(|h| {
        host == h
            || host
                .strip_suffix(h.as_str())
                .is_some_and(|s| s.ends_with('.'))
    })
}

/// The hand-off link: the page's `https` address with no query, fragment, user part or control character, at most
/// `URL_MAX` long, and only when its host is on the bound profile's list. Anything else gives no link (the owner still
/// has the page on the Mac).
pub fn pay_link(url: &str, profile: Option<&ProfileRef>) -> Option<String> {
    let url: String = url
        .chars()
        .filter(|c| !c.is_control() && !crate::board::rights::hidden(*c))
        .collect();
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    let path = rest[end..].split(['?', '#']).next().unwrap_or_default();
    let hosts = &profile?.hosts;
    let ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && on_hosts(host, hosts);
    let link = format!("https://{host}{}", if path.is_empty() { "/" } else { path });
    (ok && link.len() <= URL_MAX).then_some(link)
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    line(
        rest.split(['/', '?', '#']).next().unwrap_or_default(),
        TEXT_MAX,
    )
}

/// Writes a Step's PNG (base64 from the app) to the core's own folder, named by its SHA-256, and returns the name.
fn keep_shot(home: &Path, b64: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let png = crate::images::decode(b64)
        .map_err(|_| "the step's picture did not read; nothing was pressed")?;
    if png.len() > SHOT_MAX || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("the step's picture is not a PNG within the cap; nothing was pressed".into());
    }
    let sha: String = Sha256::digest(&png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = home.join(SHOTS);
    crate::store::private_dir(&dir)?;
    crate::store::atomic_write(&dir.join(format!("{sha}.png")), &png)?;
    Ok(sha)
}

/// A Step card's picture, as base64, for the owner's window.
pub fn shot_b64(home: &Path, sha: &str) -> Result<String, String> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("no such picture".into());
    }
    let png = crate::store::read_regular(&home.join(SHOTS).join(format!("{sha}.png")))
        .map_err(|_| "no such picture")?;
    Ok(crate::images::encode(&png))
}

/// The picture a Step card shows.
fn shot_of(d: &crate::queue::Decision) -> Option<&str> {
    match &d.owner {
        Some(OwnerAsk::Step { shot, .. }) => Some(shot),
        _ => None,
    }
}

/// The pictures the queue's cards still show.
fn shown(queue: &crate::queue::Queue) -> std::collections::HashSet<String> {
    queue
        .owner_items()
        .iter()
        .filter_map(shot_of)
        .map(String::from)
        .collect()
}

/// The cards in `gone` left (answered, expired, their seat closed): each picture no other card shows is deleted.
pub(crate) fn drop_shots(queue: &crate::queue::Queue, gone: &[crate::queue::Decision]) {
    let kept = shown(queue);
    for sha in gone.iter().filter_map(shot_of) {
        if !kept.contains(sha) && sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            let _ = std::fs::remove_file(queue.home().join(SHOTS).join(format!("{sha}.png")));
        }
    }
}

/// At core start: every picture no card shows is deleted (a card replaced by a newer one left its picture).
pub(crate) fn prune_shots(queue: &crate::queue::Queue) {
    let kept = shown(queue);
    let Ok(dir) = std::fs::read_dir(queue.home().join(SHOTS)) else {
        return;
    };
    for entry in dir.flatten() {
        let name = entry.file_name();
        let sha = name.to_str().and_then(|n| n.strip_suffix(".png"));
        if sha.is_some_and(|sha| !kept.contains(sha)) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Whether `session` waits on its own Step, Lease or pay card: the owner's answer wakes it, so it is no stall.
pub(crate) fn waiting(queue: &crate::queue::Queue, session: &str) -> bool {
    queue
        .owner_items()
        .iter()
        .any(|i| i.session_id == session && i.owner.as_ref().and_then(space_of).is_some())
}

/// The card the app's answer asks for: a Step for `{"step": ...}`, a pay hand-off for `{"pay": ...}`; `None` for any
/// other answer (the verb ran, or was refused).
pub(crate) fn card_of(
    home: &Path,
    space: &str,
    verb: &Verb,
    said: Option<&str>,
    profile: Option<&ProfileRef>,
    r: &Value,
) -> Result<Option<OwnerAsk>, String> {
    let s = |v: &Value| line(v.as_str().unwrap_or_default(), TEXT_MAX);
    if let Some(p) = r.get("pay") {
        let url = p["url"].as_str().unwrap_or_default();
        return Ok(Some(OwnerAsk::Handoff {
            space: space.into(),
            reason: HandoffReason::Pay,
            label: s(&p["label"]),
            host: host_of(url),
            link: pay_link(url, profile),
        }));
    }
    let Some(w) = r.get("step") else {
        return Ok(None);
    };
    let state = s(&w["state"]);
    if state.len() != 64 || !state.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the app gave no state for this step; nothing was pressed".into());
    }
    let fields = w["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .take(FIELDS_MAX)
        .map(|f| Field {
            label: s(&f["label"]),
            value: s(&f["value"]),
        })
        .collect();
    Ok(Some(OwnerAsk::Step {
        space: space.into(),
        verb: verb.clone(),
        label: s(&w["label"]),
        fields,
        url: line(w["url"].as_str().unwrap_or_default(), URL_MAX),
        shot: keep_shot(home, w["png"].as_str().unwrap_or_default())?,
        state,
        note: note(said),
    }))
}

/// What the agent reads once the card is up: the core's own words, no page text (so no fence is needed).
pub(crate) fn told(card: &OwnerAsk, id: &str) -> Value {
    let waiting = match card {
        OwnerAsk::Step { .. } => format!(
            "OWNER_ASKED: this control commits (it sends, posts, deletes or confirms), so it was not pressed. The owner has a Step card for it ({id}) with what the page shows. End your turn now and do not press it another way; a message brings the answer within 30 minutes. After a yes, run the same command again once: it runs only while the page is unchanged."
        ),
        OwnerAsk::Lease { host, .. } => format!(
            "OWNER_ASKED: the owner has a Lease card ({id}) for acting on {host}. End your turn now; a message brings the answer within 30 minutes."
        ),
        _ => "USER_IN_CONTROL: this control can move money, so the owner pays by hand on the page; Nunchiro presses nothing. Stop browser work now and do not retry; the owner tells you when to go on.".into(),
    };
    json!({ "waiting": waiting, "card": id })
}

/// The Lease card for `host` on `space`: only a bound profile's space needs one, and only for one of its hosts.
pub(crate) fn lease_card(
    space: &str,
    host: &str,
    said: Option<&str>,
    profile: Option<&ProfileRef>,
) -> Result<OwnerAsk, String> {
    let Some(profile) = profile else {
        return Err(LEASE_UNBOUND.into());
    };
    let host = super::normalize_host(host)?;
    if !on_hosts(&host, &profile.hosts) {
        return Err(format!(
            "off_profile: {host} is not one of this profile's allowed hosts; a lease covers one of them"
        ));
    }
    Ok(OwnerAsk::Lease {
        space: space.into(),
        host,
        note: note(said),
    })
}

/// The Lease card's sentence: the core's own words.
pub fn lease_sentence(host: &str) -> String {
    format!(
        "act on {host} for up to {} minutes and at most {LEASE_ACTIONS} actions, without sending, posting, deleting or paying (each of those still asks you); it ends when you take control",
        LEASE_MS / 60_000
    )
}

/// The verb as the card names it ("click [5]", "press Enter").
pub fn verb_words(verb: &Verb) -> String {
    match verb {
        Verb::Click { index } => format!("click [{index}]"),
        Verb::Press { key } => format!("press {}", line(key, 40)),
        _ => "act".into(),
    }
}

fn space_of(ask: &OwnerAsk) -> Option<&str> {
    match ask {
        OwnerAsk::Step { space, .. }
        | OwnerAsk::Lease { space, .. }
        | OwnerAsk::Handoff { space, .. } => Some(space),
        _ => None,
    }
}

/// The owner's answer to a Step, Lease or pay hand-off card; `None`: another kind. A yes is applied here and the seat
/// hears the answer at once, so it resumes.
pub(crate) fn answer_card(
    sessions: &mut crate::sessions::Sessions,
    id: &str,
    answer: &crate::queue::Answer,
    now: u64,
) -> Result<Option<crate::api::Reply>, String> {
    use crate::queue::Answer;
    let Some(item) = sessions.queue.owner_decision(id) else {
        return Ok(None);
    };
    let Some(ask) = item.owner.as_ref().filter(|a| space_of(a).is_some()) else {
        return Ok(None);
    };
    let yes = match answer {
        Answer::AllowOnce => true,
        Answer::DenyWith { text } if !text.trim().is_empty() => return Err(STEP_NO_TEXT.into()),
        Answer::Deny | Answer::DenyWith { .. } => false,
        _ => return Err("this card takes allow_once or deny".into()),
    };
    if yes && matches!(ask, OwnerAsk::Handoff { .. }) {
        return Err(PAY_NO_YES.into());
    }
    let home = sessions.home().to_path_buf();
    let said = match (ask, yes) {
        (
            OwnerAsk::Step {
                space, verb, state, ..
            },
            true,
        ) => {
            approve(&home, space, verb, state, now);
            format!(
                "The owner said yes to your Step ({}). Run that same command again now, once: it runs only while the page is unchanged (else step_stale; then take a snapshot and ask again).",
                verb_words(verb)
            )
        }
        (OwnerAsk::Step { verb, .. }, false) => format!(
            "The owner said no to your Step ({}). Do not press it another way.",
            verb_words(verb)
        ),
        (OwnerAsk::Lease { space, host, .. }, true) => {
            lease(&home, space, host, now);
            format!("The owner gave you a lease: {}.", lease_sentence(host))
        }
        (OwnerAsk::Lease { host, .. }, false) => {
            format!("The owner said no to your lease on {host}. Do not act there.")
        }
        (OwnerAsk::Handoff { host, .. }, _) => format!(
            "The owner closed the payment hand-off on {host}. Take a snapshot before you go on; do not pay another way."
        ),
        _ => unreachable!("space_of names these kinds"),
    };
    let space = space_of(ask).unwrap_or_default().to_string();
    sessions.queue.answer_owner(|i| i.id == id)?;
    drop_shots(&sessions.queue, std::slice::from_ref(&item));
    if let Err(e) = sessions.memory_line(&space, said) {
        eprintln!("browser step: the seat did not hear the answer: {e}");
    }
    Ok(Some(crate::api::Reply::Ack))
}

/// Step, Lease and pay hand-off cards unanswered for `STEP_EXPIRE_MS` leave as No; each seat hears it.
pub(crate) fn expire_cards(sessions: &mut crate::sessions::Sessions, now: u64) {
    let gone = match sessions.queue.expire_owner(now, STEP_EXPIRE_MS, |i| {
        i.owner.as_ref().is_some_and(|a| space_of(a).is_some())
    }) {
        Ok(gone) => gone,
        Err(e) => return eprintln!("browser step: expired cards not dropped: {e}"),
    };
    drop_shots(&sessions.queue, &gone);
    for item in gone {
        let Some(ask) = item.owner.as_ref() else {
            continue;
        };
        let said = match ask {
            OwnerAsk::Step { verb, .. } => format!(
                "The owner did not answer your Step ({}) within 30 minutes: it counts as No. Do not press it another way.",
                verb_words(verb)
            ),
            OwnerAsk::Lease { host, .. } => format!(
                "The owner did not answer your lease on {host} within 30 minutes: it counts as No."
            ),
            _ => continue,
        };
        let _ = sessions.memory_line(space_of(ask).unwrap_or_default(), said);
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
