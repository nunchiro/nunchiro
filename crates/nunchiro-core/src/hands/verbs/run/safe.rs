//! Single-step execution shared by safe batches and guidance.
use super::{
    Act, Checked, HandVerb, HandsReply, HelperVerbOpts, LeaseView, OpEnd, OpHold, OutboxBridge,
    StepDecision, Value, autonomy, ensure_kill_switch_for_session_action, guide, json, lease,
    redact_snapshot_reply, run_helper_verb, signin, steer, step, taint,
};
use crate::hands::{authority, batch::Series, gate, latch};
use nunchiro_wire::{
    BatchStatus::{self, MayHaveRun, Stopped},
    HandsRefusalCode,
};

fn check_current(act: &Act<'_>, lease: &LeaseView, revision: u64) -> Result<(), String> {
    check_context(act, revision)?;
    if act.deadline.1.is_some() && lease::for_home(act.home).tripped(act.session_id) {
        return Err(HandsRefusalCode::AppDenied.format("Careful does not allow batches"));
    }
    if let Some(why) = gate::refusal(act.home, &lease.under()) {
        return Err(why);
    }
    Ok(())
}

fn check_context(act: &Act<'_>, revision: u64) -> Result<(), String> {
    let (home, sid, app) = (act.home, act.session_id, &act.bundle);
    if act.deadline.left().is_zero() {
        return Err("batch_deadline".into());
    }
    if !steer::current(home, sid, &act.stamp)
        || authority::revision(home) != revision
        || latch::covers(home, sid, app)
    {
        return Err(step::superseded());
    }
    steer::check_act(home, sid, app, act.snapshot_id).map_err(|e| e.told())?;
    if !act.is_open() || taint::locked(home, app) {
        return Err(steer::SIGNED_IN.told());
    }
    Ok(())
}

fn safe_check(
    act: &Act<'_>,
    lease: &LeaseView,
    revision: u64,
    outbox: &impl OutboxBridge,
) -> Result<step::LiveElementWitness, String> {
    check_current(act, lease, revision)?;
    ensure_kill_switch_for_session_action(act.home, act.session_id, &act.bundle, &act.team)?;
    let active = lease::for_home(act.home).check_active(
        act.session_id,
        &act.bundle,
        &act.team,
        crate::queue::now_ms(),
    )?;
    if active.lease_id != lease.lease_id || active.ops_left == 0 {
        return Err("lease_ended".into());
    }
    let under = lease.under();
    if signin::hides(act.home, &act.bundle, &under, act.deadline.left()) {
        return Err(steer::SIGNED_IN.told());
    }
    check_current(act, lease, revision)?;
    let checked = act.check(None, &under, outbox)?;
    check_current(act, lease, revision)?;
    match checked {
        Checked::Off(data) => Err(data["reason"].as_str().unwrap_or("ref_stale").into()),
        Checked::Decided(d)
            if d.safe
                && matches!(d.decision, StepDecision::Press(_))
                && !d.witness.secure_field
                && !d.witness.subrole.contains("Secure")
                && !d.witness.role.contains("Secure")
                && !d.witness.role.is_empty() =>
        {
            Ok(d.witness)
        }
        _ => Err("not_safe".into()),
    }
}

fn reserve(act: &Act<'_>, lease: &LeaseView, revision: u64) -> Result<OpHold, String> {
    let hold = act.reserve()?;
    if let Err(why) = check_current(act, lease, revision) {
        lease::for_home(act.home).settle_op(hold, OpEnd::NotStarted);
        return Err(why);
    }
    Ok(hold)
}

