//! The seat ring is bounded. Evidence about writers and the identity of each staffing attempt are not.
use super::{Ledger, Seat, Task};
use nunchiro_vocab::{Harness, Maker, RouteStamp};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct WriterFact {
    pub session: String,
    pub maker: Maker,
    pub harness: Harness,
    pub account_fingerprint: Option<String>,
    pub role_id: String,
    pub bot: Option<String>,
    pub level: Option<crate::team::Level>,
    pub root: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct StaffingReceipt {
    pub role: String,
    pub key: String,
    pub receipt: String,
    pub session: Option<String>,
    pub route: Option<RouteStamp>,
    pub fingerprint: Option<String>,
    pub strict: bool,
    pub assigned: bool,
}

impl Task {
    pub(crate) fn bindable_route(&self, receipt: &str) -> Result<usize, String> {
        if self.closed.is_some() {
            return Err(format!("no open task {}", self.id));
        }
        self.staffing
            .iter()
            .position(|r| r.receipt == receipt && !r.assigned && r.session.is_none())
            .ok_or_else(|| "operation not granted".into())
    }

    pub(crate) fn writer_seat_model(&self, seat: &Seat) -> Option<String> {
        let non_empty =
            |m: Option<&str>| m.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        non_empty(seat.route.as_ref().and_then(|r| r.model.as_deref())).or_else(|| {
            self.staffing
                .iter()
                .rev()
                .find(|r| r.session.as_deref() == Some(seat.session.as_str()))
                .and_then(|r| non_empty(r.route.as_ref().and_then(|rt| rt.model.as_deref())))
        })
    }
}

impl Ledger {
    pub(crate) fn staffing_key(
        &self,
        id: &str,
        role: &str,
        key: &str,
        stale: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let mut result = String::new();
        self.change_task_with_wakes(id, |t, _| {
            if t.closed.is_some() {
                return Err(format!("no open task {id}"));
            }
            // A retired start needs a new token: admission also remembers the original token.
            t.staffing.retain(|r| {
                !(r.role == role
                    && r.key == key
                    && !r.assigned
                    && r.session.as_deref().is_some_and(&stale))
            });
            if let Some(r) = t
                .staffing
                .iter()
                .find(|r| r.role == role && r.key == key && (!key.is_empty() || !r.assigned))
            {
                result = r.receipt.clone();
                return Ok(false);
            }
            result = format!("route-{}", crate::store::new_id()?);
            t.staffing.push(StaffingReceipt {
                role: role.into(),
                key: key.into(),
                receipt: result.clone(),
                session: None,
                route: None,
                fingerprint: None,
                strict: false,
                assigned: false,
            });
            Ok(true)
        })?;
        Ok(result)
    }
    pub(crate) fn bind_route(
        &self,
        id: &str,
        receipt: &str,
        session: &str,
        stamp: &RouteStamp,
        fp: Option<String>,
        strict: bool,
    ) -> Result<(), String> {
        self.change_task_with_wakes(id, |t, _| {
            let index = t.bindable_route(receipt)?;
            let r = &mut t.staffing[index];
            r.session = Some(session.into());
            r.route = Some(stamp.clone());
            r.fingerprint = fp;
            r.strict = strict;
            Ok(true)
        })?;
        Ok(())
    }
    pub(crate) fn retire_unassigned(&self, id: &str, session: &str) {
        let _ = self.change_task_with_wakes(id, |t, _| {
            let before = t.staffing.len();
            t.staffing
                .retain(|r| r.assigned || r.session.as_deref() != Some(session));
            Ok(before != t.staffing.len())
        });
    }
    pub(crate) fn release_route(&self, id: &str, receipt: &str, session: &str) {
        let _ = self.change_task_with_wakes(id, |t, _| {
            if let Some(r) = t.staffing.iter_mut().find(|r| {
                r.receipt == receipt && !r.assigned && r.session.as_deref() == Some(session)
            }) {
                r.session = None;
                return Ok(true);
            }
            Ok(false)
        });
    }
}
fn fact(seat: &Seat, t: &Task) -> WriterFact {
    let r = t
        .staffing
        .iter()
        .find(|r| r.session.as_ref() == Some(&seat.session));
    let route = r.and_then(|r| r.route.as_ref());
    let harness = route.map(|s| s.harness.clone()).unwrap_or_else(|| {
        Harness(
            seat.kind
                .map(|k| crate::team::agent_key(k, None))
                .unwrap_or_default(),
        )
    });
    let maker = route
        .map(|s| s.maker_seen.clone().unwrap_or_else(|| s.maker.clone()))
        .unwrap_or_else(|| match harness.as_str() {
            "claude" => Maker("anthropic".into()),
            "codex" => Maker("openai".into()),
            _ => Maker::unknown(),
        });
    let root = seat
        .follows
        .as_ref()
        .and_then(|prev| t.writer_facts.iter().find(|w| &w.session == prev))
        .map(|w| w.root.clone())
        .unwrap_or_else(|| super::breaker::seat_lineage_root(t, &seat.session));
    WriterFact {
        session: seat.session.clone(),
        maker,
        harness,
        bot: seat.bot.clone(),
        role_id: r.map_or_else(|| seat.role.clone(), |r| r.role.clone()),
        account_fingerprint: r.and_then(|r| r.fingerprint.clone()),
        level: route.and_then(|s| crate::team::Level::parse(s.level.as_deref()?)),
        root,
    }
}
pub(super) fn remember(t: &mut Task, prev: &Task) {
    for r in &mut t.staffing {
        if let Some(seat) = t
            .seats
            .iter_mut()
            .find(|s| Some(&s.session) == r.session.as_ref())
        {
            r.assigned = true;
            seat.route.clone_from(&r.route);
        }
    }
    for s in prev.seats.iter().chain(&t.seats).filter(|s| s.writes) {
        let w = fact(s, t);
        if let Some(old) = t
            .writer_facts
            .iter_mut()
            .find(|x| x.session == s.session && (x.maker.is_unknown() || x.maker == w.maker))
        {
            if !w.maker.is_unknown() || old.harness.0.is_empty() {
                *old = w;
            }
        } else if !w.maker.is_unknown() || !t.writer_facts.iter().any(|x| x.session == s.session) {
            t.writer_facts.push(w);
        }
    }
}

pub(super) fn only_receipts(task: &Task, prev: &Task) -> bool {
    let mut copy = prev.clone();
    copy.staffing.clone_from(&task.staffing);
    copy.result.clone_from(&task.result);
    &copy == task
}
