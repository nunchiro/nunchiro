//! Request dispatch helpers for `BotTemplates`, `BotTemplateInstall`, and `BotExport` (owner and session callers).
//!
//! All disk reads (`Bundle::from_dir`, `import::load_dir`, `export_bot`) and `git` remote checks
//! (`detect_github_repo`) run strictly off `Mutex<Sessions>` via `dispatch_off_lock` and
//! `try_answer_off_lock`, matching `sessions/face.rs`.
use super::apply::{
    apply_card_with_review, commit_apply, commit_stage, load_apply_off_lock, load_builtin_off_lock,
    load_stage_off_lock, prepare_apply, prepare_stage, stage_card_with_mode,
};
use super::catalog;
use super::export::export_bot;
use crate::api::{Reply, Request, Response};
use crate::grants::Caller;
use crate::queue::{Answer, OwnerAsk};
use crate::sessions::Sessions;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Handles `BotTemplates` / `BotTemplateInstall` / `BotExport` off the registry lock (releasing `sessions` first).
/// Otherwise falls through to `Sessions::run_off_lock_io`.
#[allow(clippy::result_large_err)]
pub(crate) fn try_off_lock<'a>(
    sessions: MutexGuard<'a, Sessions>,
    home: &std::path::Path,
    registry: &Mutex<Sessions>,
    stopping: &AtomicBool,
    caller: Option<&Caller>,
    request: Request,
) -> Result<Response, (MutexGuard<'a, Sessions>, Request)> {
    if !matches!(
        request,
        Request::BotTemplates | Request::BotTemplateInstall { .. } | Request::BotExport { .. }
    ) {
        return Sessions::run_off_lock_io(sessions, home, request);
    }
    drop(sessions);
    if stopping.load(Ordering::SeqCst) {
        return Ok(Err("core is stopping".into()));
    }
    Ok(dispatch_off_lock(registry, caller, request))
}

/// Handles `Request::Answer` off the registry lock when it targets a waiting `OwnerAsk::Install` card.
pub(crate) fn try_answer_request_off_lock(
    registry: &Mutex<Sessions>,
    stopping: &AtomicBool,
    request: &Request,
) -> Option<Response> {
    if stopping.load(Ordering::SeqCst) {
        return None;
    }
    let Request::Approval(crate::api::ApprovalReq::Answer {
        item,
        answer,
        confirmed,
    }) = request
    else {
        return None;
    };
    try_answer_off_lock(registry, item, answer, *confirmed)
}

/// Runs an owner `Request::Answer` off the registry lock: template install cards run bundle and git
/// I/O off `Mutex<Sessions>`; other cards use the standard `past_busy_worktree` + `wake_goals` path.
pub(crate) fn answer_owner_off_lock(
    registry: &Mutex<Sessions>,
    stopping: &AtomicBool,
    request: Request,
) -> Response {
    if let Some(reply) = try_answer_request_off_lock(registry, stopping, &request) {
        return reply;
    }
    let reply = Sessions::past_busy_worktree(registry, |sessions| {
        if stopping.load(Ordering::SeqCst) {
            return Err("core is stopping".into());
        }
        sessions.handle(request.clone())
    })
    .map(|(_, reply)| reply);
    crate::team::wake_goals(registry);
    reply
}

/// Runs `Request::BotTemplates`, `Request::BotTemplateInstall`, and `Request::BotExport` with all
/// disk I/O and `git` subprocesses strictly off the session registry lock.
pub(crate) fn dispatch_off_lock(
    registry: &Mutex<Sessions>,
    caller: Option<&Caller>,
    request: Request,
) -> Response {
    match request {
        Request::BotTemplates => Ok(Reply::BotTemplates {
            templates: catalog::list_info(),
        }),
        Request::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        } => {
            if caller.is_some() && (item.is_some() || confirmed || review_all) {
                return Err(
                    "only the owner on this Mac may approve a template install card".into(),
                );
            }
            let res = match item {
                Some(id) => {
                    if !confirmed {
                        return Err(
                            "answer it on its card: the card shows all of what the yes applies"
                                .into(),
                        );
                    }
                    let plan = {
                        let sessions = registry
                            .lock()
                            .map_err(|_| "session registry unavailable".to_string())?;
                        prepare_apply(&sessions, &id, parts.as_deref(), review_all)?
                    };
                    let payload = load_apply_off_lock(plan)?;
                    let mut sessions = registry
                        .lock()
                        .map_err(|_| "session registry unavailable".to_string())?;
                    commit_apply(&mut sessions, payload)?
                }
                None if confirmed => {
                    let home = registry
                        .lock()
                        .map_err(|_| "session registry unavailable".to_string())?
                        .home()
                        .to_path_buf();
                    let payload = load_builtin_off_lock(
                        &home,
                        target.as_deref(),
                        place,
                        parts.as_deref(),
                        import,
                    )?;
                    let mut sessions = registry
                        .lock()
                        .map_err(|_| "session registry unavailable".to_string())?;
                    commit_apply(&mut sessions, payload)?
                }
                None => {
                    let plan = {
                        let sessions = registry
                            .lock()
                            .map_err(|_| "session registry unavailable".to_string())?;
                        prepare_stage(&sessions, target, place, parts, caller, import)?
                    };
                    let payload = load_stage_off_lock(plan)?;
                    let mut sessions = registry
                        .lock()
                        .map_err(|_| "session registry unavailable".to_string())?;
                    commit_stage(&mut sessions, payload)?
                }
            };
            Ok(Reply::BotTemplateInstall {
                item: res.item_id,
                hash: res.hash,
                installed: res.installed,
                bot_id: res.bot_id,
                dropped: res.dropped,
            })
        }
        Request::BotExport {
            bot,
            out_dir,
            with_memory,
        } => {
            let home = {
                let sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable".to_string())?;
                sessions.home().to_path_buf()
            };
            export_bot(&home, &bot, &out_dir, with_memory, caller).map(|r| Reply::BotExport {
                bot_id: r.bot_id,
                name: r.name,
                out_dir: r.out_dir,
                files: r.files,
            })
        }
        _ => unreachable!("dispatch_off_lock only dispatches template requests"),
    }
}

