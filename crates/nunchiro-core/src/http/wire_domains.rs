//! Owner-window WebSocket routing for `nunchiro_wire` domain sub-enums (`BrowserReq`, `StepReq`,
//! `PageReq`, `HandsReq`). Paired browser connections are refused earlier by `http/browser.rs::allowed`.
use super::remote_tab::Registry;
use crate::api::{Reply, Response};
use nunchiro_safety::authorize::{CallerClass, authorize};
use nunchiro_wire::{
    BOT_SKILL_ALL_OPS, BROWSER_ALL_OPS, BotSkillReq, BrowserReq, HANDS_ALL_OPS, HandsReply,
    HandsReq, PAGE_ALL_OPS, PROVIDER_ALL_OPS, PageReq, ProviderReply, ProviderReq,
    ROLE_SKILL_ALL_OPS, RoleSkillReq, STEP_ALL_OPS, StepReq, WireResponse,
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
    BotSkills,
    RoleSkills,
    Providers,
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
    } else if BOT_SKILL_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::BotSkills)
    } else if ROLE_SKILL_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::RoleSkills)
    } else if PROVIDER_ALL_OPS.contains(&op.as_str()) {
        Some(Domain::Providers)
    } else {
        None
    }
}

enum WindowFrame {
    /// Instant owner-window frame handled inline on the WebSocket serve loop.
    Inline(Value),
    /// Blocking owner-window Hands frame (one that waits for the helper: the window picker, a live stream, a lease, step or fill Yes, a sign-in, the vault, the Mac apps page) that runs off-loop via `jobs.spawn_result`.
    AsyncHands { id: u64, req: HandsReq },
    /// Owner-window local bot-skills I/O frame that runs off-loop via `jobs.spawn_result`.
    AsyncBotSkills { id: u64, req: BotSkillReq },
    /// Owner-window native provider frame (OpenRouter PKCE, Keychain, credits) that runs off-loop via `jobs.spawn_result`.
    AsyncProviders { id: u64, req: ProviderReq },
    /// Owner-window frame for the skills of a role (it reads and copies files) that runs off-loop.
    AsyncRoleSkills(WindowWireFrame<RoleSkillReq>),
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
        HandsReq::FillAllow { card_id, item } => {
            crate::server::hands::allow_fill(registry, stopping, &card_id, &item)
        }
        HandsReq::VaultList {
            card_id: Some(card_id),
        } => crate::server::hands::list_for_card(registry, home, &card_id),
        HandsReq::StepAllow { card_id, remember } => {
            crate::server::hands::allow_step(registry, stopping, card_id, remember)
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
                    | HandsReq::FillAllow { .. }
                    | HandsReq::SecretSheet { .. }
                    | HandsReq::SecretSheetState { .. }
                    | HandsReq::CodePanel { .. }
                    | HandsReq::VaultList { .. }
                    | HandsReq::VaultRemove { .. }
                    | HandsReq::VaultWipe
                    | HandsReq::Takeover { .. }
                    | HandsReq::SignInPlace { .. }
                    | HandsReq::HandBack { .. }
                    | HandsReq::ClearSignInLock { .. }
                    | HandsReq::StepAllow { .. }
                    | HandsReq::MacAppChange { .. }
                    | HandsReq::MacAppIcon { .. }
                    | HandsReq::RunningApps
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
        Domain::BotSkills => {
            let frame = serde_json::from_str::<WindowWireFrame<BotSkillReq>>(text).ok()?;
            Some(WindowFrame::AsyncBotSkills {
                id: frame.id,
                req: frame.request,
            })
        }
        Domain::RoleSkills => (serde_json::from_str(text).ok()).map(WindowFrame::AsyncRoleSkills),
        Domain::Providers => {
            let frame = serde_json::from_str::<WindowWireFrame<ProviderReq>>(text).ok()?;
            Some(WindowFrame::AsyncProviders {
                id: frame.id,
                req: frame.request,
            })
        }
    }
}

fn run_owner_window_bot_skills(
    home: &Path,
    req: BotSkillReq,
) -> WireResponse<nunchiro_wire::BotSkillReply> {
    let authed = authorize(req, CallerClass::OwnerWindow).map_err(|e| e.to_string())?;
    crate::team::bot_skills::handle_owner_request(home, authed.into_request())
}

fn run_owner_window_providers(home: &Path, req: ProviderReq) -> WireResponse<ProviderReply> {
    let authed = authorize(req, CallerClass::OwnerWindow).map_err(|e| e.to_string())?;
    crate::providers::openrouter::handle_request(home, authed.into_request())
}

fn run_owner_window_role_skills(registry: &Registry, req: RoleSkillReq) -> Response {
    let authed = authorize(req, CallerClass::OwnerWindow).map_err(|e| e.to_string())?;
    crate::sessions::role_skills::dispatch(registry, None, authed.into_request())
}

/// Dispatches an owner-window WebSocket frame (`EditFrame`, `BrowserReq`, `StepReq`, `PageReq`,
/// `HandsReq`, `BotSkillReq`, `ProviderReq`). A Hands, bot-skills, or provider request runs
/// off-loop via `jobs.spawn_result` so `hands_kill_switch` and session output never stall behind
/// disk or helper I/O. Returns `None` when `text` belongs to legacy `Frame`, `Some(None)` when
/// spawned off-loop, or `Some(Some(out))` for an immediate reply.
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
        WindowFrame::AsyncBotSkills { id, req } => {
            let home = home.to_path_buf();
            Some(jobs.spawn_result(id, move || run_owner_window_bot_skills(&home, req)))
        }
        WindowFrame::AsyncProviders { id, req } => {
            let home = home.to_path_buf();
            Some(jobs.spawn_result(id, move || run_owner_window_providers(&home, req)))
        }
        WindowFrame::AsyncRoleSkills(frame) => {
            let registry = registry.clone();
            let run = move || run_owner_window_role_skills(&registry, frame.request);
            Some(jobs.spawn_result(frame.id, run))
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
        WindowFrame::AsyncBotSkills { id, req } => {
            let response = run_owner_window_bot_skills(home, req);
            Some(super::refusal::reply_frame(id, &response))
        }
        WindowFrame::AsyncProviders { id, req } => {
            let response = run_owner_window_providers(home, req);
            Some(super::refusal::reply_frame(id, &response))
        }
        WindowFrame::AsyncRoleSkills(frame) => {
            let response = run_owner_window_role_skills(registry, frame.request);
            Some(super::refusal::reply_frame(frame.id, &response))
        }
    }
}

#[cfg(test)]
#[path = "wire_domains_tests.rs"]
mod tests;
