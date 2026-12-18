//! A batch owns its original lease, ticket, epoch and deadline. Only one verb ever crosses the broker.
use super::{
    HandsCaller, HandsRefusalCode, HandsReply, HandsReq, OutboxBridge, authority, autonomy, broker,
    lease::{self, LeaseView},
    steer,
    verbs::{
        permit_for,
        run::{Act, Deadline},
        verb_act,
    },
};
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::{
    BatchStatus::{Executed, NotRun},
    HandVerb,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
const LIMIT: Duration = Duration::from_secs(20);

#[test]
fn batch_deadline_expires_on_either_clock() {
    let until = crate::queue::now_ms() + 20_000;
    assert_eq!(LIMIT.as_secs(), 20);
    assert!(Deadline(Instant::now(), Some(until)).left().is_zero());
    assert!(Deadline(Instant::now() + LIMIT, Some(1)).left().is_zero());
}

pub(in crate::hands) fn handle(
    home: &Path,
    caller: &HandsCaller,
    req: HandsReq,
    outbox: &impl OutboxBridge,
) -> Result<HandsReply, String> {
    let deadline = Deadline(
        Instant::now() + LIMIT,
        Some(crate::queue::now_ms() + 20_000),
    );
    crate::hands::verbs::check_hands_caller(caller)?;
    req.validate_batch()
        .map_err(|e| HandsRefusalCode::UnsupportedOp.format(e))?;
    let HandsReq::Batch {
        bundle_id,
        snapshot_id,
        steps,
        session_id,
        ..
    } = req
    else {
        unreachable!()
    };
    let sid = caller
        .session_id
        .as_deref()
        .filter(|s| session_id.as_deref().is_none_or(|id| id == *s))
        .ok_or_else(|| {
            HandsRefusalCode::PermissionDenied.format("batch requires the calling session")
        })?;
    let stamp = steer::stamp(home, sid);
    let revision = authority::revision(home);
    crate::team::mark_outside(home, sid, crate::team::Source::Tool)
        .map_err(|e| HandsRefusalCode::EffectBlocked.format(&e.to_string()))?;
    let (permit, _) = permit_for(home, caller, &bundle_id)?;
    let bundle = permit.bundle_id().to_owned();
    let team = permit.team_id().to_owned();
    let lease = lease::for_home(home).check_active(sid, &bundle, &team, crate::queue::now_ms())?;
    if lease::for_home(home).tripped(sid)
        || lease.profile.min(autonomy::profile_now(home, &bundle)) == HandsProfile::Careful
    {
        return Err(HandsRefusalCode::AppDenied.format("Careful does not allow batches"));
    }
    let mut series = Series {
        lease,
        revision,
        context: None,
    };
    let ticket = broker::for_home(home).app_ticket(&bundle);
    let mut statuses = vec![NotRun; steps.len()];
    let mut reason = None;
    let mut snapshot = None;
    for (i, step) in steps.into_iter().enumerate() {
        let verb = HandVerb::from(step);
        let act = Act {
            home,
            caller,
            session_id: sid,
            bundle: bundle.clone(),
            team: team.clone(),
            snapshot_id: &snapshot_id,
            kind: verb_act(&verb).expect("indexed step"),
            verb: &verb,
            stamp: stamp.clone(),
            ticket: ticket.clone(),
            deadline,
        };
        match series.one(&act, outbox) {
            Ok(()) => statuses[i] = Executed,
            Err((status, why)) => {
                statuses[i] = status;
                reason = Some(why);
                break;
            }
        }
        if i + 1 == statuses.len() {
            snapshot = series.snapshot(&act);
        }
    }
    Ok(HandsReply::Batch {
        steps: statuses,
        stop_reason: reason,
        snapshot,
    })
}

pub(super) struct Series {
    pub(super) lease: LeaseView,
    pub(super) revision: u64,
    pub(super) context: Option<(String, String, String, String)>,
}
