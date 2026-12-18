//! One run of a session: one turn the owner asked for, or one fire of a schedule. A bot's lease without a card gets one
//! budget per app and run, so nothing the bot does itself (done and use again, a message from another agent, the core's
//! own "go on") gives it a second one. In memory only: after a restart there is no run, and so no lease without a card,
//! until the owner or a schedule speaks.
use super::{LeaseManager, LeaseRecord, LeaseState, LeaseView, Terms, WALL_JITTER_MS};
use crate::queue::receipt::HandsEnd;
use nunchiro_safety::hands_budget;
use nunchiro_vocab::HandsProfile;
use nunchiro_wire::HandsRefusalCode;
use std::time::{Duration, Instant};

/// The breaker's window, and how many stale snapshots or other hand-offs in it trip it.
const STRIKE_MS: u64 = 60_000;
const STALE_MAX: usize = 8;
const HANDOFF_MAX: usize = 3;
/// A session that works on nothing for this long after its last Hands call has ended its turn.
const TURN_OVER_MS: u64 = 5_000;

/// What is left of one app's budget in this run.
#[derive(Debug, Clone)]
struct Spent {
    bundle_id: String,
    ops_left: u32,
    until_ms: u64,
}

#[derive(Debug, Clone)]
struct Run {
    unattended: bool,
    scheduled_since: Option<u64>,
    /// Set when the run may not use Hands any more.
    over: bool,
    spent: Vec<Spent>,
}

impl Run {
    fn spent_in(&mut self, bundle_id: &str) -> Option<&mut Spent> {
        let mut all = self.spent.iter_mut();
        all.find(|s| s.bundle_id.eq_ignore_ascii_case(bundle_id))
    }
}

/// What the owner's Digest says about a bot's or a schedule's work. No word from any app's window is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLog {
    pub who: String,
    pub apps: Vec<String>,
    pub started_ms: u64,
    pub ended_ms: u64,
    pub ops: u32,
    pub end: HandsEnd,
}

#[derive(Debug, Default)]
pub(super) struct Seat {
    run: Option<Run>,
    /// Outlives a run: a lease the owner gave by card can go on over several turns.
    log: Option<RunLog>,
    log_id: u64,
    stale: Vec<u64>,
    handoffs: Vec<u64>,
    tripped: bool,
    used_ms: u64,
}

/// What a bot's request for an app it starts in on its own came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Auto {
    Given(LeaseView),
    /// This run's budget for the app is gone.
    Spent,
    /// No run is known, so only a card gives a lease.
    NoRun,
}

pub(crate) fn run_over() -> String {
    HandsRefusalCode::AppDenied.format(
        "this run's Mac app work is over; nothing more runs in any app. Finish without it, say what is left for the owner, and end your turn",
    )
}

impl Seat {
    fn note(&mut self, who: Option<String>, app: &str, end: HandsEnd, now_ms: u64) {
        let Some(who) = who else { return };
        if self.log.is_none() {
            self.log_id += 1;
        }
        let log = self.log.get_or_insert_with(|| RunLog {
            who,
            apps: Vec::new(),
            started_ms: now_ms,
            ended_ms: now_ms,
            ops: 0,
            end,
        });
        if !log.apps.iter().any(|a| a == app) {
            log.apps.push(app.to_string());
        }
        log.end = end;
    }
}

impl LeaseState {
    fn seat(&mut self, session_id: &str) -> &mut Seat {
        self.seats.entry(session_id.to_string()).or_default()
    }

    /// Takes the session's leases without a card away as if their time was over: an op that waits for the owner stays.
    fn end_autos(&mut self, session_id: &str) {
        let had = self.leases.len();
        let (gone, kept) = std::mem::take(&mut self.leases)
            .into_iter()
            .partition(|l| l.auto && l.session_id == session_id);
        self.leases = kept;
        let gone: Vec<LeaseRecord> = gone;
        for lease in gone {
            if !self
                .leases
                .iter()
                .any(|l| l.bundle_id.eq_ignore_ascii_case(&lease.bundle_id))
            {
                super::record_expired_bundle(&mut self.expired_bundles, &lease.bundle_id);
            }
        }
        if had > 0 && self.leases.is_empty() {
            self.expired_to_empty = true;
        }
    }

