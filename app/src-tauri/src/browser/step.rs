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
    match grant.lease.as_deref() {
        Some(l) if !host.is_empty() && view::host_matches(&host, l) => Ok(()),
        _ => Err(format!(
            "{LEASE_NEEDED} acting on this page of a bound profile needs the owner's lease; nothing ran. Ask with `nunchiro browser lease <host> --note \"why\"` and end your turn"
        )),
    }
}

/// Before a click on `index`, or key `key` (Enter and Space only) on the focused element: the lease, then the witness.
pub(super) fn check(
    app: &AppHandle,
    wv: &tauri::Webview,
    space: &str,
    profile: Option<&view::ProfileRef>,
    grant: &Grant,
    index: Option<u32>,
    key: Option<&str>,
) -> Result<Option<Value>, String> {
    lease_gate(wv, space, profile, grant)?;
    if index.is_none() && !matches!(key, Some("\r" | " ")) {
        return Ok(None);
    }
    gate(app, wv, space, index, key, grant.witness.as_deref())
}

/// What a click on `index`, or key `key` on the focused element, may do now. `Ok(None)`: press it. `Ok(Some(answer))`:
/// nothing was pressed; the answer is a Step's evidence or a pay hand-off. `Err`: refused (`step_stale`).
fn gate(
    app: &AppHandle,
    wv: &tauri::Webview,
    space: &str,
    index: Option<u32>,
    key: Option<&str>,
    witness: Option<&str>,
) -> Result<Option<Value>, String> {
    let request = json!({"op": "witness", "i": index, "key": key});
    let w = match index {
        Some(_) => on_ref(space, wv, None, request)?,
        None => js(wv, request)?,
    };
    let stale = |why: &str| {
        Err(format!(
            "{STEP_STALE}: {why} since the owner's yes; nothing was pressed. Take a snapshot; pressing it again asks the owner again"
        ))
    };
    if w["commit"] != true {
        return match witness {
            Some(_) => stale("the control no longer commits"),
            None => Ok(None),
        };
    }
    if w["pay"] == true {
        give_to_owner(app, space, PAY.into());
        return Ok(Some(json!({"pay": {"label": w["label"], "url": w["url"]}})));
    }
    let state = hash(w["state"].as_str().unwrap_or_default());
    match witness {
        Some(h) if h == state => Ok(None),
        Some(_) => stale("the page changed"),
        None => {
            let png = shot::crop(wv, rect(&w["rect"]))?;
            if png.len() > SHOT_MAX {
                return Err(
                    "The picture of this step is too large to show the owner; nothing was pressed"
                        .into(),
                );
            }
            use base64::Engine;
            let png = base64::engine::general_purpose::STANDARD.encode(png);
            Ok(Some(
                json!({"step": {"label": w["label"], "fields": w["fields"], "png": png,
                "state": state, "url": w["url"]}}),
            ))
        }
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

/// The owner took control of `space`'s page: the core ends its lease now (`browser_taken`), off this thread.
pub(in crate::browser) fn taken(space: &str) {
    let space = space.to_string();
    thread::spawn(move || core(json!({"op": "browser_taken", "space": space})));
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
