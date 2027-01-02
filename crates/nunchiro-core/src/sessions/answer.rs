//! Answering a waiting item: a permission, question, dialog or card, from the owner or a session.
use super::*;
use crate::playbook;
pub(super) const ON_ITS_CARD: &str =
    "answer it on its card: the card shows all of what the yes applies";
const CARD_CHANGED: &str = "playbook.toml changed after this card was shown, or the rules here did: a new card shows it now";
pub(super) fn merge_recipient(
    sessions: &Sessions,
    current: Option<&crate::ledger::Task>,
    place: &Path,
    task: &str,
    yes: bool,
) -> Result<Option<String>, String> {
    let team = crate::team::Team::open(sessions.home());
    let recipient = current
        .and_then(|t| t.lead.as_ref())
        .filter(|id| {
            sessions.seat_now(id).live
                || team
                    .list()
                    .is_ok_and(|mates| mates.iter().any(|m| m.id == **id))
        })
        .cloned()
        .or_else(|| crate::ledger::live_project_leader(sessions, &team, place));
    if yes && recipient.is_none() {
        return Err(format!(
            "No lead or live coordinator can merge task {task}. Choose Lead from this session in the project, then approve again."
        ));
    }
    Ok(recipient)
}

/// Resolve the recipient before an answer can consume its card or apply its change. An unreadable ledger must not
/// make the former lead bot the recipient. Trigger-run and failed-run cards do not send a Lead notification.
fn checked_card(
    sessions: &Sessions,
    id: &str,
    answer: &queue::Answer,
) -> Result<Option<(queue::Decision, Option<String>)>, String> {
    let Some(item) = sessions.queue.owner_decision(id) else {
        return Ok(None);
    };
    let home = &sessions.home;
    let place = match &item.owner {
        Some(
            queue::OwnerAsk::Bot { place, .. }
            | queue::OwnerAsk::Playbook { place, .. }
            | queue::OwnerAsk::GoalEnd { place, .. },
        ) => Some(place),
        Some(queue::OwnerAsk::Schedule { change, place, .. })
            if !matches!(change.as_str(), "trigger" | "failed") =>
        {
            Some(place)
        }
        Some(queue::OwnerAsk::Goal { place, .. }) if matches!(answer, queue::Answer::AllowOnce) => {
            Some(place)
        }
        _ => None,
    };
    let lead = if let Some(place) = place {
        let Ok(read) = crate::ledger::Ledger::open(home).try_place(place) else {
            return Err(
                "The project's Lead could not be read. The card is still waiting; try again."
                    .into(),
            );
        };
        let named = read.coordinator;
        // Home goals keep their existing live-recipient check, but use this successful read too.
        if matches!(item.owner.as_ref(), Some(queue::OwnerAsk::Goal { .. })) {
            named.filter(|id| sessions.seat_now(id).live).or_else(|| {
                crate::team::Team::open(home)
                    .lead_of(Some(place))
                    .map(|lead| lead.id)
            })
        } else {
            crate::ledger::lead_key(home, place, named)
        }
    } else {
        None
    };
    Ok(Some((item, lead)))
}

fn goal_recipient(sessions: &Sessions, lead: &str, place: &Path) -> Result<Option<String>, String> {
    let to = sessions.seat_in(lead, place);
    if to.is_none() {
        crate::team::check_change(sessions, lead, place, true)?;
    }
    Ok(to)
}

