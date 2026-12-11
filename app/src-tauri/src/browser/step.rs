//! Witnessed Steps, the app's half (the core's is `nunchiro-core` `browser::step`). Before a click or a key runs, the
//! app reads the control it would press from the live page (`snapshot.js` `witness`), never from the agent:
//! - a control that commits (send, post, delete, confirm...) is not pressed; its evidence goes to the core, which raises
//!   a Step card: the control's label, up to 20 plain fields, a PNG crop and the page's state hash;
//! - a control that can move money is Pay: the owner gets the real page (Take control) and nothing is pressed;
//! - with the owner's yes the core sends the state hash back, and the act runs only while the page still hashes to it.
//!
//! In a space bound to a named profile (the owner's own sign-ins), an acting verb runs only under the owner's lease on
//! the page's host. The sign-in courtesy (a submit with an empty password goes to the owner) lives here too.
use super::*;
use sha2::{Digest, Sha256};

/// The largest crop sent: its base64 stays under the answer budget and the core's frame.
const SHOT_MAX: usize = 256 * 1024;
/// A crop at most this tall and wide (points).
const CROP_MAX: (f64, f64) = (900.0, 600.0);
const STEP_STALE: &str = "step_stale";
/// The chip's reason while the owner pays by hand.
pub(super) const PAY: &str = "this page asks to pay: pay by hand, Nunchiro presses nothing";
pub(super) const LEASE_NEEDED: &str = "lease_needed:";

/// The core's additions to a job: the state hash of the owner's yes, and the host of the lease in force.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Grant {
    #[serde(default)]
    pub(super) witness: Option<String>,
    #[serde(default)]
    pub(super) lease: Option<String>,
}

/// Whether the lease covers `host`: the exact host it names (both lower-case punycode), never a subdomain.
pub(super) fn leased(host: &str, lease: Option<&str>) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    !host.is_empty() && lease.is_some_and(|l| l.trim_end_matches('.').eq_ignore_ascii_case(&host))
}

/// In a bound profile's space an acting verb on `host` runs only under the owner's lease on that exact host.
pub(super) fn need_lease(
    profile: Option<&view::ProfileRef>,
    host: &str,
    grant: &Grant,
) -> Result<(), String> {
    if profile.is_none() || leased(host, grant.lease.as_deref()) {
        return Ok(());
    }
    let host = if host.is_empty() { "<host>" } else { host };
    Err(format!(
        "{LEASE_NEEDED} acting on {host} in a bound profile needs the owner's lease on that exact host; nothing ran. Ask for one with `nunchiro browser lease {host} --note \"why\"`, then end your turn: the answer comes as a message"
    ))
}

/// In a bound profile's space an acting verb needs the owner's lease on the page's host.
pub(super) fn lease_gate(
    wv: &tauri::Webview,
    space: &str,
    profile: Option<&view::ProfileRef>,
    grant: &Grant,
) -> Result<(), String> {
    if profile.is_none() {
        return Ok(());
    }
    let nav = nav_state(wv, space)?;
    let host = nav["url"]
        .as_str()
        .and_then(|u| tauri::Url::parse(u).ok())
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_default();
    need_lease(profile, &host, grant)
}

/// A GET can confirm an action: going to an address with a query acts, so it needs the lease on its host. A `?` in a
/// fragment route (`#/confirm?id=1`) counts too, as in the core's `acts`.
pub(super) fn lease_for(
    profile: Option<&view::ProfileRef>,
    target: &tauri::Url,
    grant: &Grant,
) -> Result<(), String> {
    if target.as_str().contains('?') {
        return need_lease(profile, target.host_str().unwrap_or_default(), grant);
    }
    Ok(())
}

/// What the checks before a press allow.
pub(super) enum Go {
    /// Nothing was pressed: the answer is a Step's evidence or a pay hand-off.
    Ask(Value),
    /// Press now: a click at the point read with the check (`None` for a key).
    Press(Option<(f64, f64)>),
}

