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
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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
    /// Blocking owner-window Hands frame (the window picker, a live stream, a lease Yes, a sign-in) that runs off-loop via `jobs.spawn_result`.
    AsyncHands { id: u64, req: HandsReq },
}

fn run_owner_window_hands(
    registry: &Registry,
    stopping: &AtomicBool,
    home: &Path,
    req: HandsReq,
) -> WireResponse<HandsReply> {
    if !crate::hands::is_owner_window_op(&req) {
        return Err(crate::server::hands::not_for_the_window());
    }
    let authed = authorize(req, CallerClass::OwnerWindow).map_err(|e| e.to_string())?;
    match authed.into_request() {
        HandsReq::LeaseAllow { card_id, read_text } => {
            crate::server::hands::allow_lease(registry, stopping, card_id, read_text)
        }
        req => crate::server::hands::handle_owner_window_hands(registry, home, req),
    }
}

fn try_route_window_frame(
    text: &str,
    registry: &Registry,
    stopping: &AtomicBool,
    home: &Path,
) -> Option<WindowFrame> {
    if let Ok(frame) = serde_json::from_str::<super::EditFrame>(text) {
        let response = crate::scrollback_edit::run(home, registry, frame.request);
        return Some(WindowFrame::Inline(super::refusal::reply_frame(
            frame.id, &response,
        )));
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
            Some(WindowFrame::Inline(super::refusal::reply_frame(
                frame.id, &response,
            )))
        }
        Domain::Page => {
            let frame = serde_json::from_str::<WindowWireFrame<PageReq>>(text).ok()?;
            let response: Response = authorize(frame.request, CallerClass::OwnerWindow)
                .map_err(|e| e.to_string())
                .and_then(|authed| {
                    crate::pages::dispatch::run(registry, home, None, authed.into_request())
                });
            Some(WindowFrame::Inline(super::refusal::reply_frame(
                frame.id, &response,
            )))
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
            Some(WindowFrame::Inline(super::refusal::reply_frame(
                frame.id, &response,
            )))
        }
        Domain::Hands => {
            let frame = serde_json::from_str::<WindowWireFrame<HandsReq>>(text).ok()?;
            if matches!(
                frame.request,
                HandsReq::WitnessPick { .. }
                    | HandsReq::LiveStreamStart { .. }
                    | HandsReq::LeaseAllow { .. }
                    | HandsReq::Takeover { .. }
                    | HandsReq::SignInPlace { .. }
                    | HandsReq::HandBack { .. }
                    | HandsReq::ClearSignInLock { .. }
            ) {
                return Some(WindowFrame::AsyncHands {
                    id: frame.id,
                    req: frame.request,
                });
            }
            let response = run_owner_window_hands(registry, stopping, home, frame.request);
            Some(WindowFrame::Inline(super::refusal::reply_frame(
                frame.id, &response,
            )))
        }
    }
}

/// Dispatches an owner-window WebSocket frame (`EditFrame`, `BrowserReq`, `StepReq`, `PageReq`,
/// `HandsReq`). A Hands request that waits for the helper runs off-loop via `jobs.spawn_result` so `hands_kill_switch`
/// and session output never stall behind it, such as an open macOS window picker. Returns `None` when `text`
/// belongs to legacy `Frame`, `Some(None)` when spawned off-loop, or `Some(Some(out))` for an
/// immediate reply.
pub(super) fn try_dispatch(
    text: &str,
    registry: &Registry,
    stopping: &Arc<AtomicBool>,
    home: &Path,
    jobs: &mut super::Jobs,
) -> Option<Option<Value>> {
    match try_route_window_frame(text, registry, stopping, home)? {
        WindowFrame::Inline(out) => Some(Some(out)),
        WindowFrame::AsyncHands { id, req } => {
            let (registry, stopping) = (registry.clone(), stopping.clone());
            let home = home.to_path_buf();
            Some(jobs.spawn_result(id, move || {
                run_owner_window_hands(&registry, &stopping, &home, req)
            }))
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
    let stopping = AtomicBool::new(false);
    match try_route_window_frame(text, registry, &stopping, home)? {
        WindowFrame::Inline(out) => Some(out),
        WindowFrame::AsyncHands { id, req } => {
            let response = run_owner_window_hands(registry, &stopping, home, req);
            Some(super::refusal::reply_frame(id, &response))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These wait for a helper that can take 25 seconds, and the loop has to take the owner's stop meanwhile.
    #[test]
    fn a_hands_request_that_can_wait_for_the_helper_never_runs_on_the_serve_loop() {
        let home = std::env::temp_dir().join(format!("wd-{}", crate::store::new_id().unwrap()));
        std::fs::create_dir_all(&home).unwrap();
        let registry: Registry = Arc::new(std::sync::Mutex::new(
            crate::sessions::Sessions::open(&home).unwrap(),
        ));
        let off_loop = |request: Value| {
            let frame = serde_json::json!({ "id": 1, "request": request }).to_string();
            let route = try_route_window_frame(&frame, &registry, &AtomicBool::new(false), &home);
            matches!(route.unwrap(), WindowFrame::AsyncHands { .. })
        };
        let app = "com.apple.TextEdit";
        for request in [
            serde_json::json!({ "op": "hands_takeover", "session_id": "s", "bundle_id": app }),
            serde_json::json!({ "op": "hands_sign_in_place", "session_id": "s", "bundle_id": app }),
            serde_json::json!({ "op": "hands_hand_back", "session_id": "s", "bundle_id": app }),
            serde_json::json!({ "op": "hands_clear_sign_in_lock", "bundle_id": app }),
            serde_json::json!({ "op": "hands_witness_pick", "bundle_id": app }),
            serde_json::json!({ "op": "hands_live_stream_start", "bundle_id": app }),
        ] {
            assert!(off_loop(request.clone()), "{request}");
        }
        assert!(
            !off_loop(serde_json::json!({ "op": "hands_kill_switch" })),
            "the stop waits for nobody"
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
