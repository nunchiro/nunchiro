//! Owner-window WebSocket routing for `nunchiro_wire` domain sub-enums (`BrowserReq`, `StepReq`,
//! `PageReq`, `HandsReq`). Paired browser connections are refused earlier by `http/browser.rs::allowed`.
use super::remote_tab::Registry;
use crate::api::{Reply, Response};
use nunchiro_safety::authorize::{CallerClass, authorize};
use nunchiro_wire::{
    BROWSER_ALL_OPS, BrowserReq, HANDS_ALL_OPS, HandsReply, HandsReq, PAGE_ALL_OPS, PageReq,
    STEP_ALL_OPS, StepReq, WireResponse,
};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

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
    Hands,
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
    } else if HANDS_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Hands)
    } else {
        None
    }
}

enum WindowFrame {
    /// Instant owner-window frame handled inline on the WebSocket serve loop.
    Inline(Value),
    /// Blocking owner-window Hands frame (`WitnessPick`) that runs off-loop via `jobs.spawn_result`.
    AsyncHands { id: u64, req: HandsReq },
}

fn run_owner_window_hands(
    registry: &Registry,
    home: &Path,
    req: HandsReq,
) -> WireResponse<HandsReply> {
    match req {
        req @ (HandsReq::PaneState
        | HandsReq::KillSwitch { .. }
        | HandsReq::WitnessShot { .. }
        | HandsReq::WitnessPick { .. }
        | HandsReq::LiveStreamStart { .. }
        | HandsReq::LiveStreamStop { .. }
        | HandsReq::LiveFrame { .. }) => authorize(req, CallerClass::OwnerWindow)
            .map_err(|e| e.to_string())
            .and_then(|authed| {
                crate::server::hands::handle_owner_window_hands(
                    registry,
                    home,
                    authed.into_request(),
                )
            }),
        _ => Err(nunchiro_wire::HandsRefusalCode::PermissionDenied.format(
            "owner window websocket only allows hands pane, kill switch, witness, and live stream control ops",
        )),
    }
}

fn try_route_window_frame(text: &str, registry: &Registry, home: &Path) -> Option<WindowFrame> {
    if let Ok(frame) = serde_json::from_str::<super::EditFrame>(text) {
        let response = crate::scrollback_edit::run(home, registry, frame.request);
        return Some(WindowFrame::Inline(
            serde_json::json!({ "id": frame.id, "response": response }),
        ));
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
            Some(WindowFrame::Inline(
                serde_json::json!({ "id": frame.id, "response": response }),
            ))
        }
        Domain::Page => {
            let frame = serde_json::from_str::<WindowWireFrame<PageReq>>(text).ok()?;
            let response: Response = authorize(frame.request, CallerClass::OwnerWindow)
                .map_err(|e| e.to_string())
                .and_then(|authed| {
                    crate::pages::dispatch::run(registry, home, None, authed.into_request())
                });
            Some(WindowFrame::Inline(
                serde_json::json!({ "id": frame.id, "response": response }),
            ))
        }
        Domain::Browser => {
            let frame = serde_json::from_str::<WindowWireFrame<BrowserReq>>(text).ok()?;
            let response: Response = match authorize(frame.request, CallerClass::OwnerWindow) {
                Ok(authed) => match authed.into_request() {
                    BrowserReq::BrowserTaken { .. } => Err("served before dispatch".into()),
                    BrowserReq::Browser { .. }
                    | BrowserReq::BrowserNext
                    | BrowserReq::BrowserDone { .. } => {
                        Err("browser verbs run only on the owner socket".into())
                    }
                },
                Err(_) => Err("browser verbs run only on the owner socket".into()),
            };
            Some(WindowFrame::Inline(
                serde_json::json!({ "id": frame.id, "response": response }),
            ))
        }
        Domain::Hands => {
            let frame = serde_json::from_str::<WindowWireFrame<HandsReq>>(text).ok()?;
            if matches!(
                frame.request,
                HandsReq::WitnessPick { .. }
                    | HandsReq::LiveStreamStart { .. }
                    | HandsReq::LiveStreamStop { .. }
            ) {
                return Some(WindowFrame::AsyncHands {
                    id: frame.id,
                    req: frame.request,
                });
            }
            let response = run_owner_window_hands(registry, home, frame.request);
            Some(WindowFrame::Inline(
                serde_json::json!({ "id": frame.id, "response": response }),
            ))
        }
    }
}

/// Dispatches an owner-window WebSocket frame (`EditFrame`, `BrowserReq`, `StepReq`, `PageReq`,
/// `HandsReq`). `HandsReq::WitnessPick` runs off-loop via `jobs.spawn_result` so `hands_kill_switch`
/// and session output never stall behind an open macOS window picker. Returns `None` when `text`
/// belongs to legacy `Frame`, `Some(None)` when spawned off-loop, or `Some(Some(out))` for an
/// immediate reply.
pub(super) fn try_dispatch(
    text: &str,
    registry: &Registry,
    home: &Path,
    jobs: &mut super::Jobs,
) -> Option<Option<Value>> {
    match try_route_window_frame(text, registry, home)? {
        WindowFrame::Inline(out) => Some(Some(out)),
        WindowFrame::AsyncHands { id, req } => {
            let (registry, home) = (registry.clone(), home.to_path_buf());
            Some(jobs.spawn_result(id, move || run_owner_window_hands(&registry, &home, req)))
        }
    }
}

/// Synchronous test helper that executes both inline and off-loop window frames.
#[cfg(test)]
pub(crate) fn try_handle_window_frame(
    text: &str,
    registry: &Registry,
    home: &Path,
) -> Option<Value> {
    match try_route_window_frame(text, registry, home)? {
        WindowFrame::Inline(out) => Some(out),
        WindowFrame::AsyncHands { id, req } => {
            let response = run_owner_window_hands(registry, home, req);
            Some(serde_json::json!({ "id": id, "response": response }))
        }
    }
}