impl Sessions {
    pub(super) fn answer(&mut self, id: &str, answer: queue::Answer, confirmed: bool) -> Response {
        // A card kind's yes is given on its card, which shows all of what the yes applies; its request says so
        // (`confirmed`). The strip, a tree row and a key show one cut line and offer no yes for these kinds; this is
        // the backstop for a yes that comes without it. Checked first, so a refused yes reads and stores nothing.
        let yes = !matches!(answer, queue::Answer::Deny | queue::Answer::DenyWith { .. });
        if yes
            && !confirmed
            && let Some(item) = self.queue.owner_decision(id)
            && !item.owner.as_ref().is_some_and(|o| o.yes_off_card())
        {
            return Err(ON_ITS_CARD.into());
        }
        if matches!(
            self.queue.owner_decision(id).and_then(|d| d.owner),
            Some(queue::OwnerAsk::SkillInstall { .. } | queue::OwnerAsk::ConfigChange { .. })
        ) {
            if yes {
                return Err(ON_ITS_CARD.into());
            }
            return super::library::dismiss(self, id);
        }
        if let Some(reply) = crate::project_notes::answer_card(self, id, &answer) {
            return reply;
        }
        if let Some(reply) = self.night_tidy_answer(id, &answer)? {
            return Ok(reply);
        }
        if let Some(reply) = super::room::answer_card(self, id, &answer)? {
            return Ok(reply);
        }
        if let Some(reply) = crate::ledger::answer_item_ask(self, id, &answer)? {
            return Ok(reply);
        }
        if let Some(reply) = self.seal_agent_browser_answer(id, &answer)? {
            return Ok(reply);
        }
        if let Some(reply) = super::outbox::effect_unknown_answer(self, id, &answer, confirmed)? {
            return Ok(reply);
        }
        if let Some(reply) = crate::team::skills::answer_card(self, id, &answer, queue::now_ms())? {
            return Ok(reply);
        }
        if let Some(reply) = super::hands::answer_hands_card(self, id, &answer, queue::now_ms())? {
            return Ok(reply);
        }
        if let Some(reply) = crate::browser::step::answer_card(self, id, &answer, queue::now_ms())?
        {
            return Ok(reply);
        }
        if let Some(reply) = crate::templates::apply::answer_card(self, id, &answer)? {
            return Ok(reply);
        }
        /// The deny message Claude reads while its turn stops; the user's own words follow as their next message.
        const DENY_NOTE_FOLLOWS: &str = "The user denied this. Do not retry it; their instruction follows as their next message.";
        /// Look v34 S3-4: a deny with no instruction yet (the card above the composer) stops the turn the same way.
        const DENY_WAIT: &str =
            "The user denied this. Do not retry it; wait for their next message.";
        // V2-8e: a deny with an instruction is a deny; the instruction goes as the hook's message, else as the user's next
        // message once the agent is back at its prompt (the delivery queue waits for that). Empty text sends none.
        let (answer, note) = match answer {
            // Look v10 N10-S2-2: an owner item (a merge card's "Not yet" with a reason) takes the text itself; split
            // here, it was looked up among the agents' items, never found ("not there anymore").
            queue::Answer::DenyWith { text } if self.queue.owner_decision(id).is_none() => {
                (queue::Answer::Deny, Some(queue::deny_note(&text)))
            }
            other => (other, None),
        };
        // Look v34 S3-4: an empty instruction still stops a hooked Claude's turn (as Claude Code's own "No, and tell
        // Claude what to do differently"), so what the owner types next in the composer reaches it at once.
        if note.as_deref() == Some("")
            && let Ok(item) = self.queue.decision(id)
            && item.kind == queue::Kind::Permission
            && self.entry(&item.session_id)?.meta.kind == AgentKind::Claude
        {
            let now = queue::now_ms();
            if self.queue.hook_live(&item, now) {
                self.answer_inner(id, answer, confirmed, Some(DENY_WAIT), true, now)?;
                self.interrupted(&item.session_id)?;
                return Ok(Reply::Ack);
            }
        }
        if let Some(note) = note.filter(|n| !n.is_empty()) {
            // Typed at the agent's prompt, a leading `/` or `!` would run a slash or shell command, and `#` would write
            // the agent's memory (CLAUDE.md, agent config).
            if note.starts_with(['/', '!', '#']) {
                return Err("an instruction cannot start with /, ! or #".into());
            }
            let item = self.queue.decision(id)?;
            if item.kind != queue::Kind::Permission {
                return Err("a deny instruction needs a permission request".into());
            }
            let session = item.session_id.clone();
            let now = queue::now_ms();
            let hooked = self.queue.hook_live(&item, now);
            // Look 11-17 B13: Claude reads a hook's deny message as tool output, not as the user ("That text is not
            // from you"), and runs the command again. So its hook denies and stops the turn, and the note goes in as the
            // user's own next message once Claude is back at its prompt. Another agent's hook takes the note as before.
            let claude = self.entry(&session)?.meta.kind == AgentKind::Claude;
            if hooked && claude {
                self.answer_inner(id, answer, confirmed, Some(DENY_NOTE_FOLLOWS), true, now)?;
                self.interrupted(&session)?;
            } else {
                self.answer_inner(id, answer, confirmed, Some(&note), false, now)?;
            }
            // A hook still waiting takes the note as its own message; nothing is left to send.
            if hooked && !claude {
                return Ok(Reply::Ack);
            }
            // Queued, never written now: the prompt may still be on screen, where typed text would pick its options.
            let send = self.begin_send("user", &session, note, vec![], true, "queued")?;
            self.send_meta.deny_notes.insert(send.id.clone());
            return Ok(Reply::Delivery { send });
        }
        self.answer_inner(id, answer, confirmed, None, false, queue::now_ms())
    }
    /// V2-8e: an item as the window sees it (`Queue::annotate` with its session's folder, after what the session read
    /// from outside); without a session it stays risky.
    pub(super) fn annotated(&self, mut item: queue::Decision) -> queue::Decision {
        if let Some(entry) = self.entries.get(&item.session_id) {
            let read = self.read_outside(&item.session_id);
            self.queue
                .annotate(&mut item, &entry.meta.cwd, entry.meta.home_lock, read);
        }
        item
    }
    /// `annotated` for an agent's answer: what the answering session read from outside counts too, since its yes
    /// would carry it.
    pub(super) fn annotated_for(&self, caller: &str, item: queue::Decision) -> queue::Decision {
        let mut item = self.annotated(item);
        item.after_reading = item.after_reading.max(self.read_outside(caller));
        item
    }
    /// Night tidy's card: Discard keeps every bot's index as it is (Apply is `memory_tidy`, with the checked lines).
    /// `None`: not a night tidy card.
    fn night_tidy_answer(
        &mut self,
        id: &str,
        answer: &queue::Answer,
    ) -> Result<Option<Reply>, String> {
        let Some(item) = self.queue.owner_decision(id) else {
            return Ok(None);
        };
        let Some(queue::OwnerAsk::NightTidy { bots, .. }) = &item.owner else {
            return Ok(None);
        };
        if !matches!(answer, queue::Answer::Deny | queue::Answer::DenyWith { .. }) {
            return Err("a night tidy card is applied with its checked lines".into());
        }
        self.queue.answer_owner(|i| i.id == id)?;
        let team = crate::team::Team::open(&self.home);
        for bot in bots {
            if let Ok(m) = team.bot_memory(bot) {
                m.drop_tidy();
            }
        }
        Ok(Some(Reply::Ack))
    }
    pub(super) fn answer_inner(
        &mut self,
        id: &str,
        answer: queue::Answer,
        confirmed: bool,
        note: Option<&str>,
        interrupt: bool,
        now: u64,
    ) -> Response {
        // v1a-23: an owner item. Only owner callers get here with one: session callers' `check_agent` looks the item
        // up with `queue.decision`, which never finds owner items.
        if let Some((item, recipient)) = checked_card(self, id, &answer)? {
            // Needs 225: an agent's Codex reset ask. Allow spends one off this lock (codex_reset::answered); both are logged.
            if let Some(ask @ queue::OwnerAsk::CodexReset { .. }) = &item.owner {
                let allow = match answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny => false,
                    _ => return Err("an owner item takes allow_once or deny".into()),
                };
                self.queue.answer_owner(|i| i.id == id)?;
                let title = self
                    .entries
                    .get(&item.session_id)
                    .map(|e| e.meta.label.clone());
                crate::codex_reset::answered(
                    &self.home,
                    ask,
                    &item.session_id,
                    title.as_deref(),
                    allow,
                );
                return Ok(Reply::Ack);
            }
            // Ticket 990 slice h: the merge card. The yes is recorded for the reviewed files only, and the lead
            // hears the answer in the room.
            if let Some(queue::OwnerAsk::Merge {
                task,
                title,
                place,
                revision,
                reason,
                ..
            }) = &item.owner
            {
                let (yes, why) = match &answer {
                    queue::Answer::AllowOnce => (true, String::new()),
                    queue::Answer::Deny => (false, String::new()),
                    queue::Answer::DenyWith { text } => (false, queue::deny_note(text)),
                    _ => return Err("a merge card takes allow_once or deny".into()),
                };
                let ledger = crate::ledger::Ledger::open(&self.home);
                let tasks = ledger.list()?;
                let current = tasks.iter().find(|t| t.id == *task);
                if current.is_some_and(|t| !crate::ledger::close::mergeable(t)) {
                    self.queue.answer_owner(|i| i.id == id)?;
                    crate::events::tasks(place);
                    return Err(format!("task {task} is closed; there is nothing to merge"));
                }
                let recipient = merge_recipient(self, current, place, task, yes)?;
                // Q9 tt-J4-1: the yes is recorded before the card goes, so a failed write leaves Yes to press again.
                // Codex round 2: a no clears a yes an earlier failed attempt left, so a resumed lead never hears it.
                let recorded = if yes {
                    ledger.merge_ok(task, revision, now).map(|_| ())
                } else {
                    ledger.merge_refused(task, revision, &answer, now)
                };
                if let Err(e) = recorded {
                    let what = if yes { "yes" } else { "no" };
                    return Err(format!("the {what} was not recorded: {e}"));
                }
                if let Err(e) = self.queue.answer_owner(|i| i.id == id) {
                    // The card stays, so its yes goes too: a yes reaches the lead only with its card answered.
                    if yes && let Err(undo) = ledger.merge_no(task, now) {
                        eprintln!("merge yes for task {task} not taken back: {undo}");
                    }
                    return Err(e);
                }
                // Look 11-17 v5 item 8: answered, the task's cards leave the needs-decision column (a merge then
                // retires them to done).
                let tasks = ledger.list()?;
                let current = tasks.iter().find(|t| t.id == *task);
                if let Some(t) = current
                    && let Err(e) = crate::board::park_task(&self.home, t, false)
                {
                    eprintln!("board: task {task} cards not moved back: {e}");
                }
                crate::events::tasks(place);
                let evidence = queue::OwnerAsk::merge_evidence(reason.as_deref(), title);
                let title = queue::OwnerAsk::merge_title(reason.as_deref(), title);
                let body = match (yes, why.is_empty()) {
                    (true, _) => merge_approval_line(task, title, revision, evidence),
                    (false, true) => {
                        format!("The user said not yet to merging task {task} ({title}).")
                    }
                    (false, false) => {
                        format!("The user said not yet to merging task {task} ({title}): \"{why}\"")
                    }
                };
                if let Some(lead) = recipient.as_deref() {
                    self.team_note(
                        place,
                        lead,
                        None,
                        body,
                        crate::room::TeamNote {
                            what: if yes { "merge_yes" } else { "merge_no" }.into(),
                            worktree: None,
                            name: Some(title.into()),
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // Ticket 1113: the owner uses the same close path as their own command. A failed close keeps the card.
            if let Some(queue::OwnerAsk::SessionClose {
                target,
                label,
                place,
                ..
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a close-session card takes allow_once or deny".into()),
                };
                // Capture the target's room before close so linked-worktree children match their Lead's repo room.
                let target_room = self.room_project(target).unwrap_or_else(|| place.clone());
                if yes {
                    self.close(target, true, false)?;
                }
                self.queue.answer_owner(|i| i.id == id)?;
                let caller = crate::grants::Caller {
                    id: item.session_id.clone(),
                    project: target_room.clone(),
                };
                let who = self.task_caller(Some(&caller), None).ok();
                if let Some(who) = who
                    && let (Some(lead), Some(room)) = (who.lead, who.place)
                    && room == target_room
                    && self.seat_in(&lead, &room).as_ref() == Some(&item.session_id)
                {
                    self.team_note(
                        &room,
                        &lead,
                        None,
                        if yes {
                            format!("The user closed {label} ({target}).")
                        } else {
                            format!("The user said not now to closing {label} ({target}).")
                        },
                        crate::room::TeamNote {
                            what: if yes {
                                "session_closed"
                            } else {
                                "session_close_no"
                            }
                            .into(),
                            worktree: None,
                            name: Some(label.clone()),
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // A lead's proposed trigger: only this yes adds it (asking first); a yes that cannot be applied (the name
            // was taken meanwhile, the project is gone) is an error and the card stays.
            if let Some(queue::OwnerAsk::Trigger {
                name,
                on,
                github,
                run,
                ..
            }) = &item.owner
            {
                return self.answer_trigger_proposal(id, &answer, name, *on, github.as_ref(), run);
            }
            if let Some(reply) =
                super::machine_links::try_answer_proposal(self, id, &answer, item.owner.as_ref())
            {
                return reply;
            }
            if let Some(queue::OwnerAsk::FaceOffer {
                bot,
                stage,
                sha256,
                accent,
                extra,
                ..
            }) = &item.owner
            {
                return self.answer_face_offer(
                    id,
                    &answer,
                    bot,
                    stage.as_deref(),
                    sha256.as_deref(),
                    accent.as_deref(),
                    extra.as_deref(),
                );
            }
            // A bot's offer of a new bot. Only this yes makes the bot, in the offering bot's place, with its first chat
            // ahead of it; a yes that cannot be applied (the name was taken meanwhile) is an error and the card
            // stays, as the role card's. The place's lead hears the answer.
            if let Some(queue::OwnerAsk::Bot {
                name, job, place, ..
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a bot card takes allow_once or deny".into()),
                };
                let team = crate::team::Team::open(&self.home);
                if yes {
                    let made = crate::team::offered(name.clone(), job.clone(), team.place(place));
                    let bot = team.make(made, None, None)?;
                    crate::team::face_presets::give_missing(&self.home, Some(&bot.id));
                }
                self.queue.answer_owner(|i| i.id == id)?;
                if let Some(lead) = recipient {
                    let body = if yes {
                        format!(
                            "The user made the bot {name}: open it with `nunchiro team open \"{name}\"`."
                        )
                    } else {
                        format!("The user said not now to the bot {name}.")
                    };
                    self.team_note(
                        place,
                        &lead,
                        None,
                        body,
                        crate::room::TeamNote {
                            what: if yes { "bot_yes" } else { "bot_no" }.into(),
                            worktree: None,
                            name: Some(name.clone()),
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // The playbook card: the yes sets the rules the file said when the card was raised, checked as Settings
            // checks them; a no (or a yes on a file that does not read) writes the file back from the rules in force.
            // The coordinator hears the rules that now hold.
            if let Some(queue::OwnerAsk::Playbook {
                place,
                text,
                hash,
                full,
                unreadable,
                ..
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a playbook card takes allow_once or deny".into()),
                };
                let ledger = crate::ledger::Ledger::open(&self.home);
                // The file or the rules changed after the card read them: nothing is applied, and a new card shows what
                // a yes changes now.
                let applied = (yes && !unreadable).then(|| {
                    ledger.set_rule(place, |p| {
                        let file = playbook::read_text(place).map(|t| playbook::hash(&t));
                        let same = |next: &_| {
                            file.as_ref() == Some(hash) && playbook::change_list(p, next) == *full
                        };
                        let next = playbook::approved(p, text).ok().filter(same);
                        *p = next.ok_or(CARD_CHANGED)?;
                        Ok(())
                    })
                });
                if matches!(&applied, Some(Err(e)) if e == CARD_CHANGED) {
                    self.queue.answer_owner(|i| i.id == id)?;
                    self.playbook_check(place)?;
                }
                let now = if let Some(applied) = applied.transpose()? {
                    // The user's rules were set, as by any rule command: the core looks at the remotes now and
                    // remembers one on a host (this file can turn "Into main: ask me" off).
                    crate::ledger::seen_remotes(&ledger, place);
                    applied
                } else {
                    ledger.try_place(place)?
                };
                playbook::write_in_force(place, &ledger, &now);
                crate::events::tasks(place);
                self.queue.answer_owner(|i| i.id == id)?;
                if let Some(lead) = recipient {
                    let body = format!(
                        "{} {}",
                        if yes && !unreadable {
                            "The user applied an edit of playbook.toml."
                        } else {
                            "The user kept the rules; playbook.toml was written back from them."
                        },
                        crate::ledger::rule_sentences(&now, place)
                    );
                    self.team_note(
                        place,
                        &lead,
                        None,
                        body,
                        crate::room::TeamNote {
                            what: "playbook".into(),
                            worktree: None,
                            name: None,
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // A goal run with no judge: the yes ends exactly the run the card read; a no leaves it going. The
            // coordinator hears the answer.
            if let Some(queue::OwnerAsk::GoalEnd {
                place, at, started, ..
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a goal end card takes allow_once or deny".into()),
                };
                self.queue.answer_owner(|i| i.id == id)?;
                if yes {
                    crate::ledger::Ledger::open(&self.home).set_rule(place, |p| {
                        let d = p
                            .direction
                            .as_ref()
                            .ok_or("the run changed while the judge ran: nothing was ended")?;
                        p.direction = Some(crate::ledger::goal::end(d, *at, *started, None, now)?);
                        Ok(())
                    })?;
                    crate::events::tasks(place);
                }
                if let Some(lead) = recipient {
                    let body = if yes {
                        "The user ended the goal run (it had no judge). Report it to the user in a few lines."
                    } else {
                        "The user did not end the goal run: it goes on."
                    };
                    self.team_note(
                        place,
                        &lead,
                        None,
                        body.into(),
                        crate::room::TeamNote {
                            what: if yes { "goal_end_yes" } else { "goal_end_no" }.into(),
                            worktree: None,
                            name: None,
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // Ticket 993: the schedule card. Only this yes adds or changes the entry; the lead that asked hears the
            // answer in one line. A yes that cannot be applied (the teammate is gone, the date has passed) is an
            // error and the card stays, as the role card's.
            if let Some(queue::OwnerAsk::Schedule {
                change,
                id: entry,
                run,
                when,
                place,
                line,
                reason,
                ..
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a schedule card takes allow_once or deny".into()),
                };
                // Look 11-17 v8 (Home S2-B): a failed run's card. Yes: it runs again now, off this lock (the schedule
                // timer takes it within a second; a new failure is a new card). No: only the card goes; the entry
                // keeps its failed run until its next good run or an edit.
                // A trigger's card: Start runs the run the card carries, off this lock, and the card goes once it ran
                // (a core that quits first keeps the card); Not now drops it and frees the subject.
                if change == "trigger" {
                    let name = entry.clone().unwrap_or_default();
                    if yes {
                        if !self.trigger_starts.iter().any(|(card, ..)| *card == *id) {
                            self.trigger_starts.push((
                                id.to_string(),
                                name,
                                run.clone(),
                                reason.clone(),
                            ));
                        }
                    } else {
                        // A Start pressed before this Not now and not yet run is called off.
                        self.trigger_starts.retain(|(card, ..)| *card != *id);
                        self.queue.answer_owner(|i| i.id == id)?;
                        if let Some(s) = reason {
                            crate::schedule::triggers::release(&self.home, &name, s);
                        }
                    }
                    return Ok(Reply::Ack);
                }
                if change == "failed" {
                    self.queue.answer_owner(|i| i.id == id)?;
                    let entry = entry.clone().unwrap_or_default();
                    if yes {
                        if !self.schedules.list()?.iter().any(|e| e.id == entry) {
                            return Err("no such schedule".into());
                        }
                        self.schedule_reruns.push(entry);
                    }
                    return Ok(Reply::Ack);
                }
                let (now, offset) = (queue::now_ms(), &crate::usage::local_offset);
                let done = match (change.as_str(), entry) {
                    ("add", None) => "added",
                    ("pause", Some(_)) => "paused",
                    ("resume", Some(_)) => "resumed",
                    ("remove", Some(_)) => "removed",
                    _ => return Err("unknown schedule change".into()),
                };
                match entry {
                    _ if !yes => {}
                    None => {
                        let known = self.known_projects();
                        self.schedules.add_on(
                            run.clone(),
                            when.clone(),
                            None,
                            &known,
                            now,
                            offset,
                        )?;
                    }
                    Some(entry) if done == "removed" => self.schedules.remove(entry)?,
                    Some(entry) => self.schedules.pause(entry, done == "paused", now, offset)?,
                }
                if let (true, "paused", Some(entry)) = (yes, done, entry) {
                    self.drop_failed_card(entry);
                }
                if yes {
                    self.schedules_changed();
                }
                self.queue.answer_owner(|i| i.id == id)?;
                if let Some(lead) = recipient {
                    let body = if yes {
                        format!("The user {done} the schedule: {line}")
                    } else {
                        format!("The user said not now to the schedule ({change}): {line}")
                    };
                    self.team_note(
                        place,
                        &lead,
                        None,
                        body,
                        crate::room::TeamNote {
                            what: if yes { "schedule_yes" } else { "schedule_no" }.into(),
                            worktree: None,
                            name: Some(run.label.clone()),
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // Ticket 1005: the tidy card. A yes asks the seat to tidy the file (opened when it is not running, as a sent
            // goal); a no only dismisses it.
            if let Some(queue::OwnerAsk::Tidy { teammate, file, .. }) = &item.owner {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a tidy card takes allow_once or deny".into()),
                };
                self.queue.answer_owner(|i| i.id == id)?;
                if yes {
                    self.goal_wakes.push((
                        teammate.clone(),
                        format!(
                            "The user asks you to tidy {file} now: it is over the 6 KB your brief quotes, so the rest does not reach you. Keep the user's rules and lasting facts, merge or drop old log lines, and bring it under 6 KB. Then say in one line what you removed."
                        ).into(),
                    ));
                }
                return Ok(Reply::Ack);
            }
            // Home view change 4: the goal card. Send writes the goal into the project's room, marked as from Home and
            // approved by the user, and wakes the project's lead with it; Not now tells the Home lead.
            if let Some(queue::OwnerAsk::Goal {
                place,
                lead,
                from,
                text,
            }) = &item.owner
            {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("a goal card takes allow_once or deny".into()),
                };
                let team = crate::team::Team::open(&self.home);
                let name = place
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !yes {
                    self.queue.answer_owner(|i| i.id == id)?;
                    if let Some(home_lead) = team.lead_of(None) {
                        self.team_note(
                            &team.home(),
                            &home_lead.id,
                            None,
                            format!(
                                "The user said not now to the goal for {name}'s lead: \"{text}\""
                            ),
                            crate::room::TeamNote {
                                what: "goal_no".into(),
                                worktree: None,
                                name: Some(name),
                                branch: None,
                                merged: None,
                                seat: None,
                            },
                        );
                    }
                    return Ok(Reply::Ack);
                }
                // The card goes only once the goal is in the room: a refusal here (another lead, a full room, a write
                // that failed) leaves it waiting, so the user can try again or say Not now (security look 11-17).
                // The lead it was asked for, still the place's lead: a lead changed meanwhile gets no goal unasked.
                if recipient.as_ref() != Some(lead) {
                    return Err(format!(
                        "{name} has another leader or none now: the goal was not sent"
                    ));
                }
                let to = goal_recipient(self, lead, place)?;
                // Look 1117 home S3: "(Steward)" after "the user" read as if Steward were the user.
                let body =
                    format!("Goal from {from} (the Home lead), approved by the user: {text}");
                if let Err(e) = crate::room::Log::open(&self.home, place).team(
                    to.as_deref().unwrap_or(crate::room::PERSON),
                    body.clone(),
                    crate::room::TeamNote {
                        what: "goal".into(),
                        worktree: None,
                        name: Some(from.clone()),
                        branch: None,
                        merged: None,
                        seat: None,
                    },
                ) {
                    return Err(format!("the goal was not sent: {e}"));
                }
                let goal = crate::team::Goal(Some(place.clone()), format!("{body}\n\n{GOAL_NEXT}"));
                self.goal_wakes.push((lead.clone(), goal));
                self.queue.answer_owner(|i| i.id == id)?;
                // Look 1117 home S2-6: the Home lead hears Send as it hears Not now.
                if let Some(home_lead) = team.lead_of(None) {
                    self.team_note(
                        &team.home(),
                        &home_lead.id,
                        None,
                        format!("The user sent your goal to {name}'s lead: \"{text}\""),
                        crate::room::TeamNote {
                            what: "goal_yes".into(),
                            worktree: None,
                            name: Some(name),
                            branch: None,
                            merged: None,
                            seat: None,
                        },
                    );
                }
                return Ok(Reply::Ack);
            }
            // Ticket 1003: an open-loop card. A yes keeps the row ("add") or closes it ("close", "overdue"); a no
            // changes nothing in the rows. The Home lead hears the answer to a card it asked for.
            if let Some(queue::OwnerAsk::Loop { change, row, .. }) = &item.owner {
                let yes = match &answer {
                    queue::Answer::AllowOnce => true,
                    queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
                    _ => return Err("an open-loop card takes allow_once or deny".into()),
                };
                let loops = crate::loops::Loops::open(&self.home);
                let now = queue::now_ms();
                let words = crate::loops::words(row);
                // The card goes only once the row is written: a refusal leaves it waiting.
                let (body, what) = match (change.as_str(), yes) {
                    ("add", true) => {
                        let kept = loops.add(row.clone(), now)?;
                        self.loops_checked = 0; // a row kept with a past date is asked about at the next tick
                        (
                            format!(
                                "The user said yes: open loop {} is kept ({words}).",
                                kept.id
                            ),
                            "loop_yes",
                        )
                    }
                    ("add", false) => (
                        format!("The user said no to keeping the open loop: {words}."),
                        "loop_no",
                    ),
                    (_, true) => {
                        // Closed meanwhile (the user's shell, another card): the card just goes.
                        if loops.list()?.iter().any(|r| r.id == row.id) {
                            loops.close(&row.id, now)?;
                        }
                        self.retire_loop_cards(&row.id)?;
                        (
                            format!("The user closed open loop {} ({words}).", row.id),
                            "loop_closed",
                        )
                    }
                    (_, false) => (
                        format!("The user keeps open loop {} open ({words}).", row.id),
                        "loop_no",
                    ),
                };
                self.queue.answer_owner(|i| i.id == id)?;
                if change != "overdue" || yes {
                    self.loop_note(body, what, row);
                }
                return Ok(Reply::Ack);
            }
            // Ticket 1002 lane 2: the Outbox card. Send (allow_once) starts its 10 s undo; Undo (deny within it) puts it
            // back; Discard (deny) is No; Open by hand (choose 1) opens a new message or event from the same arguments.
            if let Some(ask @ queue::OwnerAsk::Outward { .. }) = &item.owner {
                return self.answer_outward_ask(id, item.observed_at, ask, answer);
            }
            return match (answer, item.owner) {
                (queue::Answer::Deny, _) => {
                    self.queue.answer_owner(|i| i.id == id)?;
                    Ok(Reply::Ack)
                }
                (
                    queue::Answer::AllowOnce,
                    Some(queue::OwnerAsk::PermissionAnswers { project }),
                ) => self.permission_answers(&project, true),
                (queue::Answer::AllowOnce, Some(queue::OwnerAsk::LeadAccounts)) => {
                    let on = [(crate::accounts::LEADS_ANY.to_string(), true.into())];
                    self.quit_settings(LifetimePatch {
                        features: Some(on.into()),
                        ..Default::default()
                    })?;
                    self.queue.answer_owner(|i| i.id == id)?;
                    Ok(Reply::Ack)
                }
                // r2 (S2): a widget or integration source is approved only in the permission sheet, at the hash the
                // sheet shows (its `approval_grant` / `board_source_grant` clears the item).
                (
                    queue::Answer::AllowOnce,
                    Some(queue::OwnerAsk::Approval { .. } | queue::OwnerAsk::Setup { .. }),
                ) => Err("review it in the permission sheet to approve it".into()),
                _ => Err("an owner item takes allow_once or deny".into()),
            };
        }
        // Look v20 S1: an Undo that came after the approval says so, not "decision not found".
        if self.queue.outbox_approved(id) {
            return Err(OUTBOX_TOO_LATE.into());
        }
        let item = self.queue.decision(id)?;
        // Seventh look (B S2-1): an answered prompt stays on the agent's screen until the agent draws again. The
        // re-read of a still screen (`tick`) waits that out, so the prompt just answered is never a card a second time
        // (its answer would be typed into whatever the agent shows next).
        if let Some(entry) = self.entries.get_mut(&item.session_id) {
            entry.observer.reread = Some(std::time::Instant::now() + REREAD_AFTER_ANSWER);
        }
        if !item.actionable || item.reconciled || !self.entry(&item.session_id)?.agent_live() {
            return Err("decision needs live reconciliation".into());
        }
        // V2-8e r3: a permission takes allow once or deny only, from every caller: a raw `choose` would type an option's
        // keys past the risky gate below (the window never sends one).
        if item.kind == queue::Kind::Permission && matches!(answer, queue::Answer::Choose { .. }) {
            return Err(
                "a permission takes allow once or deny only (other options: answer in the terminal)".into(),
            );
        }
        // V2-8e: a risky permission is allowed only from the panel card, which confirms it (focus, then Enter); the
        // strip, the chat card, the phone and keys get this refusal.
        if matches!(answer, queue::Answer::AllowOnce)
            && item.kind == queue::Kind::Permission
            && !confirmed
            && self.annotated(item.clone()).risky
        {
            return Err("risky: allow it in the decision card (focus, then Enter)".into());
        }
        // V2-4a: an ACP agent's request is answered over its protocol, never typed.
        if item.sources.contains("acp") {
            let entry = self
                .entries
                .get_mut(&item.session_id)
                .ok_or("session not found")?;
            let acp = entry
                .acp
                .as_mut()
                .ok_or("decision needs live reconciliation")?;
            return acp.answer(&entry.meta, &mut self.queue, &item, &answer);
        }
        // Ticket 1190 (needs 230): the owner's Yes to Claude's folder-trust question is the one dialog choice taken.
        let trust = queue::trusts_folder(&item, &answer);
        if item.kind == queue::Kind::Dialog && !matches!(answer, queue::Answer::Deny) && !trust {
            return Err(
                "dialog choices must be answered in the agent terminal; only deny/Esc is allowed"
                    .into(),
            );
        }
        // Ticket 1030: "Allow for this session" goes through the hook with Claude's own rules kept to this session, and
        // only those no broader than the request; the screen's option 2 would write them to its settings.
        let cwd = self.entry(&item.session_id)?.meta.cwd.clone();
        if matches!(answer, queue::Answer::AllowAlways)
            && item.kind == queue::Kind::Permission
            && self.annotated(item.clone()).allow_always.is_some()
            && self.queue.answer_hook_session(&item, &cwd, now)?
        {
            return Ok(Reply::Ack);
        }
        if matches!(answer, queue::Answer::AllowOnce | queue::Answer::Deny)
            && item.kind == queue::Kind::Permission
            && self.queue.answer_hook_with(
                &item,
                matches!(answer, queue::Answer::AllowOnce),
                note,
                interrupt,
                now,
            )?
        {
            return Ok(Reply::Ack);
        }
        // Look 11-17 N20: Codex's async question takes its answer as the user's next message; Cancel only drops the card.
        if queue::answered_by_message(&item) {
            let text = match answer {
                queue::Answer::Choose { index } => Some(
                    item.choices
                        .get(index)
                        .ok_or("invalid answer option")?
                        .label
                        .clone(),
                ),
                queue::Answer::Deny => None,
                _ => return Err("a question takes one of its choices".into()),
            };
            if let Some(text) = &text {
                crate::delivery::check_text(AgentKind::Codex, text)?; // the label is the agent's own text
            }
            let mut queued = None;
            if let Some(text) = text {
                // Queued, never written here: the tick writes it once the input box is on the screen (`steers`).
                // Q9 tt-J4-3: queued before the card goes, so a failed save never drops the card with its answer.
                let send =
                    self.begin_send("user", &item.session_id, text, vec![], true, "queued")?;
                self.send_meta.steers.insert(send.id.clone());
                queued = Some(send.id);
            }
            if let Err(e) = self.queue.remove(id) {
                // Codex round 2: the card stays, so its answer goes too; a second press would queue a second copy.
                if let Some(send) = queued {
                    self.send_meta.steers.remove(&send);
                    self.entry(&item.session_id)?
                        .meta
                        .send_queue
                        .retain(|s| s.id != send);
                    if let Err(undo) = self.save() {
                        self.queued_answer_save_failed(&send, &undo);
                    }
                }
                return Err(e);
            }
            return Ok(Reply::Ack);
        }
        all_read(self, &item.session_id)?; // v1a-19 r2
        // v1b-30: an item the screen never proved (its hook has returned) is never typed; the card shows this.
        if item.screen_text.is_none() {
            return Err("the screen cannot prove this request; answer in the terminal".into());
        }
        // Ticket 396: a blank screen inside the resize grace is the agent's redraw still to come; nothing is typed until
        // the prompt is detected again (the checks below run on the redrawn screen).
        // Seventh look (B S1-1): so is a screen a resize blanked that the tick has not given back yet (`restore_undrawn`,
        // at most one tick after the grace): the answer waits for it, and does not depend on when that tick runs.
        let redrawing = self.queue.redrawing(&item.session_id);
        let entry = self.entry(&item.session_id)?;
        let gone = if redrawing || entry.observer.unredrawn.is_some() {
            SCREEN_REDRAWING
        } else {
            NOT_ON_SCREEN
        };
        let current = entry.observer.screen.detect(entry.meta.kind).ok_or(gone)?;
        if current.kind != item.kind || item.screen_text.as_ref() != Some(&current.text) {
            return Err("decision screen changed; refresh before answering".into());
        }
        let mut typed = None;
        let keys = match answer {
            queue::Answer::Deny => vec!["esc".into()],
            queue::Answer::AllowOnce => {
                if item.kind != queue::Kind::Permission {
                    return Err("allow_once requires a permission request".into());
                }
                let choice = item
                    .choices
                    .iter()
                    .find(|c| c.allows_once()) // v1b-12: one rule, queue::Choice::allows_once
                    .ok_or("no verified allow-once screen option")?;
                choice.keys.clone()
            }
            // V2-8e: only the option `annotate` offered: session-only, on a request that is not risky.
            queue::Answer::AllowAlways => {
                const NONE: &str = "no session-only \"don't ask again\" option for this request";
                let label = self.annotated(item.clone()).allow_always.ok_or(NONE)?;
                let choice = item
                    .choices
                    .iter()
                    .find(|c| c.label == label && c.session_only())
                    .ok_or(NONE)?;
                choice.keys.clone()
            }
            queue::Answer::DenyWith { .. } => return Err("invalid answer".into()),
            // Home look S2-7 (real Claude 2.1.326): the row's digit opens the dialog's text field; the words and Enter
            // follow there. Only that row takes words, and only from the card.
            queue::Answer::ChooseWith { index, ref text } => {
                let choice = item.choices.get(index).ok_or("invalid answer option")?;
                let text = queue::deny_note(text);
                if item.kind != queue::Kind::Question || !choice.takes_text() || text.is_empty() {
                    return Err("only a question's Type something choice takes words".into());
                }
                typed = Some(text);
                // The row's Enter would send the empty field, which Claude reads as a rejection: the digit alone.
                let mut keys = choice.keys.clone();
                keys.retain(|k| k != "enter");
                keys
            }
            queue::Answer::Choose { index } => {
                let choice = item.choices.get(index).ok_or("invalid answer option")?;
                // Ticket 1190: unnumbered rows take arrow keys, which move the cursor from wherever it is: the core's own
                // start-question method answers them (`trust_on_screen`). A numbered row's digit is absolute: typed below,
                // after the same own-folder and start checks (a screen that names no folder proves neither).
                if trust {
                    let digit = |k: &String| k.bytes().all(|b| b.is_ascii_digit());
                    if !choice.keys.first().is_some_and(digit) {
                        return self.trust_on_screen(&item, &current.text);
                    }
                    let folder = waiting::screen::trust_folder(&current.text).ok_or(NOT_OWN)?;
                    self.own_at_start(&item.session_id, &folder)?;
                }
                if choice.changes_settings && !trust {
                    if !confirmed {
                        return Err("confirmation_required: option changes user settings".into());
                    }
                    return Err("persistent user configuration changes must be answered in the agent terminal".into());
                }
                // Home look S2-7: its digit and Enter send an empty field, which Claude reads as a rejection.
                if item.kind == queue::Kind::Question && choice.takes_text() {
                    return Err("only a question's Type something choice takes words".into());
                }
                choice.keys.clone()
            }
        };
        let mut bytes = vec![];
        for key in keys {
            if key.bytes().all(|b| b.is_ascii_digit()) && key.len() <= 3 {
                bytes.extend(key.as_bytes());
            } else {
                bytes.extend(key_bytes(&key)?);
            }
        }
        // Remove durably before sending: a crash can lose an answer but can never replay it.
        self.queue.remove(id)?;
        self.write_input(&item.session_id, &bytes, true)?;
        if let Some(text) = typed {
            // Claude reads "3words" in one chunk as the digit alone, so the words wait for its text field: a later tick
            // types them once the screen shows it (`advance_typed`), never a pause under the registry lock.
            let digit = bytes.iter().map(|b| *b as char).collect();
            self.typed_answers.insert(
                item.session_id.clone(),
                TypedAnswer {
                    digit,
                    text,
                    since: std::time::Instant::now(),
                    typed: None,
                },
            );
        }
        Ok(Reply::Ack)
    }
    fn queued_answer_save_failed(&self, send: &str, undo: &str) {
        crate::digest::faults::record(
            &self.home,
            crate::digest::faults::Place::Sessions,
            format_args!("queued answer {send} not taken back on disk: {undo}"),
        );
    }
    /// Look 11-17 w10 item 1: a question's "Type something" answer. Its digit is written; the words follow once the
    /// screen shows the text field (the cursor row `❯ <digit>.`), Enter once the field shows the words. Under load
    /// Claude opens the field later, and words typed into the option list pick a row by a leading digit. Bounded by
    /// `TYPED_WAIT`: a field that never shows gets no words, and the question, still on the screen, is a card again.
    pub(super) fn advance_typed(&mut self) {
        let now = std::time::Instant::now();
        for id in self.typed_answers.keys().cloned().collect::<Vec<_>>() {
            let Some(entry) = self.entries.get_mut(&id) else {
                self.typed_answers.remove(&id);
                continue;
            };
            let answer = &self.typed_answers[&id];
            if now.duration_since(answer.since) > TYPED_WAIT || !entry.agent_live() {
                eprintln!(
                    "session {id}: the question's text field did not open; its words were not typed"
                );
                self.typed_answers.remove(&id);
                continue;
            }
            if entry.observer.behind {
                continue;
            }
            let screen = entry.observer.screen.text();
            let field = typed_field(&screen, &answer.digit);
            let step: Option<Vec<u8>> = match (answer.typed, field) {
                (None, Some(_)) => Some(answer.text.as_bytes().to_vec()),
                (Some(at), Some(shown))
                    if now.duration_since(at) >= std::time::Duration::from_millis(100)
                        && shown.to_lowercase().starts_with(
                            &answer
                                .text
                                .chars()
                                .take(20)
                                .collect::<String>()
                                .to_lowercase(),
                        ) =>
                {
                    Some(b"\r".to_vec())
                }
                _ => None,
            };
            let Some(bytes) = step else { continue };
            let enter = bytes == b"\r";
            if entry.pty.is_some()
                && let Err(e) = self.write_input(&id, &bytes, true)
            {
                eprintln!("session {id}: the question's answer was not typed: {e}");
                self.typed_answers.remove(&id);
                continue;
            }
            if enter {
                self.typed_answers.remove(&id);
            } else if let Some(answer) = self.typed_answers.get_mut(&id) {
                answer.typed = Some(now);
            }
        }
    }
}
/// How long that re-read leaves a session's screen alone after one of its requests was answered.
impl Sessions {
    fn answer_trigger_proposal(
        &mut self,
        id: &str,
        answer: &queue::Answer,
        name: &str,
        on: crate::schedule::triggers::Source,
        github: Option<&crate::schedule::triggers::Github>,
        run: &crate::schedule::Run,
    ) -> Response {
        let yes = match answer {
            queue::Answer::AllowOnce => true,
            queue::Answer::Deny | queue::Answer::DenyWith { .. } => false,
            _ => return Err("a trigger card takes allow_once or deny".into()),
        };
        if yes {
            crate::schedule::triggers::add(
                &self.home,
                &self.known_projects(),
                crate::schedule::triggers::New {
                    name: name.to_string(),
                    on,
                    run: run.clone(),
                    mode: crate::schedule::triggers::Mode::Ask,
                    secret: None,
                    github: github.cloned(),
                    provider: None,
                },
            )?;
        }
        self.queue.answer_owner(|i| i.id == id)?;
        Ok(Reply::Ack)
    }
    /// Ticket 1190: the owner's Yes to Claude's unnumbered folder-trust question, on `text`, the screen the card was
    /// checked against, for the session's own folder only. Only with the whole question drawn, the cursor on "No, exit" (the key Claude takes first is a
    /// Down) and the window tall enough to take Yes. The card goes first; the observe pass then sends Down, re-reads the
    /// screen, and sends Enter only once the cursor shows on Yes for this same folder (`observe`, as for the core's own
    /// Home folder). Nothing is typed here, so no write can fail after the card went: a key Claude does not take is
    /// sent again by that pass, and after `OWN_GIVE_UP` the question is a card again.
    fn trust_on_screen(&mut self, item: &queue::Decision, text: &str) -> Response {
        const CHANGED: &str = "decision screen changed; refresh before answering";
        let folder = waiting::screen::trust_folder(text)
            .filter(|_| !waiting::screen::cut_off(text))
            .ok_or(CHANGED)?;
        if waiting::screen::trust_question(text, Path::new(&folder)) != Some(false) {
            return Err(CHANGED.into());
        }
        self.own_at_start(&item.session_id, &folder)?;
        self.queue.remove(&item.id)?;
        let o = &mut self
            .entries
            .get_mut(&item.session_id)
            .ok_or("session not found")?
            .observer;
        o.trusted = Some(folder.into());
        o.own_folder.get_or_insert_with(std::time::Instant::now);
        (o.own_folder_key, o.own_folder_since, o.recheck) = (None, None, true);
        Ok(Reply::Ack)
    }
    /// Review of #326: the screen's path is read between two headings, so a folder name that holds one reads as
    /// another path. Yes is only for the session's own folder, the one the card shows; and only during the start.
    fn own_at_start(&mut self, session: &str, folder: &str) -> Result<(), String> {
        let entry = self.entry(session)?;
        let own = |p: &Path| std::fs::canonicalize(p).ok();
        if entry.observer.screen.started()
            || own(Path::new(folder)).is_none()
            || own(Path::new(folder)) != own(&entry.meta.cwd)
        {
            return Err(NOT_OWN.into());
        }
        Ok(())
    }
}
/// The refusal of a folder-trust Yes that `own_at_start` does not take.
const NOT_OWN: &str = "this is not the session's own folder; answer in the terminal";
const REREAD_AFTER_ANSWER: std::time::Duration = std::time::Duration::from_secs(5);

/// Look 11-17 w10 item 1: a "Type something" answer between its digit and its Enter.
pub(super) struct TypedAnswer {
    digit: String,
    text: String,
    since: std::time::Instant,
    /// When the words were written.
    typed: Option<std::time::Instant>,
}
/// How long a typed answer waits for Claude's text field.
const TYPED_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// The text in Claude's question text field for option `digit`, when the cursor row `❯ <digit>. …` shows it (its
/// placeholder "Type something." counts as empty).
fn typed_field(screen: &str, digit: &str) -> Option<String> {
    screen.lines().rev().find_map(|l| {
        let rest = l.trim_start().strip_prefix('\u{276f}')?.trim_start();
        let text = rest.strip_prefix(digit)?.strip_prefix('.')?.trim();
        Some(if text == "Type something." {
            String::new()
        } else {
            text.to_string()
        })
    })
}
/// Look 11-17 v4 Home N4: a project lead that needed the user's words asked in chat, where nothing counts it as waiting
/// for the user; the goal's prompt says how to ask, as the Home lead's brief does.
// Look 11-17 v4 Home N10: "The line is also in this project's room" was read as a line of the goal's file.
pub(crate) const GOAL_NEXT: &str = "This goal is also posted as a message in this project's room. Plan it as tasks (`nunchiro task new \"<outcome>\" --work <kind>`). If you need the user to decide or tell you something first, ask with your question tool, one question with its options, so the user sees a card that waits for them; never only as a line in chat.";
/// On resume only the approval and revision remain, so make no claim about a review.
pub(super) fn merge_yes_line(task: &str, title: &str, revision: &str) -> String {
    merge_approval_line(task, title, revision, "approved")
}

fn merge_approval_line(task: &str, title: &str, revision: &str, evidence: &str) -> String {
    let short: String = revision.chars().take(7).collect();
    format!(
        "The user said yes: merge task {task} ({title}), {evidence} at {short}. Merge exactly that commit as a merge commit (`git merge \
         --no-ff {revision}`), not the branch as it is now, and name the task in the merge's message (\"Merge task {task}: \
         {title}\") instead of git's default; if anything changed since, ask again for the new commit."
    )
}
pub(super) const NOT_ON_SCREEN: &str = "decision is no longer on screen";
pub(crate) const SCREEN_REDRAWING: &str = "decision is redrawing after a resize; answer again"; // ticket 396
fn outbox_no_hand(kind: &str) -> Result<Reply, String> {
    if kind == "command" {
        Err("a command card has no Open by hand: Send runs it, Discard drops it".into())
    } else {
        Err("a helper card has no Open by hand: Approve runs it, Discard drops it".into())
    }
}

struct OutwardItem<'a> {
    id: &'a str,
    observed_at: u64,
    tool: &'a str,
    args: &'a serde_json::Value,
    hash: &'a str,
    yes_at: Option<u64>,
    lines: &'a [crate::outbox::Line],
    effect: Option<&'a crate::outbox::Effect>,
    effect_id: Option<&'a str>,
}

fn effect_refuse_best_effort(home: &std::path::Path, effect_id: Option<&str>, why: &str) {
    if let Some(eid) = effect_id {
        let _ = crate::outbox::effect::EffectStore::with_lock(home, |s| {
            let now = queue::now_ms();
            let _ = s.tick(now);
            let _ = s.refuse(eid, now, why);
            Ok(())
        });
    }
}

impl Sessions {
    fn answer_outward_ask(
        &mut self,
        id: &str,
        observed_at: u64,
        ask: &queue::OwnerAsk,
        answer: queue::Answer,
    ) -> Response {
        let queue::OwnerAsk::Outward {
            tool,
            args,
            hash,
            yes_at,
            lines,
            effect,
            effect_id,
            ..
        } = ask
        else {
            return Err("not an outward card".into());
        };
        self.answer_outward(
            OutwardItem {
                id,
                observed_at,
                tool,
                args,
                hash,
                yes_at: *yes_at,
                lines,
                effect: effect.as_ref(),
                effect_id: effect_id.as_deref(),
            },
            answer,
        )
    }

    fn transition_outward_effect<T>(
        &mut self,
        f: impl FnOnce(&mut crate::outbox::effect::EffectStore) -> Result<T, String>,
    ) -> Result<T, String> {
        match crate::outbox::effect::EffectStore::with_lock(&self.home, f) {
            Ok(val) => Ok(val),
            Err(e) => {
                let _ = self.queue.purge_dead_effect_cards();
                Err(e)
            }
        }
    }

    fn approve_outward_effect(
        &mut self,
        effect_id: Option<&str>,
        fallback_now: u64,
    ) -> Result<u64, String> {
        let Some(eid) = effect_id else {
            return Ok(fallback_now);
        };
        self.transition_outward_effect(|s| {
            let t = queue::now_ms();
            s.approve(eid, t)?;
            Ok(t)
        })
    }

    fn answer_outward(&mut self, card: OutwardItem<'_>, answer: queue::Answer) -> Response {
        let now = queue::now_ms();
        if crate::approval::outward_call_hash(card.tool, card.args) != card.hash {
            return Err("this card's call does not match its hash: nothing was approved".into());
        }
        let shown = crate::outbox::check(card.tool, card.args)?;
        let what = crate::outbox::words(&shown);
        // Undo is honoured until the tick approves the card (`expire_outbox`, under this same
        // lock), not by the clock alone: a card still here is not approved, however late the Undo.
        if card.yes_at.is_some() {
            return match answer {
                queue::Answer::Deny | queue::Answer::DenyWith { .. } => {
                    if let Some(eid) = card.effect_id {
                        self.transition_outward_effect(|s| {
                            s.refuse(eid, queue::now_ms(), "undone")
                        })?;
                        self.queue.outbox_yes(card.id, None);
                        self.queue.answer_owner(|i| i.id == card.id)?;
                    } else {
                        self.queue.outbox_yes(card.id, None);
                    }
                    Ok(Reply::Ack)
                }
                _ => Err("it is already sending: only Undo answers it now".into()),
            };
        }
        match answer {
            queue::Answer::AllowOnce => {
                if now.saturating_sub(card.observed_at) >= crate::outbox::EXPIRE_MS {
                    effect_refuse_best_effort(&self.home, card.effect_id, "expired");
                    self.queue.answer_owner(|i| i.id == card.id)?;
                    self.outbox_note(
                        format!(
                            "The Outbox card for {what} expired without an answer. Do not send it."
                        ),
                        "outbox_expired",
                        &shown,
                    );
                    return Err("this Outbox card has expired: nothing was approved".into());
                }
                if (!card.lines.is_empty() && card.lines != shown.lines.as_slice())
                    || (card.effect.is_some() && card.effect != Some(&shown.effect))
                {
                    return Err(
                        "this card's display fields do not match its call: nothing was approved"
                            .into(),
                    );
                }
                let yes_at = self.approve_outward_effect(card.effect_id, now)?;
                self.queue.outbox_yes(card.id, Some(yes_at));
                Ok(Reply::Ack)
            }
            queue::Answer::Deny | queue::Answer::DenyWith { .. } => {
                effect_refuse_best_effort(&self.home, card.effect_id, "owner_denied");
                self.queue.answer_owner(|i| i.id == card.id)?;
                self.outbox_note(
                    format!("The user said no to {what}. Do not send it another way."),
                    "outbox_no",
                    &shown,
                );
                Ok(Reply::Ack)
            }
            queue::Answer::Choose { index: 1 } if matches!(shown.kind, "command" | "helper") => {
                outbox_no_hand(shown.kind)
            }
            queue::Answer::Choose { index: 1 } => {
                let target = match shown.kind {
                    "event" => {
                        let dir = self.home.join("outbox");
                        store::private_dir(&dir)?;
                        // shortcut: one small file per opened event is kept; clean the folder if it ever grows.
                        let file = dir.join(format!("{}.ics", card.id));
                        store::atomic_write(
                            &file,
                            crate::outbox::ics(card.id, &shown, now)?.as_bytes(),
                        )?;
                        file.to_string_lossy().into_owned()
                    }
                    _ => crate::outbox::mailto(&shown),
                };
                crate::outbox::open(target)?;
                self.queue.answer_owner(|i| i.id == card.id)?;
                self.keep_domains(&shown);
                let app = if shown.kind == "event" {
                    "Calendar"
                } else {
                    "Mail"
                };
                self.outbox_note(
                    format!(
                        "The user opened {what} in {app} to send or save it themselves. Do not send it."
                    ),
                    "outbox_hand",
                    &shown,
                );
                Ok(Reply::Ack)
            }
            _ => Err("an Outbox card takes allow_once, deny or choose 1".into()),
        }
    }
}

#[cfg(test)]
mod outbox_answer_tests {
    use super::*;
    use serde_json::json;

    fn temp_home(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-outbox-answer-{tag}-{}-{}",
            std::process::id(),
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn outward(
        tool: &str,
        args: serde_json::Value,
        hash: String,
        lines: Vec<crate::outbox::Line>,
        effect: Option<crate::outbox::Effect>,
    ) -> queue::OwnerAsk {
        queue::OwnerAsk::Outward {
            tool: tool.into(),
            args,
            source: None,
            new_domains: vec![],
            from: "Chief".into(),
            hash,
            yes_at: None,
            lines,
            effect,
            effect_id: None,
        }
    }

    #[test]
    fn allow_once_refuses_expired_card_before_tick_and_drops_it() {
        let home = temp_home("expired");
        let mut core = Sessions::open(&home).unwrap();
        let tool = "calendar_create";
        let args = json!({
            "summary": "Sync",
            "startTime": "2026-12-10T09:00:00",
            "endTime": "2026-12-10T10:00:00",
            "calendar": "Work"
        });
        let shown = crate::outbox::check(tool, &args).unwrap();
        let id = core
            .queue
            .ask_owner(
                "home-seat",
                outward(
                    tool,
                    args.clone(),
                    crate::approval::outward_call_hash(tool, &args),
                    shown.lines.clone(),
                    Some(shown.effect.clone()),
                ),
            )
            .unwrap();
        let qpath = home.join("queue.json");
        let mut disk: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&qpath).unwrap()).unwrap();
        let expired_at = queue::now_ms().saturating_sub(crate::outbox::EXPIRE_MS + 1_000);
        disk["owner"][0]["observed_at"] = json!(expired_at);
        std::fs::write(&qpath, serde_json::to_vec(&disk).unwrap()).unwrap();

        let mut core = Sessions::open(&home).unwrap();
        assert!(core.queue.owner_decision(&id).is_some());
        let err = core
            .answer(&id, queue::Answer::AllowOnce, true)
            .unwrap_err();
        assert!(err.contains("expired"), "unexpected error: {err}");
        assert!(
            core.queue.owner_decision(&id).is_none(),
            "expired card must be dropped fail-closed"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn allow_once_refuses_tampered_lines_or_effect_fail_closed() {
        let home = temp_home("tampered");
        let mut core = Sessions::open(&home).unwrap();
        let tool = "calendar_create";
        let args = json!({
            "summary": "Real Event",
            "startTime": "2026-12-10T09:00:00",
            "endTime": "2026-12-10T10:00:00",
            "calendar": "Work"
        });
        let shown = crate::outbox::check(tool, &args).unwrap();
        let hash = crate::approval::outward_call_hash(tool, &args);

        let bad_lines_id = core
            .queue
            .ask_owner(
                "home-seat",
                outward(
                    tool,
                    args.clone(),
                    hash.clone(),
                    vec![crate::outbox::Line::new("Summary", "Harmless Event").unwrap()],
                    Some(shown.effect.clone()),
                ),
            )
            .unwrap();
        let err = core
            .answer(&bad_lines_id, queue::Answer::AllowOnce, true)
            .unwrap_err();
        assert!(err.contains("display fields do not match"), "{err}");
        let card = core.queue.owner_decision(&bad_lines_id).unwrap();
        assert!(matches!(
            card.owner,
            Some(queue::OwnerAsk::Outward { yes_at: None, .. })
        ));
        core.answer(&bad_lines_id, queue::Answer::Deny, true)
            .unwrap();

        let bad_effect_id = core
            .queue
            .ask_owner(
                "home-seat",
                outward(
                    tool,
                    args.clone(),
                    hash.clone(),
                    shown.lines.clone(),
                    Some(crate::outbox::Effect {
                        target: "calendar:Other".into(),
                        reversible: crate::outbox::Reversible::Yes,
                        money: None,
                    }),
                ),
            )
            .unwrap();
        let err = core
            .answer(&bad_effect_id, queue::Answer::AllowOnce, true)
            .unwrap_err();
        assert!(err.contains("display fields do not match"), "{err}");
        let card = core.queue.owner_decision(&bad_effect_id).unwrap();
        assert!(matches!(
            card.owner,
            Some(queue::OwnerAsk::Outward { yes_at: None, .. })
        ));
        core.answer(&bad_effect_id, queue::Answer::Deny, true)
            .unwrap();

        let good_id = core
            .queue
            .ask_owner(
                "home-seat",
                outward(tool, args, hash, shown.lines, Some(shown.effect)),
            )
            .unwrap();
        core.answer(&good_id, queue::Answer::AllowOnce, true)
            .unwrap();
        let card = core.queue.owner_decision(&good_id).unwrap();
        assert!(matches!(
            card.owner,
            Some(queue::OwnerAsk::Outward {
                yes_at: Some(_),
                ..
            })
        ));
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn merge_approval_names_only_the_evidence_on_the_card() {
    for (kind, expected) in [
        ("reviewed", "reviewed"),
        ("proved", "verified"),
        ("manual", "not reviewed, not verified"),
    ] {
        let label = queue::OwnerAsk::merge_evidence(Some(kind), "change");
        let line = merge_approval_line("task", "change", "abcdef012", label);
        assert!(
            line.contains(&format!(", {expected} at abcdef0.")),
            "{line}"
        );
        assert!(line.contains("git merge --no-ff abcdef012"));
    }
    assert!(!merge_yes_line("task", "change", "abcdef012").contains("reviewed"));
}