    /// An op of a lease without a card comes off the run's budget at once, and so does time that a stricter profile cut,
    /// so a lease that ends any way at all leaves the right rest.
    pub(super) fn note_auto_ops(&mut self, at: usize) {
        let lease = &self.leases[at];
        if !lease.auto {
            return;
        }
        let (session, bundle, left) = (
            lease.session_id.clone(),
            lease.bundle_id.clone(),
            lease.ops_left,
        );
        let until = lease.expires.map_or(u64::MAX, |(ms, _)| ms);
        if let Some(run) = &mut self.seat(&session).run
            && let Some(spent) = run.spent_in(&bundle)
        {
            spent.ops_left = left;
            spent.until_ms = spent.until_ms.min(until);
        }
        if left == 0
            && let Some(log) = &mut self.seat(&session).log
        {
            log.end = HandsEnd::LimitReached;
        }
    }

    /// A lease ran out of actions or of time. A run nobody watches is over with it, for every app, so it cannot go on to
    /// the next app with a whole budget.
    pub(super) fn note_spent(&mut self, session_id: &str) {
        let seat = self.seat(session_id);
        let Some(run) = seat.run.as_mut().filter(|r| r.unattended) else {
            return;
        };
        run.over = true;
        if let Some(log) = &mut seat.log {
            log.end = HandsEnd::LimitReached;
        }
    }

    /// The run of the session may not act any more. A run nobody watches is also over once one of its apps has no time
    /// or no action left, also an app whose lease went idle, was given back or was taken away by a stop. This reads the
    /// run's own record (`Run::spent`) and never a lease, so it holds whatever became of the lease. Asked by the gate
    /// for every job of the session, not only at a new grant.
    pub(super) fn run_is_over(&mut self, session_id: &str, now_ms: u64) -> bool {
        let run = self
            .seats
            .get(session_id)
            .and_then(|seat| seat.run.as_ref());
        let Some(run) = run else {
            return false;
        };
        if run.over || !run.unattended {
            return run.over;
        }
        // An action that is set aside can still come back unused, so the last one counts when it is settled.
        let held = |bundle: &str| {
            let here = |h: &&super::HoldRecord| h.session_id == session_id;
            let mut holds = self.holds.iter().filter(here);
            holds.any(|h| h.bundle_id.eq_ignore_ascii_case(bundle))
        };
        let used_up = |spent: &Spent| {
            spent.until_ms <= now_ms || (spent.ops_left == 0 && !held(&spent.bundle_id))
        };
        let over = run.spent.iter().any(used_up);
        if over {
            self.note_spent(session_id);
        }
        over
    }

    /// A queued action cannot be charged to the next run after its original receipt was taken.
    pub(super) fn log_id(&self, session_id: &str) -> Option<u64> {
        let seat = self.seats.get(session_id)?;
        seat.log.as_ref().map(|_| seat.log_id)
    }

    pub(super) fn note_ran(&mut self, session_id: &str, now_ms: u64) {
        if let Some(log) = &mut self.seat(session_id).log {
            log.ops = log.ops.saturating_add(1);
            log.ended_ms = now_ms;
        }
    }

    pub(super) fn note_used(&mut self, session_id: &str, now_ms: u64) {
        self.seat(session_id).used_ms = now_ms;
    }

    pub(super) fn note_lease(&mut self, session_id: &str, terms: &Terms, now_ms: u64) {
        let seat = self.seat(session_id);
        seat.used_ms = now_ms;
        // The work goes on, so how an earlier part of it ended is not how it ends.
        seat.note(terms.who.clone(), &terms.app_name, HandsEnd::Done, now_ms);
    }

    /// The clock went back, so no budget's end can be told.
    pub(super) fn forget_runs(&mut self) {
        for seat in self.seats.values_mut() {
            seat.run = None;
        }
    }
}

