//! The owner does one thing in a lent app by hand, such as a sign-in.
//!
//! The session asks for it (`request`); the card shows the app and the address as the helper read them from the process
//! itself, never as the agent names them. When the owner starts (`take_over`), the process gets its durable lock
//! (`taint`) first. Then the helper stops its live picture and says so, and what the core still holds of the app is
//! dropped. Only then does the owner hear that they may type. Any step that fails refuses.
//!
//! The lock stays after the hand-back. While it holds, `hides` is true for every reader: no text, no picture, no act.
use super::gate::Authority;
use super::steer::{self, Taken};
use super::{HandsCaller, OutboxBridge, broker, latch, lease, taint, verbs};
use nunchiro_vocab::{VerifiedPlace, WebPlace};
use nunchiro_wire::{HandsRefusalCode, HandsReply};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// The helper that knows `sign_in_place`, `sign_in_drain` and `sign_in_form`.
pub const SIGN_IN_PROTOCOL: u32 = 5;
/// While any app is locked, no picture comes from a helper older than this.
pub const LOCKED_PICTURE_PROTOCOL: u32 = 3;
const PLACE_WAIT: Duration = Duration::from_secs(10);
const DRAIN_WAIT: Duration = Duration::from_secs(15);
const PROOF_WAIT: Duration = Duration::from_secs(10);
const NAME_MAX: usize = 120;
const NOTE_MAX: usize = 200;
/// How much of an agent's line is looked at.
const NOTE_RAW_MAX: usize = 2000;

/// Names every app in a `ClearSignInLock`, when the list of locks cannot be read.
const ALL: &str = "*";

/// What the owner can be asked to do by hand.
pub const KINDS: &[&str] = &["sign_in", "code", "captcha", "other"];

/// What the helper read. Every reply names the process it read.
#[derive(Debug, Deserialize)]
pub(super) struct Seen {
    bundle_id: String,
    team_id: String,
    pub(super) pid: i32,
    pub(super) start_sec: u64,
    pub(super) start_usec: u64,
    #[serde(default)]
    app_name: Option<String>,
    #[serde(default)]
    maker: Option<String>,
    #[serde(default)]
    web: bool,
    #[serde(default)]
    nearest: Option<String>,
    #[serde(default)]
    outermost: Option<String>,
    #[serde(default)]
    form: Option<String>,
    #[serde(default)]
    form_window: Option<u32>,
    #[serde(default)]
    drained: bool,
    #[serde(default)]
    gone: bool,
}

impl Seen {
    pub(super) fn lock(&self, now_ms: u64) -> taint::Lock {
        let form = self.form.clone().zip(self.form_window);
        taint::Lock {
            bundle_id: self.bundle_id.clone(),
            team_id: self.team_id.clone(),
            pid: self.pid,
            start_sec: self.start_sec,
            start_usec: self.start_usec,
            created_at_ms: now_ms,
            form: form.map(|(fingerprint_hash, window)| taint::Form {
                fingerprint_hash,
                window,
            }),
        }
    }

    pub(super) fn place(&self) -> VerifiedPlace {
        let clean = |raw: &Option<String>| {
            let line = super::step::clean_line(raw.as_deref().unwrap_or(""), NAME_MAX);
            (!line.is_empty()).then_some(line)
        };
        VerifiedPlace {
            app_name: clean(&self.app_name).unwrap_or_else(|| self.bundle_id.clone()),
            bundle_id: self.bundle_id.clone(),
            team_id: self.team_id.clone(),
            signer: clean(&self.maker),
            web: self
                .web
                .then(|| WebPlace::read(self.nearest.as_deref(), self.outermost.as_deref())),
        }
    }
}

