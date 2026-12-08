//! Bot portrait sidecar session operations and owner-card approval handling.
use super::*;
use crate::team::face;

impl Sessions {
    /// Owner-only direct portrait update (`Request::BotFaceSet`).
    pub(super) fn bot_face_set(
        &self,
        id: &str,
        file: Option<&str>,
        image_b64: Option<&str>,
        accent: Option<&str>,
        extra: Option<&str>,
    ) -> Response {
        let sidecar = face::owner_set(
            &self.home,
            id,
            file,
            image_b64,
            accent,
            extra,
            queue::now_ms(),
        )?;
        Ok(Reply::BotFace {
            id: id.to_string(),
            sidecar: Some(sidecar),
        })
    }

    /// Owner-only direct portrait clear (`Request::BotFaceClear`).
    pub(super) fn bot_face_clear(&self, id: &str) -> Response {
        face::clear(&self.home, id)?;
        Ok(Reply::BotFace {
            id: id.to_string(),
            sidecar: None,
        })
    }

    /// A bot's seat proposes a portrait (staged local file or closed drawn words) as an owner card.
    /// Never writes `team/<bot-id>/face.{png,json}` before the owner answers Yes.
    pub(super) fn is_bot_seat_call(&self, request: &Request) -> bool {
        matches!(
            request,
            Request::BotOffer { .. }
                | Request::BotFacePropose { .. }
                | Request::TriggerPropose { .. }
                | Request::BotMemory { .. }
        )
    }

    pub(super) fn handle_bot_seat_call(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Response {
        match request {
            Request::BotOffer { name, job, why } => self.bot_offer(caller, name, job, why),
            Request::BotFacePropose {
                bot,
                file,
                accent,
                extra,
            } => self.bot_face_propose(
                caller,
                bot,
                file.as_deref(),
                accent.as_deref(),
                extra.as_deref(),
            ),
            Request::TriggerPropose { .. } => self.trigger_propose(caller, request),
            Request::BotMemory { .. } => self.memory_op(caller, request),
            _ => unreachable!(),
        }
    }

    pub(super) fn bot_face_propose(
        &mut self,
        caller: &crate::grants::Caller,
        bot: &str,
        file: Option<&str>,
        accent: Option<&str>,
        extra: Option<&str>,
    ) -> Response {
        let team = crate::team::Team::open(&self.home);
        let list = team.list()?;
        let from = self
            .entries
            .get(&caller.id)
            .and_then(|e| e.meta.teammate.clone())
            .filter(|id| self.seat_of(id).as_deref() == Some(caller.id.as_str()))
            .and_then(|id| list.iter().find(|t| t.id == id).cloned())
            .ok_or("only a bot's seat may propose a portrait")?;
        let target = if bot.trim().is_empty() {
            from.clone()
        } else {
            list.iter()
                .find(|t| t.id == bot || t.name.eq_ignore_ascii_case(bot))
                .cloned()
                .ok_or("no bot with that id or name")?
        };
        let place = target.project.clone().unwrap_or_else(|| team.home());
        let (stage, sha256, drawn_accent, drawn_extra) = match (file, accent, extra) {
            (Some(path), None, None) => {
                let (png, sha) = face::sanitize_file(path)?;
                let stage_id = face::stage_image(&self.home, &png, &sha)?;
                (Some(stage_id), Some(sha), None, None)
            }
            (None, Some(a), Some(e)) => {
                face::validate_drawn(a, e)?;
                (None, None, Some(a.to_string()), Some(e.to_string()))
            }
            _ => {
                return Err(
                    "portrait proposal takes either --file or both --accent and --extra".into(),
                );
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
        let res = self.queue.ask_owner(
            &caller.id,
            queue::OwnerAsk::FaceOffer {
                bot: target.id,
                bot_name: target.name,
                from: from.name,
                place,
                stage: stage.clone(),
                sha256,
                accent: drawn_accent,
                extra: drawn_extra,
            },
        );
        if res.is_err() {
            if let Some(s) = stage.as_deref() {
                face::discard_staged(&self.home, s);
            }
            res?;
        }
        if let Some(old) = replaced_stage {
            face::discard_staged(&self.home, &old);
        }
        Ok(Reply::Ack)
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

    /// Starts a lightweight `/bin/cat` seat bound to `bot_id` for portrait proposal tests.
    #[cfg(test)]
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
