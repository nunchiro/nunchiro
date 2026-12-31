//! Bot portrait sidecar session operations and owner-card approval handling.
//!
//! All `sips` image sanitization runs off the session registry lock: owner uploads and reads run
//! directly in `team::face::handle_request`, and agent proposals validate under lock, drop the
//! lock to sanitize and stage, then re-acquire the lock and re-validate before raising `FaceOffer`.
use super::*;
use crate::team::face;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Validated inputs captured under the registry lock before running `sips` off-lock.
pub(crate) struct PreparedFaceProposal {
    home: PathBuf,
    target_id: String,
    allowed_roots: Vec<PathBuf>,
    file: Option<String>,
    drawn: Option<(String, String)>,
}

/// Sanitized and staged payload ready to be committed as a `FaceOffer` card once the lock is retaken.
pub(crate) struct StagedFaceProposal {
    home: PathBuf,
    target_id: String,
    stage: Option<String>,
    sha256: Option<String>,
    drawn: Option<(String, String)>,
}

/// Runs sandboxed `sips` sanitization and staging strictly off the registry lock.
pub(crate) fn sanitize_and_stage(prep: PreparedFaceProposal) -> Result<StagedFaceProposal, String> {
    let (stage, sha256) = match prep.file.as_deref() {
        Some(path) => {
            let (png, sha) = face::sanitize_file(&prep.home, path, Some(&prep.allowed_roots))?;
            let stage_id = face::stage_image(&prep.home, &png, &sha)?;
            (Some(stage_id), Some(sha))
        }
        None => (None, None),
    };
    Ok(StagedFaceProposal {
        home: prep.home,
        target_id: prep.target_id,
        stage,
        sha256,
        drawn: prep.drawn,
    })
}

/// Runs `Request::BotFacePropose` off the registry lock (called from `server.rs`).
pub(crate) fn dispatch_propose(
    registry: &Arc<Mutex<Sessions>>,
    caller: Option<&crate::grants::Caller>,
    request: Request,
) -> Response {
    let agent = caller.ok_or(
        "a bot portrait is proposed from a bot's session; the owner sets one in the Bots view",
    )?;
    let Request::BotFacePropose {
        bot,
        file,
        accent,
        extra,
    } = request
    else {
        return Err("not a bot portrait proposal".into());
    };
    Sessions::propose_face_off_lock(
        registry,
        agent,
        &bot,
        file.as_deref(),
        accent.as_deref(),
        extra.as_deref(),
    )
}

/// Returns true for owner portrait ops (`BotFaceSet`, `BotFaceClear`, `BotFaceUpload`, `BotFaceGet`)
/// that execute completely off the registry lock.
pub(crate) fn is_owner_face_op(request: &Request) -> bool {
    matches!(
        request,
        Request::BotFaceSet { .. }
            | Request::BotFaceClear { .. }
            | Request::BotFaceUpload { .. }
            | Request::BotFaceGet { .. }
    )
}

impl Sessions {
    /// Returns true for requests routed to a bot's own seat (`BotOffer`, `BotFacePropose`,
    /// `TriggerPropose`, `BotMemory`).
    pub(super) fn is_bot_seat_call(&self, request: &Request) -> bool {
        matches!(
            request,
            Request::BotOffer { .. }
                | Request::BotFacePropose { .. }
                | Request::TriggerPropose { .. }
                | Request::BotMemory { .. }
                | Request::BotTemplates
                | Request::BotTemplateInstall { .. }
                | Request::BotExport { .. }
        )
    }

    pub(super) fn handle_bot_seat_call(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Response {
        match request {
            Request::BotOffer { name, job, why } => self.bot_offer(caller, name, job, why),
            Request::BotFacePropose { .. } => {
                Err("bot portrait proposal runs off the registry lock".into())
            }
            Request::TriggerPropose { .. } => self.trigger_propose(caller, request),
            Request::BotMemory { .. } => self.memory_op(caller, request),
            Request::BotTemplates
            | Request::BotTemplateInstall { .. }
            | Request::BotExport { .. } => {
                crate::templates::dispatch::handle_agent(self, caller, request)
            }
            _ => unreachable!(),
        }
    }

    fn resolve_face_proposal_actors(
        &self,
        caller: &crate::grants::Caller,
        bot: &str,
        by_id_only: bool,
    ) -> Result<(crate::team::Teammate, crate::team::Teammate, PathBuf), String> {
        let team = crate::team::Team::open(&self.home);
        let list = team.list()?;
        let from = self
            .entries
            .get(&caller.id)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|id| self.legacy_role_seat(id).as_deref() == Some(caller.id.as_str()))
            .and_then(|id| list.iter().find(|t| t.id == id).cloned())
            .ok_or("only a bot's seat may propose a portrait")?;
        let target = if bot.trim().is_empty() && !by_id_only {
            from.clone()
        } else if by_id_only {
            list.iter()
                .find(|t| t.id == bot)
                .cloned()
                .ok_or("no bot with that id")?
        } else {
            list.iter()
                .find(|t| t.id == bot || t.name.eq_ignore_ascii_case(bot))
                .cloned()
                .ok_or("no bot with that id or name")?
        };
        let place = target.project.clone().unwrap_or_else(|| team.home());
        Ok((from, target, place))
    }

