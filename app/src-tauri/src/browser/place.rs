//! The address the owner reads on the control chip while they have a browser: the origin of the page that view committed
//! last. WebKit says it (`didCommitNavigation`), never the page and never the agent. WKWebView.URL is the address of a
//! page still on its way during a load, so it is not read here.
use super::{agent, control};
use nunchiro_vocab::WebPlace;
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard};
use tauri::webview::PageLoadEvent;

struct Page {
    space: String,
    label: String,
    origin: String,
    /// The origin when the owner took the space, or the first one of a tab that opened since then.
    first: Option<String>,
}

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

fn note(space: &str, label: &str, origin: String) {
    let held = control::held(space);
    let mut all = pages();
    let at = all.iter().position(|p| p.label == label);
    let first = match at.map(|i| all.swap_remove(i)) {
        Some(old) => old.first,
        None => held.then(|| origin.clone()),
    };
    all.push(Page {
        space: space.into(),
        label: label.into(),
        origin,
        first,
    });
}

/// The owner takes the space: what its tabs show now is where they began.
pub(super) fn begin(space: &str) {
    for p in pages().iter_mut().filter(|p| p.space == space) {
        p.first = Some(p.origin.clone());
    }
}

pub(super) fn forget(space: &str) {
    pages().retain(|p| p.space != space);
}

/// `place` and `moved` of the tab the owner acts on, added to the control state. Nothing before its first page.
pub(super) fn add_to(state: &mut Value, space: &str) {
    let label = agent::current_label(space);
    if let Some(p) = pages().iter().find(|p| p.label == label) {
        state["place"] = json!(WebPlace::read(Some(&p.origin), Some(&p.origin)));
        state["moved"] = json!(p.first.as_ref().is_some_and(|f| *f != p.origin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(space: &str, url: &str) {
        let url = tauri::Url::parse(url).unwrap();
        let label = agent::current_label(space);
        note(space, &label, url.origin().ascii_serialization());
    }

    fn shown(space: &str) -> Value {
        let mut state = json!({});
        add_to(&mut state, space);
        state
    }

    #[test]
    fn the_chip_shows_the_committed_origin_and_says_when_it_changed() {
        let space = "t-place";
        assert_eq!(shown(space), json!({}), "no page yet");
        go(space, "https://login.example.co.uk/a?token=1");
        control::held_by_owner(space);
        begin(space);
        let at = shown(space);
        assert_eq!(at["place"]["state"], "ok");
        assert_eq!(at["place"]["site"]["domain"], "example.co.uk");
        assert_eq!(at["moved"], false);
        assert!(!at.to_string().contains("token"), "{at}");

        go(space, "https://login.example.co.uk/next");
        assert_eq!(shown(space)["moved"], false, "the same site");
        go(space, "https://xn--pple-43d.com/");
        let at = shown(space);
        assert_eq!(
            (&at["moved"], &at["place"]["site"]["idn"]),
            (&json!(true), &json!(true))
        );
        go(space, "http://login.example.co.uk/");
        assert_eq!(shown(space)["place"]["state"], "http");
        go(space, "about:blank");
        assert_eq!(shown(space)["place"]["state"], "unread");
        begin(space);
        assert_eq!(shown(space)["moved"], false, "a new takeover starts there");
        forget(space);
        assert_eq!(shown(space), json!({}));
    }
}
