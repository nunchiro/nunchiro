//! Owner-only routine configuration and lead-scoped read-only routine status RPCs.

use super::*;
use crate::schedule::routine::{
    Action, AlongsideConfig, AlongsideStore, RoutineView, remove_state, state_summary,
    validate_config, views,
};
use std::collections::BTreeSet;

impl Sessions {
    pub(super) fn schedule_remove(&mut self, id: &str) -> Response {
        self.schedules.remove(id)?;
        self.schedules_changed();
        self.schedules
            .shown()
            .map(|schedules| Reply::Schedules { schedules })
    }

    /// Owner-only handler for `Request::Routine`: supports `List`, `Status`, `Set`, and `Clear`.
    pub(super) fn routine_op(&mut self, action: Action) -> Response {
        match action {
            Action::List => views(&self.home, None).map(|routines| Reply::Routines { routines }),
            Action::Status { entry_id } => self.routine_status(&entry_id, None),
            Action::Set {
                entry_id,
                mode,
                inputs,
                page,
                min_force_hours,
            } => {
                let exists = self.schedules.list()?.iter().any(|e| e.id == entry_id);
                if !exists {
                    return Err("no such schedule".into());
                }
                let mut cfg = AlongsideConfig {
                    entry_id: entry_id.clone(),
                    mode,
                    inputs,
                    page,
                    min_force_hours,
                    seal: String::new(),
                };
                cfg.inputs.sort();
                cfg.inputs.dedup();
                validate_config(&cfg)?;
                let mut store = AlongsideStore::load(&self.home)?;
                if store
                    .get(&entry_id)
                    .is_some_and(|p| p.inputs != cfg.inputs || p.mode != cfg.mode)
                {
                    remove_state(&self.home, &entry_id)?;
                }
                let saved = store.upsert(cfg)?;
                let state = state_summary(&self.home, &entry_id);
                crate::events::schedules_changed();
                Ok(Reply::Routines {
                    routines: vec![RoutineView {
                        config: saved,
                        state,
                    }],
                })
            }
            Action::Clear { entry_id } => {
                let mut store = AlongsideStore::load(&self.home)?;
                if !store.remove(&entry_id)? {
                    return Err("no alongside routine for this schedule".into());
                }
                crate::events::schedules_changed();
                views(&self.home, None).map(|routines| Reply::Routines { routines })
            }
        }
    }

    fn routine_status(&self, entry_id: &str, allowed: Option<&BTreeSet<String>>) -> Response {
        if !store::valid_id(entry_id) {
            return Err("routine entry_id is invalid".into());
        }
        if allowed.is_some_and(|ids| !ids.contains(entry_id)) {
            return Err("operation not granted".into());
        }
        let store = AlongsideStore::load(&self.home)?;
        let cfg = store
            .get(entry_id)
            .cloned()
            .ok_or_else(|| "no alongside routine for this schedule".to_string())?;
        let state = state_summary(&self.home, entry_id);
        Ok(Reply::Routines {
            routines: vec![RoutineView { config: cfg, state }],
        })
    }

    /// Agent authorization check for schedule and routine requests.
    ///
    /// Mutations (`Routine::Set`, `Routine::Clear`) are strictly owner-only and refused to all
    /// sessions (including leads and Home lead). Read-only `List` and `Status` follow `schedule_reach`.
    pub(super) fn check_schedule_agent(
        &self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Result<(), String> {
        match request {
            Request::Schedule(ScheduleReq::ScheduleList)
            | Request::Session(crate::api::SessionReq::SessionTidy { .. }) => {
                self.schedule_reach(caller).map(drop)
            }
            Request::Routine { action } if !action.is_mutation() => {
                self.schedule_reach(caller).map(drop)
            }
            Request::Routine { .. } => Err("operation not granted".into()),
            _ => Ok(()),
        }
    }

    /// Agent dispatch for schedule and read-only routine requests.
    pub(super) fn handle_agent_schedule(
        &mut self,
        caller: &crate::grants::Caller,
        request: &Request,
    ) -> Response {
        match request {
            Request::Schedule(ScheduleReq::ScheduleList) => {
                let place = self.schedule_reach(caller)?;
                self.schedules_in(place.as_deref())
                    .map(|schedules| Reply::Schedules { schedules })
            }
            Request::Schedule(ScheduleReq::SchedulePropose {
                who,
                when,
                task,
                level,
            }) => self.schedule_propose(caller, who, when, task.clone(), *level),
            Request::Schedule(ScheduleReq::ScheduleChange { id, change }) => {
                self.schedule_change(caller, id, change)
            }
            Request::Routine { action } if !action.is_mutation() => {
                let place = self.schedule_reach(caller)?;
                let ids: BTreeSet<String> = self
                    .schedules_in(place.as_deref())?
                    .into_iter()
                    .map(|e| e.id)
                    .collect();
                match action {
                    Action::List => {
                        views(&self.home, Some(&ids)).map(|routines| Reply::Routines { routines })
                    }
                    Action::Status { entry_id } => self.routine_status(entry_id, Some(&ids)),
                    Action::Set { .. } | Action::Clear { .. } => {
                        Err("operation not granted".into())
                    }
                }
            }
            Request::Routine { .. } => Err("operation not granted".into()),
            _ => Err("operation not granted".into()),
        }
    }
}