impl LeaseManager {
    fn locked(&self) -> std::sync::MutexGuard<'_, LeaseState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The owner or a schedule spoke to the session: a new run, with whole budgets. `fire_ms`: when a schedule fired;
    /// the run that this very fire began already goes on. Returns the log of work that ended with the run before.
    pub(crate) fn begin_run(
        &self,
        session_id: &str,
        fire_ms: Option<u64>,
        now_ms: u64,
    ) -> Option<RunLog> {
        let mut s = self.locked();
        let same_fire = |run: &Run| {
            fire_ms.is_some_and(|at| run.scheduled_since.is_some_and(|previous| previous >= at))
        };
        if s.seat(session_id).run.as_ref().is_some_and(same_fire) {
            return None;
        }
        s.end_autos(session_id);
        let goes_on = s.leases.iter().any(|l| l.session_id == session_id);
        let seat = s.seat(session_id);
        seat.run = Some(Run {
            unattended: fire_ms.is_some(),
            scheduled_since: fire_ms.map(|_| now_ms),
            over: false,
            spent: Vec::new(),
        });
        seat.tripped = false;
        seat.stale.clear();
        seat.handoffs.clear();
        if goes_on { None } else { seat.log.take() }
    }

    /// Whether nobody waits for this run's answer. `None`: no run is known.
    pub(crate) fn run_unattended(&self, session_id: &str) -> Option<bool> {
        let mut s = self.locked();
        s.seat(session_id).run.as_ref().map(|r| r.unattended)
    }

    pub(crate) fn check_run(&self, session_id: &str) -> Result<(), String> {
        let mut s = self.locked();
        match s.run_is_over(session_id, crate::queue::now_ms()) {
            true => Err(run_over()),
            false => Ok(()),
        }
    }

    /// The Mac app work of a run nobody watches ends here, for `end`. Leases and held ops go; what was read stays in the
    /// log.
    pub(crate) fn end_run(&self, session_id: &str, end: HandsEnd) -> Vec<String> {
        {
            let mut s = self.locked();
            let seat = s.seat(session_id);
            // After a restart in the middle of a run none is known. It is over all the same, until the next one begins.
            let run = seat.run.get_or_insert(Run {
                unattended: true,
                scheduled_since: None,
                over: true,
                spent: Vec::new(),
            });
            run.over = true;
            if let Some(log) = &mut seat.log {
                log.end = end;
            }
        }
        self.revoke_session(session_id)
    }

    /// The owner stopped the session. Its card leases stay, as before; what started without a card does not.
    pub(crate) fn stop_run(&self, session_id: &str) {
        let mut s = self.locked();
        s.end_autos(session_id);
        if let Some(log) = &mut s.seat(session_id).log {
            log.end = HandsEnd::Stopped;
        }
    }

    pub(crate) fn note_end(&self, session_id: &str, end: HandsEnd) {
        if let Some(log) = &mut self.locked().seat(session_id).log {
            log.end = end;
        }
    }

    /// The session did not get into `app`, or did not go on there, for `end`: nobody answered its card, or nobody is
    /// there to ask.
    pub(crate) fn note_kept_out(
        &self,
        session_id: &str,
        who: Option<String>,
        app: &str,
        end: HandsEnd,
        now_ms: u64,
    ) {
        let mut s = self.locked();
        s.seat(session_id).note(who, app, end, now_ms);
    }

    /// What runs now under the owner's Yes to one step, in apps its session holds no lease for: `(session, app)`.
    pub(crate) fn running_off_lease(&self) -> Vec<(String, String)> {
        let s = self.locked();
        let leased = |h: &super::HoldRecord| {
            s.leases.iter().any(|l| {
                l.session_id == h.session_id && l.bundle_id.eq_ignore_ascii_case(&h.bundle_id)
            })
        };
        let off = s.holds.iter().filter(|h| h.running && !leased(h));
        off.map(|h| (h.session_id.clone(), h.bundle_id.clone()))
            .collect()
    }