    /// Workspace roots a calling bot seat may read a proposed portrait file from.
    fn caller_allowed_roots(
        &self,
        caller: &crate::grants::Caller,
        from: &crate::team::Teammate,
    ) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        let mut push = |p: PathBuf| {
            if !p.as_os_str().is_empty() && !roots.contains(&p) {
                roots.push(p);
            }
        };
        if let Some(proj) = &from.project {
            push(proj.clone());
        } else {
            push(crate::team::Team::open(&self.home).home());
        }
        if let Some(entry) = self.entries.get(&caller.id) {
            push(entry.meta.cwd.clone());
            push(entry.meta.project.clone());
        }
        push(caller.project.clone());
        roots
    }

    /// Phase 1 (under registry lock): verifies the caller is a live bot seat, the target bot
    /// exists, and the request arguments are well-formed before dropping the lock for `sips`.
    pub(crate) fn prepare_face_propose(
        &self,
        caller: &crate::grants::Caller,
        bot: &str,
        file: Option<&str>,
        accent: Option<&str>,
        extra: Option<&str>,
    ) -> Result<PreparedFaceProposal, String> {
        let (from, target, _place) = self.resolve_face_proposal_actors(caller, bot, false)?;
        let (file, drawn) = match (file, accent, extra) {
            (Some(path), None, None) => {
                face::reject_url(path)?;
                (Some(path.to_string()), None)
            }
            (None, Some(a), Some(e)) => {
                face::validate_drawn(a, e)?;
                (None, Some((a.to_string(), e.to_string())))
            }
            _ => {
                return Err(
                    "portrait proposal takes either --file or both --accent and --extra".into(),
                );
            }
        };
        let allowed_roots = self.caller_allowed_roots(caller, &from);
        Ok(PreparedFaceProposal {
            home: self.home.clone(),
            target_id: target.id,
            allowed_roots,
            file,
            drawn,
        })
    }

    /// Phase 3 (re-acquired registry lock): re-validates that the caller is still a live bot seat
    /// and the target bot still exists by id, raises `OwnerAsk::FaceOffer`, and cleans up replaced
    /// or rolled-back staged images.
    pub(crate) fn commit_face_propose(
        &mut self,
        caller: &crate::grants::Caller,
        staged: StagedFaceProposal,
    ) -> Response {
        let discard = |stage: Option<&str>| {
            if let Some(s) = stage {
                face::discard_staged(&staged.home, s);
            }
        };
        let (from, target, place) =
            match self.resolve_face_proposal_actors(caller, &staged.target_id, true) {
                Ok(v) => v,
                Err(e) => {
                    discard(staged.stage.as_deref());
                    return Err(e);
                }
            };
        let replaced_stage: Option<String> =
            self.queue
                .owner_items()
                .into_iter()
                .find_map(|d| match d.owner {
                    Some(queue::OwnerAsk::FaceOffer {
                        bot: ref b,
                        ref stage,
                        ..
                    }) if b == &target.id => stage.clone(),
                    _ => None,
                });
        let (drawn_accent, drawn_extra) = match staged.drawn {
            Some((a, e)) => (Some(a), Some(e)),
            None => (None, None),
        };
        let res = self.queue.ask_owner(
            &caller.id,
            queue::OwnerAsk::FaceOffer {
                bot: target.id,
                bot_name: target.name,
                from: from.name,
                place,
                stage: staged.stage.clone(),
                sha256: staged.sha256,
                accent: drawn_accent,
                extra: drawn_extra,
            },
        );
        if res.is_err() {
            discard(staged.stage.as_deref());
            res?;
        }
        if let Some(old) = replaced_stage {
            face::discard_staged(&self.home, &old);
        }
        Ok(Reply::Ack)
    }

    /// Runs a bot portrait proposal end-to-end with `sips` strictly off the registry lock.
    /// Never writes `team/<bot-id>/face.{png,json}` before the owner answers Yes.
    pub(crate) fn propose_face_off_lock(
        registry: &Arc<Mutex<Sessions>>,
        caller: &crate::grants::Caller,
        bot: &str,
        file: Option<&str>,
        accent: Option<&str>,
        extra: Option<&str>,
    ) -> Response {
        let prep = {
            let sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable".to_string())?;
            sessions.prepare_face_propose(caller, bot, file, accent, extra)?
        };
        let staged = sanitize_and_stage(prep)?;
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())?;
        sessions.commit_face_propose(caller, staged)
    }

    /// Retires pending `OwnerAsk::FaceOffer` cards for `bot_id` and discards their staged PNGs.
    pub(crate) fn retire_face_offers(&mut self, bot_id: &str) {
        let stages: Vec<String> = self
            .queue
            .owner_items()
            .into_iter()
            .filter_map(|d| match d.owner {
                Some(queue::OwnerAsk::FaceOffer { bot, stage, .. }) if bot == bot_id => stage,
                _ => None,
            })
            .collect();
        let has_offer = self.queue.owner_items().iter().any(
            |d| matches!(&d.owner, Some(queue::OwnerAsk::FaceOffer { bot, .. }) if bot == bot_id),
        );
        if has_offer
            && let Err(e) = self.queue.answer_owner(|d| {
                matches!(&d.owner, Some(queue::OwnerAsk::FaceOffer { bot, .. }) if bot == bot_id)
            })
        {
            eprintln!("teammate {bot_id} removed: portrait offer card not retired: {e}");
        }
        for stage_id in stages {
            face::discard_staged(&self.home, &stage_id);
        }
    }

    /// Sweeps orphaned `team/.face-stage/*.png` files not referenced by any live `FaceOffer` card.
    pub(super) fn sweep_orphan_face_stages(&self) {
        let live: BTreeSet<String> = self
            .queue
            .owner_items()
            .into_iter()
            .filter_map(|d| match d.owner {
                Some(queue::OwnerAsk::FaceOffer { stage, .. }) => stage,
                _ => None,
            })
            .collect();
        face::sweep_orphan_stages(&self.home, &live);
    }

    /// Handles owner Yes / No on `OwnerAsk::FaceOffer`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn answer_face_offer(
        &mut self,
        id: &str,
        answer: &queue::Answer,
        bot: &str,
        stage: Option<&str>,
        sha256: Option<&str>,
        accent: Option<&str>,
        extra: Option<&str>,
    ) -> Response {
        let yes = match answer {
            queue::Answer::AllowOnce => true,
            queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
            _ => return Err("a portrait card takes allow_once or deny".into()),
        };
        if yes {
            match (stage, sha256, accent, extra) {
                (Some(stage_id), Some(sha), _, _) => {
                    face::commit_staged_image(&self.home, bot, stage_id, sha, queue::now_ms())?;
                }
                (_, _, Some(a), Some(e)) => {
                    face::set_drawn(&self.home, bot, a, e)?;
                }
                _ => return Err("portrait offer card is missing portrait data".into()),
            }
        } else if let Some(stage_id) = stage {
            face::discard_staged(&self.home, stage_id);
        }
        self.queue.answer_owner(|i| i.id == id)?;
        Ok(Reply::Ack)
    }
}

#[cfg(test)]
mod face_test_support {
    use super::*;

    impl Sessions {
        /// Starts a lightweight `/bin/cat` seat bound to `bot_id` for portrait proposal tests.
        pub(crate) fn seed_face_test_seat(
            &mut self,
            bot_id: &str,
            project: PathBuf,
        ) -> (crate::grants::Caller, Launch) {
            let mut launch = self
                .launch(StartSession {
                    account: None,
                    kind: AgentKind::Shell,
                    project: project.clone(),
                    worktree: false,
                    label: "Bot".into(),
                    args: vec!["/bin/cat".into()],
                    model: None,
                    effort: None,
                    resume: None,
                    permission_mode: None,
                })
                .prepare()
                .unwrap();
            let session = self.start(&launch).unwrap();
            launch.committed = true;
            self.entries.get_mut(&session.id).unwrap().meta.teammate = Some(bot_id.to_string());
            (
                crate::grants::Caller {
                    id: session.id,
                    project,
                },
                launch,
            )
        }
    }
}