/// A Takeover that starts and a proof that ends a lock never cross: the proof would be of the time before.
pub(super) fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The arguments of a helper job for an app on the owner's list.
pub(super) fn spec(home: &Path, bundle_id: &str, extra: Value) -> Result<Value, String> {
    let (permit, allow_browser) = verbs::mint_target_permit(home, bundle_id)?;
    let mut args = json!({
        "expected_bundle_id": permit.bundle_id(),
        "expected_team_id": permit.team_id(),
        "electron": permit.electron(),
        "allow_browser": allow_browser,
    });
    if let (Value::Object(args), Value::Object(extra)) = (&mut args, extra) {
        args.extend(extra);
    }
    Ok(args)
}

/// What the helper says of an app, once the process it names is checked here: against the owner's list and the kernel.
pub(super) fn verified(home: &Path, bundle_id: &str, raw: Value) -> Result<Seen, String> {
    let (permit, _) = verbs::mint_target_permit(home, bundle_id)?;
    serde_json::from_value(raw)
        .ok()
        .filter(|seen: &Seen| {
            seen.bundle_id.eq_ignore_ascii_case(permit.bundle_id())
                && seen.team_id == permit.team_id()
                && broker::process_start_stamp(seen.pid) == Some((seen.start_sec, seen.start_usec))
        })
        .ok_or_else(|| {
            HandsRefusalCode::EffectBlocked
                .format("Nunchiro could not verify which app this is, so nothing was changed")
        })
}

/// Asks the helper about an app on the owner's list, for whoever `under` names.
fn ask(
    home: &Path,
    bundle_id: &str,
    op: &str,
    extra: Value,
    under: &Authority,
    wait: Duration,
) -> Result<Seen, String> {
    let args = spec(home, bundle_id, extra)?;
    let raw = broker::for_home(home).run(op, args, under, wait)?;
    verified(home, bundle_id, raw)
}

fn look(home: &Path, bundle_id: &str, under: &Authority) -> Result<Seen, String> {
    ask(
        home,
        bundle_id,
        "sign_in_place",
        json!({}),
        under,
        PLACE_WAIT,
    )
}

/// Drops every picture, outline and live frame the core and the helper hold of the app.
pub(super) fn forget_views(home: &Path, bundle_id: &str) {
    super::witness::clear_bundle(home, bundle_id);
    super::live::for_home(home).clear_bundle(bundle_id);
    super::log::for_home(home).clear_outline_for_bundle(bundle_id);
    let broker = broker::for_home(home);
    broker.request_witness_evict(bundle_id);
    broker.request_live_stream_stop(Some(bundle_id));
}