    /// The lease of a bot the owner lets start in the app on its own: what is left of this run's one budget. `holds`:
    /// the session may still start. It is asked under this lock, and every stop ends the leases only after it took
    /// effect, so no lease is left behind by a request that was on its way. It may not use this manager.
    pub(crate) fn grant_auto(
        &self,
        session_id: &str,
        bundle_id: &str,
        team_id: &str,
        terms: &Terms,
        now_ms: u64,
        holds: impl FnOnce() -> bool,
    ) -> Result<Auto, String> {
        let now_mono = Instant::now();
        let mut s = self.locked();
        if !holds() {
            return Err(crate::hands::step::superseded());
        }
        super::check_ready(&s)?;
        super::purge_stale(&mut s, now_mono, now_ms);
        if let Some(at) = super::live_lease(&s, session_id, bundle_id, team_id) {
            return Ok(Auto::Given(s.leases[at].view()));
        }
        if super::other_holder(&s, session_id, bundle_id).is_some() {
            return Err(super::busy());
        }
        let here = |l: &LeaseRecord| l.session_id == session_id;
        if let Some(other) = s.leases.iter().find(|l| l.auto && l.bot == terms.bot) {
            let app = &other.bundle_id;
            return Err(HandsRefusalCode::AppDenied.format(&match here(other) {
                true => format!("you still use {app}; run `nunchiro hands done {app}` first"),
                false => "this bot already uses a Mac app in another chat; stop here".into(),
            }));
        }
        let seat = s.seat(session_id);
        // The breaker holds for the whole run, not only for the lease it fired in.
        let cap = match seat.tripped {
            true => HandsProfile::Careful,
            false => HandsProfile::Smooth,
        };
        let profile = terms.profile.min(cap);
        let budget = hands_budget(profile);
        if seat.run.is_none() {
            return Ok(Auto::NoRun);
        }
        if s.run_is_over(session_id, now_ms) {
            return Err(run_over());
        }
        let Some(run) = &mut s.seat(session_id).run else {
            return Ok(Auto::NoRun);
        };
        let whole = Spent {
            bundle_id: bundle_id.to_string(),
            ops_left: budget.ops,
            until_ms: now_ms.saturating_add(budget.lease_ms.unwrap_or(u64::MAX)),
        };
        let left = match run.spent_in(bundle_id) {
            Some(spent) => {
                // The profile can be stricter now than when this budget began.
                spent.ops_left = spent.ops_left.min(whole.ops_left);
                spent.until_ms = spent.until_ms.min(whole.until_ms);
                spent.clone()
            }
            None => {
                run.spent.push(whole.clone());
                whole
            }
        };
        if left.ops_left == 0 || left.until_ms <= now_ms {
            return Ok(Auto::Spent);
        }
        let terms = Terms {
            profile,
            auto: true,
            ..terms.clone()
        };
        let mut record = s.record(session_id, bundle_id, team_id, &terms, now_mono, now_ms);
        record.ops_left = left.ops_left;
        record.expires = Some((
            left.until_ms,
            now_mono + Duration::from_millis(left.until_ms - now_ms),
        ));
        let view = record.view();
        s.leases.push(record);
        s.note_lease(session_id, &terms, now_ms);
        Ok(Auto::Given(view))
    }

    pub(crate) fn tripped(&self, session_id: &str) -> bool {
        self.locked().seat(session_id).tripped
    }

    /// An act that came back without running. Too many in a minute mean that the bot and the app no longer understand
    /// each other: the session's leases fall back to `Careful`. Returns `true` when this one tripped it.
    pub(crate) fn strike(&self, session_id: &str, reason: &str, now_ms: u64) -> bool {
        // The owner, the Mac or a full cache caused these, not the bot.
        const NO_STRIKE: [&str; 7] = [
            "snapshot_evicted",
            "screen_locked",
            "owner_in_control",
            "owner_stopped",
            "owner_active",
            "needs_owner",
            "pay",
        ];
        if NO_STRIKE.contains(&reason) {
            return false;
        }
        let now_mono = Instant::now();
        let mut s = self.locked();
        let seat = s.seat(session_id);
        let (strikes, max) = match reason {
            "ref_stale" => (&mut seat.stale, STALE_MAX),
            _ => (&mut seat.handoffs, HANDOFF_MAX),
        };
        strikes.retain(|at| now_ms.saturating_sub(*at) < STRIKE_MS);
        strikes.push(now_ms);
        if strikes.len() < max || seat.tripped {
            return false;
        }
        seat.tripped = true;
        s.clamp(
            |l| l.session_id == session_id,
            HandsProfile::Careful,
            now_mono,
            now_ms,
        );
        true
    }

    /// The owner said Yes to a lease: they are there, so a run that had to end goes on, and the breaker closes.
    pub(crate) fn owner_yes(&self, session_id: &str) {
        let mut s = self.locked();
        let seat = s.seat(session_id);
        if let Some(run) = &mut seat.run {
            run.over = false;
            run.unattended = false;
        }
        seat.tripped = false;
        seat.stale.clear();
        seat.handoffs.clear();
    }

