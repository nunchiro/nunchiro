//! Owner-window WebSocket routing for `nunchiro_wire` domain sub-enums (`BrowserReq`, `StepReq`,
//! `PageReq`). Paired browser connections are refused earlier by `http/browser.rs::allowed`.
use crate::api::{Reply, Response};
use crate::sessions::Sessions;
use nunchiro_safety::authorize::{CallerClass, authorize};
use nunchiro_wire::{BROWSER_ALL_OPS, BrowserReq, PAGE_ALL_OPS, PageReq, STEP_ALL_OPS, StepReq};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowWireFrame<T> {
    id: u64,
    request: T,
}

#[derive(Clone, Copy)]
enum Domain {
    Browser,
    Step,
    Page,
}

fn peek_frame_domain(text: &str) -> Option<Domain> {
    #[derive(Deserialize)]
    struct PeekReq {
        op: Option<String>,
    }
    #[derive(Deserialize)]
    struct PeekFrame {
        request: Option<PeekReq>,
    }
    let op = serde_json::from_str::<PeekFrame>(text).ok()?.request?.op?;
    if BROWSER_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Browser)
    } else if STEP_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Step)
    } else if PAGE_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Page)
    } else {
        None
    }
}

/// Dispatches an inline owner-window WebSocket frame (`EditFrame` or migrated `BrowserReq`,
/// `StepReq`, `PageReq`). Returns `None` when `text` belongs to legacy `Frame`.
pub(super) fn try_handle_window_frame(
    text: &str,
    registry: &Arc<Mutex<Sessions>>,
    home: &Path,
) -> Option<Value> {
    if let Ok(frame) = serde_json::from_str::<super::EditFrame>(text) {
        let response = crate::scrollback_edit::run(home, registry, frame.request);
        return Some(serde_json::json!({ "id": frame.id, "response": response }));
    }
    let domain = peek_frame_domain(text)?;
    match domain {
        Domain::Step => {
            let frame = serde_json::from_str::<WindowWireFrame<StepReq>>(text).ok()?;
            let response: Response = authorize(frame.request, CallerClass::OwnerWindow)
                .map_err(|e| e.to_string())
                .and_then(|authed| match authed.into_request() {
                    StepReq::StepShot { sha } => crate::browser::step::shot_b64(home, &sha)
                        .map(|png_b64| Reply::StepShot { png_b64 }),
                });
            Some(serde_json::json!({ "id": frame.id, "response": response }))
        }
        Domain::Page => {
            let frame = serde_json::from_str::<WindowWireFrame<PageReq>>(text).ok()?;
            let response: Response = authorize(frame.request, CallerClass::OwnerWindow)
                .map_err(|e| e.to_string())
                .and_then(|authed| {
                    crate::pages::dispatch::run(registry, home, None, authed.into_request())
                });
            Some(serde_json::json!({ "id": frame.id, "response": response }))
        }
        Domain::Browser => {
            let frame = serde_json::from_str::<WindowWireFrame<BrowserReq>>(text).ok()?;
            let response: Response = authorize(frame.request, CallerClass::OwnerWindow)
                .map_err(|_| "browser verbs run only on the owner socket".to_string())
                .map(|authed| match authed.into_request() {
                    BrowserReq::BrowserTaken { space } => {
                        crate::browser::step::end(home, &space);
                        Reply::Ack
                    }
                    BrowserReq::Browser { .. }
                    | BrowserReq::BrowserNext
                    | BrowserReq::BrowserDone { .. } => {
                        unreachable!("OwnerWindow authorization only permits BrowserTaken")
                    }
                });
            Some(serde_json::json!({ "id": frame.id, "response": response }))
        }
    }
}
