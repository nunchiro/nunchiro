//! The address the owner reads on the control chip while they have a browser: the origin of the page that view committed
//! last. WebKit says it (`didCommitNavigation`), never the page and never the agent. WKWebView.URL is the address of a
//! page still on its way during a load, so it is not read here.
use super::{agent, control, frames};
use nunchiro_vocab::WebPlace;
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard};
use tauri::webview::PageLoadEvent;

struct Page {
    space: String,
    label: String,
    origin: String,
    /// The frame of another address that loaded last in this page. The owner may type into it, and the page around it
    /// decides where it lies, so both are shown. A frame that goes away or moves home keeps its place here until the
    /// page does: WebKit says nothing when a frame is taken out.
    frame: Option<String>,
    /// `origin` and `frame` when the owner took the space, or the first ones of a tab that opened since then.
    first: Option<(String, Option<String>)>,
    /// The pages of this view that had such a frame, by origin: (page, frame).
    framed: Vec<(String, String)>,
    /// The main frame was last asked to go back or forward. WebKit then shows the kept page with its frames and reports
    /// none of them, so they are read from `framed`.
    back: bool,
}

/// Different page origins remembered for each view; past it the oldest goes.
const FRAMED_MAX: usize = 64;

static PAGES: Mutex<Vec<Page>> = Mutex::new(Vec::new());

fn pages() -> MutexGuard<'static, Vec<Page>> {
    PAGES.lock().unwrap_or_else(|e| e.into_inner())
}

/// A view's `on_page_load` hook.
pub(super) fn committed(
    app: &tauri::AppHandle,
    space: &str,
    label: &str,
    event: PageLoadEvent,
    url: &tauri::Url,
) {
    if event == PageLoadEvent::Started {
        note(space, label, url.origin().ascii_serialization());
        control::refresh(app, space);
    }
}

pub(super) fn note(space: &str, label: &str, origin: String) {
    let held = control::held(space);
    let mut all = pages();
    let Some(p) = all.iter_mut().find(|p| p.label == label) else {
        all.push(Page {
            space: space.into(),
            label: label.into(),
            first: held.then(|| (origin.clone(), None)),
            origin,
            frame: None,
            framed: Vec::new(),
            back: false,
        });
        return;
    };
    p.frame = p
        .back
        .then(|| p.framed.iter().find(|(page, _)| *page == origin))
        .flatten()
        .map(|(_, frame)| frame.clone());
    p.origin = origin;
    p.back = false;
}

/// The main frame of `label` was asked to load something: `back` for the Back and Forward of its history.
pub(super) fn asked(label: &str, back: bool) {
    if let Some(p) = pages().iter_mut().find(|p| p.label == label) {
        p.back = back;
    }
}

/// A frame inside the page of `label` loads `url`, as WebKit reports it. A frame with no address of its own (`data:`, a
/// broken one) has the origin `null`, which reads as an address nobody can check.
pub(super) fn framed(label: &str, url: &str) {
    if url.starts_with("about:") {
        return; // a blank frame belongs to the page that made it
    }
    let origin = tauri::Url::parse(url).map_or("null".into(), |u| u.origin().ascii_serialization());
    let mut all = pages();
    let Some(p) = all.iter_mut().find(|p| p.label == label) else {
        return;
    };
    if origin == p.origin {
        return;
    }
    p.framed.retain(|(page, _)| *page != p.origin);
    if p.framed.len() >= FRAMED_MAX {
        p.framed.remove(0);
    }
    p.framed.push((p.origin.clone(), origin.clone()));
    p.frame = Some(origin);
}

/// The owner takes the space: what its tabs show now is where they began.
pub(super) fn begin(space: &str) {
    for p in pages().iter_mut().filter(|p| p.space == space) {
        p.first = Some((p.origin.clone(), p.frame.clone()));
    }
}

pub(super) fn forget(space: &str) {
    pages().retain(|p| p.space != space);
}

/// `place` and `moved` of the tab the owner acts on, added to the control state. Nothing before its first page.
pub(super) fn add_to(state: &mut Value, space: &str) {
    let label = agent::current_label(space);
    if let Some(p) = pages().iter().find(|p| p.label == label) {
        let near = p.frame.as_ref().unwrap_or(&p.origin);
        // Without the frame reports a frame of another address would pass for the page: say nothing is known instead.
        let near = frames::are_seen().then_some(near.as_str());
        state["place"] = json!(WebPlace::read(near, Some(&p.origin)));
        state["moved"] = json!(p.first.as_ref().is_some_and(|(origin, frame)| {
            *origin != p.origin || (p.frame.is_some() && *frame != p.frame)
        }));
    }
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