    /// The owner set a stricter profile for an app that is in use: the leases there shrink to it now.
    pub(crate) fn clamp_bundle(&self, bundle_id: &str, profile: HandsProfile, now_ms: u64) {
        let bundle = bundle_id.trim();
        self.locked().clamp(
            |l| l.bundle_id.eq_ignore_ascii_case(bundle),
            profile,
            Instant::now(),
            now_ms,
        );
    }

    /// Ends what the bot holds in `bundle_id`; with `autos`, only what it started without a card.
    pub(crate) fn end_bot(&self, bot: &str, bundle_id: &str, autos: bool) -> Vec<(String, String)> {
        let ids: Vec<String> = {
            let s = self.locked();
            let hit = |l: &&LeaseRecord| {
                l.bot.as_deref() == Some(bot)
                    && (l.auto || !autos)
                    && l.bundle_id.eq_ignore_ascii_case(bundle_id.trim())
            };
            s.leases
                .iter()
                .filter(hit)
                .map(|l| l.lease_id.clone())
                .collect()
        };
        ids.iter().flat_map(|id| self.revoke(Some(id))).collect()
    }

    /// Runs on the core's tick. Ends the leases without a card of sessions whose turn is over, and hands out the logs
    /// of work that ended. `working`: the session is in a turn now.
    pub(crate) fn settle_runs(
        &self,
        now_ms: u64,
        working: impl Fn(&str) -> bool,
    ) -> Vec<(String, RunLog)> {
        let now_mono = Instant::now();
        let mut s = self.locked();
        super::purge_stale(&mut s, now_mono, now_ms);
        let quiet: Vec<String> = s
            .seats
            .iter()
            .filter(|(id, seat)| {
                now_ms.saturating_sub(seat.used_ms) >= TURN_OVER_MS && !working(id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        // The core's tick looks at the time of every run too, not only a start.
        let ids: Vec<String> = s.seats.keys().cloned().collect();
        for id in ids {
            s.run_is_over(&id, now_ms);
        }
        let mut logs = Vec::new();
        for id in quiet {
            s.end_autos(&id);
            let busy = s.leases.iter().any(|l| l.session_id == id)
                || s.holds.iter().any(|h| h.session_id == id);
            if !busy && let Some(log) = s.seat(&id).log.take() {
                logs.push((id, log));
            }
        }
        logs
    }

    /// The log of a run that was cut short, or of a seat that closed.
    pub(crate) fn take_log(&self, session_id: &str) -> Option<RunLog> {
        self.locked().seat(session_id).log.take()
    }

    pub(crate) fn forget_seat(&self, session_id: &str) {
        self.locked().seats.remove(session_id);
    }

    #[cfg(test)]
    pub(crate) fn expire_budget_at(&self, session_id: &str, bundle: &str, now_ms: u64) {
        let mut s = self.locked();
        let run = s.seat(session_id).run.as_mut().unwrap();
        run.spent_in(bundle).unwrap().until_ms = now_ms;
    }
}

impl LeaseState {
    fn clamp(
        &mut self,
        hit: impl Fn(&LeaseRecord) -> bool,
        profile: HandsProfile,
        now_mono: Instant,
        now_ms: u64,
    ) {
        let budget = hands_budget(profile);
        for at in 0..self.leases.len() {
            let lease = &mut self.leases[at];
            if !hit(lease) || lease.profile <= profile {
                continue;
            }
            // What is set aside now can come back, so it counts as used until then.
            let aside = self.holds.iter().filter(|h| h.lease_id == lease.lease_id);
            let free = budget.ops.saturating_sub(aside.count() as u32);
            lease.profile = profile;
            lease.ops_left = lease.ops_left.min(free);
            lease.ops_total = lease.ops_total.min(budget.ops);
            lease.idle_ms = budget.idle_ms;
            if let Some(ms) = budget.lease_ms {
                let end = (
                    now_ms.saturating_add(ms),
                    now_mono + Duration::from_millis(ms),
                );
                lease.expires = Some(match lease.expires {
                    Some(had) if had.0 <= end.0 => had,
                    _ => end,
                });
            }
            self.note_auto_ops(at);
        }
    }

    pub(super) fn clock_went_back(&self, now_ms: u64) -> bool {
        now_ms.saturating_add(WALL_JITTER_MS) < self.last_wall_ms
    }
}