impl Series {
    fn prepare(
        &mut self,
        act: &Act<'_>,
        outbox: &impl OutboxBridge,
    ) -> Result<(OpHold, step::LiveElementWitness), String> {
        let w = safe_check(act, &self.lease, self.revision, outbox)?;
        let context = (
            w.pid_start_stamp.clone(),
            w.window_title.clone(),
            w.origin_outer.clone(),
            w.origin_inner.clone(),
        );
        if w.dialog != Some(false)
            || (w.in_web_content && w.origin_outer.is_empty())
            || self.context.get_or_insert(context.clone()) != &context
        {
            return Err("ref_stale".into());
        }
        let mut hold = reserve(act, &self.lease, self.revision)?;
        hold.revision = Some(self.revision);
        Ok((hold, w))
    }
    pub(in crate::hands) fn one(
        &mut self,
        act: &Act<'_>,
        outbox: &impl OutboxBridge,
    ) -> Result<(), (BatchStatus, String)> {
        let (hold, w) = self.prepare(act, outbox).map_err(|why| (Stopped, why))?;
        let (end, res, _) = act.run(hold, Some(&w), false, None);
        autonomy::end_if_over(act.home, act.session_id, outbox);
        let reply = res.map(|d| act.reply(d));
        super::super::record_verb_outcome(
            act.home,
            act.caller,
            &act.bundle,
            act.verb,
            &reply,
            None,
        );
        if let Ok(HandsReply::VerbResult { data, .. }) = &reply {
            autonomy::strike(act.home, act.session_id, &act.bundle, data, outbox);
            if end == OpEnd::Ran
                && data["ok"] == true
                && data["may_have_run"] != true
                && data["reason"].is_null()
            {
                return Ok(());
            }
            if end == OpEnd::NotStarted {
                return Err((
                    Stopped,
                    data["reason"].as_str().unwrap_or("not_started").into(),
                ));
            }
        }
        if end == OpEnd::NotStarted {
            return Err((Stopped, reply.err().unwrap_or_else(|| "not_started".into())));
        }
        Err((MayHaveRun, "may_have_run".into()))
    }
    pub(in crate::hands) fn snapshot(&self, act: &Act<'_>) -> Option<Value> {
        let valid =
            || check_current(act, &self.lease, self.revision).is_ok() && self.lease.read_text;
        if !valid() {
            return None;
        }
        let verb = HandVerb::Snapshot {
            window: String::new(),
            tree: false,
        };
        let (_, result) = run_helper_verb(
            act.home,
            act.caller,
            act.permit().ok()?,
            &act.ticket,
            &verb,
            HelperVerbOpts {
                container_index: Some(match act.verb {
                    HandVerb::Press { index }
                    | HandVerb::Select { index, .. }
                    | HandVerb::SetValue { index, .. } => *index,
                    _ => return None,
                }),
                read_text: Some(true),
                ..act.opts(&self.lease.under())
            },
        );
        let mut data = result.ok()?;
        if !valid() || data["handoff"] == true {
            return None;
        }
        redact_snapshot_reply(&mut data);
        let id = data["snapshot_id"].as_str().filter(|id| !id.is_empty())?;
        let rows = data["elements"].as_array()?;
        let elements: Vec<_> = rows
            .iter()
            .take(12)
            .map(|row| {
                json!({
                    "index":row["index"], "role":row["role"],
                    "title":row["title"], "label":row["label"]
                })
            })
            .collect();
        steer::note_snapshot(act.home, act.session_id, id, &act.stamp);
        valid().then(|| {
            json!({
                "snapshot_id": id,
                "elements": elements,
                "truncated": rows.len()>12 || data["truncated"]==true
            })
        })
    }
}

pub(super) fn highlight(act: &Act<'_>, outbox: &impl OutboxBridge) -> Result<HandsReply, String> {
    let revision = authority::revision(act.home);
    let lease = lease::for_home(act.home).check_active(
        act.session_id,
        &act.bundle,
        &act.team,
        crate::queue::now_ms(),
    )?;
    let w = safe_check(act, &lease, revision, outbox).map_err(|_| guide::refused())?;
    let hold = reserve(act, &lease, revision)?;
    let token = guide::begin(act.home, None, revision);
    let (_, res, settlement) = act.run(hold, Some(&w), false, Some(token));
    autonomy::end_if_over(act.home, act.session_id, outbox);
    let current = match settlement {
        lease::Settlement::Active => check_current(act, &lease, revision).is_ok(),
        lease::Settlement::Spent => check_context(act, revision).is_ok(),
        lease::Settlement::Gone => false,
    };
    if !current
        || !lease::for_home(act.home).guide_active(token, revision)
        || !res.as_ref().is_ok_and(|data| data["ok"] == true)
    {
        guide::finish(act.home, token);
        return Err(guide::refused());
    }
    Ok(act.reply(json!({"ok":true})))
}