/// Before a click on `index`, or key `key` (Enter and Space only) on the focused element: the lease, then the witness.
/// The witness reads the click point in the same page call, under `control::gate` with the job's turn, and nothing
/// moves the page between it and the press (the caller presses next, also under the gate).
pub(super) fn check(
    app: &AppHandle,
    wv: &tauri::Webview,
    turn: &control::Turn,
    profile: Option<&view::ProfileRef>,
    grant: &Grant,
    index: Option<u32>,
    key: Option<&str>,
) -> Result<Go, String> {
    let space = turn.space.as_str();
    lease_gate(wv, space, profile, grant)?;
    if index.is_none() && !matches!(key, Some("\r" | " ")) {
        return Ok(Go::Press(None));
    }
    let request = json!({"op": "witness", "i": index, "key": key});
    let w = match index {
        Some(_) => on_ref(space, wv, Some(turn), request)?,
        None => js_in(wv, Some(turn), request)?,
    };
    match decide(&w, grant.witness.as_deref()) {
        Decide::Press(at) => Ok(Go::Press(at)),
        Decide::Refuse(e) => Err(e),
        Decide::Pay => {
            give_to_owner(app, space, PAY.into());
            Ok(Go::Ask(
                json!({"pay": {"label": w["label"], "url": w["url"]}}),
            ))
        }
        Decide::Step(state) => {
            let png = shot::crop(wv, rect(&w["rect"]))?;
            if png.len() > SHOT_MAX {
                return Err(
                    "The picture of this step is too large to show the owner; nothing was pressed"
                        .into(),
                );
            }
            use base64::Engine;
            let png = base64::engine::general_purpose::STANDARD.encode(png);
            Ok(Go::Ask(
                json!({"step": {"label": w["label"], "fields": w["fields"], "png": png,
                "state": state, "url": w["url"]}}),
            ))
        }
    }
}

/// What the page's witness `w` and the state hash of the owner's yes (`witness`) say to do.
#[derive(Debug, PartialEq)]
pub(super) enum Decide {
    Press(Option<(f64, f64)>),
    /// The owner pays by hand; nothing is pressed, whatever yes there is.
    Pay,
    /// A Step card, with the page's state hash.
    Step(String),
    Refuse(String),
}

pub(super) fn decide(w: &Value, witness: Option<&str>) -> Decide {
    if let Some(c) = w["covered"].as_str() {
        let c: String = c.chars().filter(|c| !c.is_control()).take(80).collect();
        return Decide::Refuse(format!(
            "covered: the control is under {c} now; nothing was pressed. Take a snapshot"
        ));
    }
    let at = w["x"].as_f64().zip(w["y"].as_f64());
    let stale = |why: &str| {
        Decide::Refuse(format!(
            "{STEP_STALE}: {why} since the owner's yes; nothing was pressed. Take a snapshot; pressing it again asks the owner again"
        ))
    };
    if w["commit"] != true {
        return match witness {
            Some(_) => stale("the control no longer commits"),
            None => Decide::Press(at),
        };
    }
    if w["pay"] == true {
        return Decide::Pay;
    }
    let state = hash(w["state"].as_str().unwrap_or_default());
    match witness {
        Some(h) if h == state => Decide::Press(at),
        Some(_) => stale("the page changed"),
        None => Decide::Step(state),
    }
}