/// One line of the agent's own for the card: plain text, at most 200 characters, and nothing that reads as an address,
/// since the only address on the card is the one Nunchiro read.
pub(super) fn note_line(raw: Option<&str>) -> Option<String> {
    let raw: String = raw?.chars().take(NOTE_RAW_MAX).collect();
    let flat = super::step::clean_line(&raw, usize::MAX);
    let kept: Vec<&str> = flat.split(' ').filter(|w| !reads_as_address(w)).collect();
    let line: String = kept.join(" ").chars().take(NOTE_MAX).collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Whether a reader could take `word` for an address or for a part of one. Letters that look like the ASCII ones count as
/// those. It is better that an honest `Node.js` goes than that a false address stays.
fn reads_as_address(word: &str) -> bool {
    let plain: String = word
        .chars()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}'))
        .map(|c| match c {
            '\u{3002}' | '\u{ff61}' | '\u{2024}' | '\u{fe52}' => '.',
            '\u{fe55}' | '\u{2236}' | '\u{a789}' => ':',
            '\u{2044}' | '\u{2215}' | '\\' | '\u{ff3c}' => '/',
            // Full-width ASCII, with its dot, colon, slash and at sign.
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .to_lowercase();
    if plain.contains(['@']) || plain.contains(":/") || plain.contains("www.") {
        return true;
    }
    let part = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_');
    let pieces = || plain.split(|c| !part(c)).map(|p| p.trim_matches('.'));
    pieces().any(is_host) || has_port(&plain) || is_ipv6(&plain)
}

/// `label.tld`, or an IPv4 address. A last label in letters that no look-alike address uses, such as Hangul, is the next
/// sentence.
fn is_host(piece: &str) -> bool {
    let Some((_, last)) = piece.rsplit_once('.') else {
        return false;
    };
    let name = last.chars().count() >= 2
        && last
            .chars()
            .all(|c| c.is_alphabetic() && u32::from(c) < 0x0e00);
    name || last.starts_with("xn--") || piece.parse::<std::net::Ipv4Addr>().is_ok()
}

/// `localhost:3000`, and not `10:30`.
fn has_port(word: &str) -> bool {
    word.match_indices(':').any(|(at, _)| {
        let digits = word[at + 1..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        let name = word[..at].rsplit(|c: char| !c.is_alphanumeric()).next();
        (2..=5).contains(&digits)
            && !word[at + 1 + digits..].starts_with(char::is_alphanumeric)
            && name.is_some_and(|n| n.chars().any(char::is_alphabetic))
    })
}

fn is_ipv6(word: &str) -> bool {
    word.split(|c: char| !(c.is_ascii_hexdigit() || c == ':'))
        .any(|p| p.contains(':') && p.parse::<std::net::Ipv6Addr>().is_ok())
}

/// What the owner is asked, in the core's words.
pub(crate) fn card_text(kind: &str, app: &str) -> String {
    match kind {
        "sign_in" => format!("sign in to {app} by hand"),
        "code" => format!("type a code in {app} by hand"),
        "captcha" => format!("solve a check in {app} by hand"),
        _ => format!("do one step in {app} by hand"),
    }
}

/// A session asks the owner to do one thing by hand in an app they lent it.
pub(super) fn request(
    home: &Path,
    caller: &HandsCaller,
    bundle_id: &str,
    reason: &str,
    note: Option<&str>,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    verbs::check_hands_caller(caller)?;
    let Some(session_id) = caller.session_id.as_deref() else {
        return Err(HandsRefusalCode::UnsupportedOp
            .format("hands_handoff_request must be called from an agent session"));
    };
    if !KINDS.contains(&reason) {
        return Err(HandsRefusalCode::UnsupportedOp
            .format(&format!("a hand-off is one of {}", KINDS.join(", "))));
    }
    let stamp = steer::stamp(home, session_id);
    let (permit, _) = verbs::permit_for(home, caller, bundle_id)?;
    let (bundle, team) = (permit.bundle_id().to_string(), permit.team_id().to_string());
    drop(permit);
    if latch::covers(home, session_id, &bundle) {
        return Err(latch::stopped());
    }
    let now_ms = crate::queue::now_ms();
    let Some(lease) = lease::for_home(home).live_lease(session_id, &bundle, &team, now_ms) else {
        return Err(HandsRefusalCode::AppDenied
            .format("this chat has no Hands lease for that app; request one first"));
    };
    if super::autonomy::unattended(home, session_id, outbox) {
        super::autonomy::end_unattended(
            home,
            session_id,
            crate::queue::receipt::HandsEnd::NeedsYou,
            outbox,
        );
        return Err(lease::run_over());
    }
    steer::check_read(home, &bundle).map_err(|held| {
        HandsRefusalCode::Handoff.format(&format!("{}: {}", held.reason, held.detail))
    })?;
    let place = look(home, &bundle, &lease.under())?.place();
    if !steer::current(home, session_id, &stamp) {
        return Err(super::step::superseded());
    }
    let waiting = |card_id: &str| {
        format!(
            "OWNER_ASKED: the owner has a card ({card_id}) to {}. End your turn now and do not act in the app; a message comes when they are done or say no, within {} minutes.",
            card_text(reason, &place.app_name),
            crate::browser::step::STEP_EXPIRE_MS / 60_000
        )
    };
    let card_id = outbox.ask_hands_card(crate::queue::OwnerAsk::HandsHandoff {
        space: session_id.to_string(),
        kind: reason.to_string(),
        place: place.clone(),
        note: note_line(note),
    })?;
    Ok(HandsReply::LeaseRequested {
        waiting: waiting(&card_id),
        card_id,
        bundle_id: bundle,
    })
}

/// The owner starts to type. An error means that they must not: the app is not fenced off.
pub(super) fn take_over(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let one = one_at_a_time();
    // The acts that already wait for the helper end first, or they would land before its answer. The app can be another
    // session's: that one is not stopped.
    let now_ms = crate::queue::now_ms();
    let mut lent = lease::for_home(home).holders(bundle_id, now_ms);
    if !lent.iter().any(|sid| sid == session_id) {
        lent.push(session_id.to_string());
    }
    for sid in lent {
        let cards = steer::advance(home, &sid, steer::Steer::Moved);
        let why = format!("The owner works in {bundle_id} now");
        super::close_others(outbox, &sid, &cards, &why);
    }
    let seen = look(home, bundle_id, &Authority::Owner)?;
    let now_ms = crate::queue::now_ms();
    let lock = seen.lock(now_ms);
    // Asked again while the owner has the app, from another card or for more time: a lock is not this start's to end.
    let in_use = steer::taken(home)
        .iter()
        .any(|t| t.bundle_id.eq_ignore_ascii_case(&lock.bundle_id));
    let added = if in_use {
        taint::add_in_use(home, lock.clone()).map(|()| false)
    } else {
        taint::add(home, lock.clone())
    };
    let new = added.map_err(|e| {
        HandsRefusalCode::EffectBlocked.format(&format!(
            "the sign-in lock was not written, so do not type yet: {e}"
        ))
    })?;
    if let Err(e) = drain(home, &lock, &Authority::Owner) {
        if new && let Err(e) = taint::remove(home, &lock) {
            eprintln!("hands: a sign-in lock without a sign-in stays: {e}");
        }
        return Err(e);
    }
    forget_views(home, &lock.bundle_id);
    let place = seen.place();
    let cards = steer::take_over(home, session_id, place.clone(), now_ms);
    drop(one);
    outbox.close_steps(&cards);
    Ok(HandsReply::SignInPlace {
        place,
        moved: false,
        in_control: true,
    })
}

/// Every picture that an earlier job asked for is out, and the live picture is off. Only the helper can say so: without
/// its word, for the same process, nobody types.
pub(super) fn drain(home: &Path, lock: &taint::Lock, under: &Authority) -> Result<(), String> {
    broker::for_home(home).close_app(&lock.bundle_id);
    let done = ask(
        home,
        &lock.bundle_id,
        "sign_in_drain",
        json!({}),
        under,
        DRAIN_WAIT,
    )?;
    if done.drained && done.lock(0).same_process(lock) {
        return Ok(());
    }
    Err(HandsRefusalCode::EffectBlocked
        .format("the live picture of this app did not stop, so do not type yet"))
}

/// Where the owner is, or is about to be: read again for an open card or banner.
pub(super) fn place(home: &Path, session_id: &str, bundle_id: &str) -> Result<HandsReply, String> {
    let seen = look(home, bundle_id, &Authority::Owner)?;
    let taken = steer::taken_by(home, session_id, bundle_id);
    if taken.is_some() {
        // The app can have started again since, and its form can have come up only now.
        taint::add_in_use(home, seen.lock(crate::queue::now_ms()))?;
    }
    let place = seen.place();
    Ok(HandsReply::SignInPlace {
        moved: taken.as_ref().is_some_and(|t| place.moved_from(&t.place)),
        in_control: taken.is_some(),
        place,
    })
}

/// The owner is done. The lock stays, and when it cannot be kept the owner stays in control.
pub(super) fn hand_back(
    home: &Path,
    session_id: &str,
    bundle_id: &str,
    outbox: &impl OutboxBridge,
) -> Result<(), String> {
    // Not while a code is on its way to the owner's screen (`vault`).
    let _one = one_at_a_time();
    let Some(t) = steer::taken_by(home, session_id, bundle_id) else {
        return Ok(());
    };
    taint::keep(home, &t.bundle_id, crate::queue::now_ms())?;
    if steer::hand_back(home, session_id, bundle_id) {
        outbox.owner_done_by_hand(
            session_id,
            &t.bundle_id,
            format!(
                "The owner handed {} back to you. Its text stays hidden until the sign-in form is gone. Take a fresh snapshot before you go on: the app may look different now.",
                t.bundle_id
            ),
        );
    }
    Ok(())
}

/// The owner says that nothing secret is left in the app.
pub(super) fn clear(home: &Path, bundle_id: &str) -> Result<(), String> {
    let _one = one_at_a_time();
    // `*`: the list cannot be read, so it goes as a whole.
    let every = bundle_id == ALL && !steer::taken(home).is_empty();
    if every || steer::check_read(home, bundle_id).is_err() {
        return Err(HandsRefusalCode::EffectBlocked
            .format("you work in this app now; hand it back before you clear its sign-in lock"));
    }
    taint::clear(home, bundle_id)
}

/// Whether agents get no text, no picture and no act in this app now. When the helper can prove that the sign-in form is
/// gone, the lock ends here first. `under`: for whom the helper is asked. `left`: the time the caller still has.
pub(super) fn hides(home: &Path, bundle_id: &str, under: &Authority, left: Duration) -> bool {
    if !taint::locked(home, bundle_id) {
        return false;
    }
    let _one = one_at_a_time();
    if steer::check_read(home, bundle_id).is_err() {
        return true;
    }
    let of_app = |l: &taint::Lock| l.bundle_id.eq_ignore_ascii_case(bundle_id.trim());
    for lock in taint::locks(home)
        .unwrap_or_default()
        .iter()
        .filter(|l| of_app(l))
    {
        if let Err(e) = settle(home, lock, under, left.min(PROOF_WAIT)) {
            eprintln!("hands: the sign-in lock of {bundle_id} stays: {e}");
        }
    }
    taint::locked(home, bundle_id)
}

fn settle(
    home: &Path,
    lock: &taint::Lock,
    under: &Authority,
    wait: Duration,
) -> Result<(), String> {
    if lock.pid == 0 {
        // It waited for the next process of this app.
        let seen = ask(
            home,
            &lock.bundle_id,
            "sign_in_place",
            json!({}),
            under,
            wait,
        )?;
        return taint::add(home, seen.lock(lock.created_at_ms)).map(|_| ());
    }
    let Some(form) = &lock.form else {
        return Ok(());
    };
    let asked = json!({ "form": form.fingerprint_hash, "form_window": form.window });
    let proof = ask(home, &lock.bundle_id, "sign_in_form", asked, under, wait)?;
    if proof.gone && proof.lock(0).same_process(lock) {
        return taint::remove(home, lock);
    }
    Ok(())
}

/// The oldest helper that may take a picture now.
pub(super) fn picture_protocol(home: &Path, floor: u32) -> u32 {
    if taint::any(home) {
        floor.max(LOCKED_PICTURE_PROTOCOL)
    } else {
        floor
    }
}

/// Refuses a picture of a locked app, for the owner's window too: what it shows is kept and can be asked for.
pub(super) fn refuse_picture(home: &Path, bundle_id: &str) -> Result<(), String> {
    if taint::locked(home, bundle_id) {
        return Err(HandsRefusalCode::Handoff.format(
            "would_show_secret: there is no picture of this app until its sign-in lock ends",
        ));
    }
    Ok(())
}

/// `Window 2`, the name a labels-only helper gives in place of a title.
fn is_numbered(title: &str) -> bool {
    title
        .strip_prefix("Window ")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Takes every text and picture out of a labels-only reply, whatever the helper sent. The hashes go too: a guess of a
/// window's title or of a value could be checked against them.
pub(super) fn hide(data: &mut Value) {
    const TEXT_ROLES: &[&str] = &[
        "AXTextField",
        "AXTextArea",
        "AXSecureTextField",
        "AXSearchField",
        "AXComboBox",
    ];
    /// Their names are what the app lists: a mail, a person, the page of a tab.
    const LISTED_ROLES: &[&str] = &["AXRow", "AXCell", "AXOutlineRow", "AXTab"];
    match data {
        Value::Object(map) => {
            let secret = ["sha256", "witness_hash", "state_hash"];
            map.retain(|k, _| !k.starts_with("png_") && !secret.iter().any(|s| k.ends_with(s)));
            let role = map.get("role").and_then(Value::as_str).unwrap_or("");
            let typed = TEXT_ROLES.contains(&role);
            // A tab of a window or a page is a radio button with a subrole. Where none is given it can be a tab.
            let tab = match map.get("subrole").and_then(Value::as_str) {
                Some(subrole) => subrole == "AXTabButton",
                None => role == "AXRadioButton",
            };
            let listed = tab || LISTED_ROLES.contains(&role);
            if typed {
                map.insert("value".into(), json!(taint::HIDDEN));
            }
            if listed {
                for (k, v) in map.iter_mut() {
                    if matches!(k.as_str(), "title" | "label" | "description") && v != "" {
                        *v = json!(taint::HIDDEN);
                    }
                }
            }
            if let Some(Value::Array(windows)) = map.get_mut("windows") {
                for title in windows.iter_mut().filter_map(|w| w.get_mut("title")) {
                    if !title.as_str().is_some_and(is_numbered) {
                        *title = json!(taint::HIDDEN);
                    }
                }
            }
            for (k, v) in map.iter_mut() {
                let title = k == "window" || k.ends_with("window_title");
                match v {
                    Value::Null => {}
                    // A title is window text too; a labels-only helper gives a number.
                    Value::String(s) if title => {
                        if !is_numbered(s) {
                            *v = json!(taint::HIDDEN);
                        }
                    }
                    Value::String(_) | Value::Number(_)
                        if matches!(k.as_str(), "value" | "text" | "label_from") =>
                    {
                        *v = json!(taint::HIDDEN);
                    }
                    _ => hide(v),
                }
            }
        }
        Value::Array(rows) => rows.iter_mut().for_each(hide),
        _ => {}
    }
}

/// What the owner's window shows of Takeovers and locks.
pub(super) fn pane_rows(home: &Path) -> (Vec<Value>, Vec<Value>) {
    let taken = steer::taken(home).iter().map(taken_row).collect();
    let name = |bundle: &str| {
        super::allowlist::AllowlistStore::with_lock(home, |s| Ok(s.known(bundle)?.cloned()))
            .ok()
            .flatten()
            .and_then(|r| r.app_name)
    };
    let mut locks: Vec<Value> = Vec::new();
    match taint::locks(home) {
        // The list cannot be read, so every app is locked: one row stands for all.
        None => locks.push(json!({ "bundle_id": ALL })),
        Some(all) => {
            for l in all {
                if !locks
                    .iter()
                    .any(|row| row["bundle_id"] == l.bundle_id.as_str())
                {
                    locks.push(json!({ "bundle_id": l.bundle_id, "app_name": name(&l.bundle_id) }));
                }
            }
        }
    }
    (taken, locks)
}

fn taken_row(t: &Taken) -> Value {
    json!({
        "session_id": t.session_id,
        "bundle_id": t.bundle_id,
        "app_name": t.place.app_name,
        "since_ms": t.since_ms,
    })
}

#[cfg(test)]
#[path = "signin_tests.rs"]
mod tests;