/// If `item_id` is a waiting `OwnerAsk::Install` card, handles `Request::Answer` with all bundle
/// and git I/O off the registry lock. Returns `None` for any other card or decision item.
pub(crate) fn try_answer_off_lock(
    registry: &Mutex<Sessions>,
    item_id: &str,
    answer: &Answer,
    confirmed: bool,
) -> Option<Response> {
    let yes = !matches!(answer, Answer::Deny | Answer::DenyWith { .. });
    let plan = {
        let mut sessions = match registry.lock() {
            Ok(s) => s,
            Err(_) => return Some(Err("session registry unavailable".into())),
        };
        let item = sessions.queue.owner_decision(item_id)?;
        if !matches!(item.owner, Some(OwnerAsk::Install { .. })) {
            return None;
        }
        if yes && !confirmed {
            return Some(Err(
                "answer it on its card: the card shows all of what the yes applies".into(),
            ));
        }
        match answer {
            Answer::AllowOnce => match prepare_apply(&sessions, item_id, None, false) {
                Ok(p) => p,
                Err(e) => return Some(Err(e)),
            },
            Answer::Deny | Answer::DenyWith { .. } => {
                return Some(
                    sessions
                        .queue
                        .answer_owner(|i| i.id == item_id)
                        .map(|_| Reply::Ack),
                );
            }
            _ => return Some(Err("an install card takes allow_once or deny".into())),
        }
    };
    let payload = match load_apply_off_lock(plan) {
        Ok(p) => p,
        Err(e) => return Some(Err(e)),
    };
    let mut sessions = match registry.lock() {
        Ok(s) => s,
        Err(_) => return Some(Err("session registry unavailable".into())),
    };
    Some(commit_apply(&mut sessions, payload).map(|_| Reply::Ack))
}

/// Dispatches `Request::BotTemplates`, `Request::BotTemplateInstall`, and `Request::BotExport` for the Mac owner window or CLI.
pub(crate) fn handle_owner(sessions: &mut Sessions, request: Request) -> Response {
    match request {
        Request::BotTemplates => Ok(Reply::BotTemplates {
            templates: catalog::list_info(),
        }),
        Request::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        } => {
            let res = match item {
                Some(id) => {
                    if !confirmed {
                        return Err(
                            "answer it on its card: the card shows all of what the yes applies"
                                .into(),
                        );
                    }
                    apply_card_with_review(sessions, &id, parts.as_deref(), review_all)?
                }
                None if confirmed => {
                    let payload = load_builtin_off_lock(
                        sessions.home(),
                        target.as_deref(),
                        place,
                        parts.as_deref(),
                        import,
                    )?;
                    commit_apply(sessions, payload)?
                }
                None => stage_card_with_mode(sessions, target, place, parts, None, import)?,
            };
            Ok(Reply::BotTemplateInstall {
                item: res.item_id,
                hash: res.hash,
                installed: res.installed,
                bot_id: res.bot_id,
                dropped: res.dropped,
            })
        }
        Request::BotExport {
            bot,
            out_dir,
            with_memory,
        } => export_bot(sessions.home(), &bot, &out_dir, with_memory, None).map(|r| {
            Reply::BotExport {
                bot_id: r.bot_id,
                name: r.name,
                out_dir: r.out_dir,
                files: r.files,
            }
        }),
        _ => unreachable!("handle_owner only dispatches template requests"),
    }
}

/// Dispatches `Request::BotTemplates`, `Request::BotTemplateInstall`, and `Request::BotExport` for a session caller.
pub(crate) fn handle_agent(
    sessions: &mut Sessions,
    caller: &Caller,
    request: &Request,
) -> Response {
    match request {
        Request::BotTemplates => Ok(Reply::BotTemplates {
            templates: catalog::list_info(),
        }),
        Request::BotTemplateInstall {
            target,
            place,
            item,
            parts,
            confirmed,
            import,
            review_all,
        } => {
            if item.is_some() || *confirmed || *review_all {
                return Err(
                    "only the owner on this Mac may approve a template install card".into(),
                );
            }
            stage_card_with_mode(
                sessions,
                target.clone(),
                place.clone(),
                parts.clone(),
                Some(caller),
                *import,
            )
            .map(|r| Reply::BotTemplateInstall {
                item: r.item_id,
                hash: r.hash,
                installed: r.installed,
                bot_id: r.bot_id,
                dropped: r.dropped,
            })
        }
        Request::BotExport {
            bot,
            out_dir,
            with_memory,
        } => export_bot(sessions.home(), bot, out_dir, *with_memory, Some(caller)).map(|r| {
            Reply::BotExport {
                bot_id: r.bot_id,
                name: r.name,
                out_dir: r.out_dir,
                files: r.files,
            }
        }),
        _ => unreachable!("handle_agent only dispatches template requests"),
    }
}