/// The SHA-256 of the page's state words, as hex.
pub(super) fn hash(state: &str) -> String {
    Sha256::digest(state.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The area to picture, in view points, within `CROP_MAX`.
pub(super) fn rect(r: &Value) -> mac::Rect {
    let n = |k: &str| {
        r[k].as_f64()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .max(0.0)
    };
    mac::Rect {
        origin: mac::Point {
            x: n("x"),
            y: n("y"),
        },
        size: mac::Point {
            x: n("w").clamp(1.0, CROP_MAX.0),
            y: n("h").clamp(1.0, CROP_MAX.1),
        },
    }
}

/// How often, and how far apart, the app tells the core that the owner took a page before it gives up.
const TAKEN_TRIES: u32 = 20;
const TAKEN_PAUSE: Duration = Duration::from_millis(250);

/// Calls `send` until the core answers Ok, at most `tries` times `pause` apart; whether it did.
pub(super) fn until_ack(
    tries: u32,
    pause: Duration,
    mut send: impl FnMut() -> Option<Value>,
) -> bool {
    for n in 0..tries {
        if send().is_some_and(|r| r.get("Ok").is_some()) {
            return true;
        }
        if n + 1 < tries {
            thread::sleep(pause);
        }
    }
    false
}

/// The core ends `space`'s lease and any yes not yet spent (`browser_taken`), retried until it acknowledges; whether
/// it did. Hand back waits for this, so a lost note never leaves a lease alive after the owner had the page.
pub(in crate::browser) fn end_lease(space: &str) -> bool {
    until_ack(TAKEN_TRIES, TAKEN_PAUSE, || {
        core(json!({"op": "browser_taken", "space": space}))
    })
}

/// The owner took control of `space`'s page: the core ends its lease now, off this thread.
pub(in crate::browser) fn taken(space: &str) {
    let space = space.to_string();
    thread::spawn(move || end_lease(&space));
}

/// The owner has the browser until pressing Hand back; the chip shows the reason. The `handoff` verb, a sign-in, a
/// payment and a site's permission prompt all come through here. A lease ends with it.
pub(in crate::browser) fn give_to_owner(app: &AppHandle, space: &str, reason: String) {
    let _ = app.emit("browser-handoff", json!({"space": space, "reason": reason}));
    control::take(app, space, Some(reason));
}

const SIGN_IN: &str = "this page asks for a password";

/// A courtesy, not the boundary (password fields are never listed, and no verb types outside a listed text
/// field). A click on a form's submit control, Enter in that form, or Space on a focused submit control, while its visible
/// password is still empty, would send a sign-in: the space goes to the owner instead of the action running. Reading the page,
/// filling the user name, Remember me and Forgot password stay the agent's. `button`: only a focused submit control counts.
pub(super) fn sign_in(
    app: &AppHandle,
    wv: &tauri::Webview,
    space: &str,
    index: Option<u32>,
    button: bool,
) -> Result<Option<Value>, String> {
    let request = json!({"op": "signin", "i": index, "button": button});
    let asked = match index {
        Some(_) => on_ref(space, wv, None, request)?,
        None => js(wv, request)?,
    }["signin"]
        == true;
    Ok(asked.then(|| {
        give_to_owner(app, space, SIGN_IN.into());
        json!({"done": format!("the owner has the browser for: {SIGN_IN}")})
    }))
}

/// Debug builds only, for `tests/scenario/browser_tasks.py`: plays the owner at a login handoff (types the password the test
/// gives into the page's password field through the same native input, then Enter). Release builds have no such path.
#[cfg(debug_assertions)]
pub(super) fn test_owner(app: &AppHandle, space: &str, secret: &str) -> Result<(), String> {
    let wv = current(app, space)?;
    let p = js(&wv, json!({"op": "password"}))?;
    if p["focused"] != true {
        return Err(
            "The password field would not take the keyboard focus; nothing was typed".into(),
        );
    }
    let (x, y) = (
        p["x"].as_f64().ok_or("no password field")?,
        p["y"].as_f64().unwrap_or(0.0),
    );
    let before = key(&wv, false);
    let secret = secret.to_string();
    native(&wv, None, move |n| {
        n.click(x, y);
        n.insert(&secret);
        n.key(keys::of("Enter").expect("listed"));
    })?;
    settle(&wv, before, true);
    Ok(())
}
