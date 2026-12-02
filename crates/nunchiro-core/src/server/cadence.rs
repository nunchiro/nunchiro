//! When a core loop runs at its fast cadence: a request holds it for `ACTIVE`; agent output holds it only for
//! `PASSIVE` while the registry has nothing in flight, so seats at rest that redraw a footer do not pin the core.
use super::{ACTIVE, PASSIVE};
use std::time::{Duration, Instant};

/// One loop's fast cadence. `output_until` never moves the end back, so output cannot cut a request's hold short.
pub(crate) struct FastWindow {
    until: Instant,
    seq: u64,
    output_at: Instant,
    in_flight: bool,
}
impl FastWindow {
    /// A new loop starts fast; `seq` is `pty::output_seq` now.
    pub(crate) fn new(now: Instant, seq: u64) -> Self {
        Self {
            until: now + ACTIVE,
            seq,
            output_at: now,
            in_flight: false,
        }
    }
    pub(crate) fn until(&self) -> Instant {
        self.until
    }
    pub(crate) fn hold(&mut self, now: Instant, d: Duration) {
        self.until = self.until.max(now + d);
    }
    /// Takes `pty::output_seq`; whether agent output came since the last call.
    pub(crate) fn output(&mut self, now: Instant, seq: u64) -> bool {
        if seq == self.seq {
            return false;
        }
        (self.seq, self.output_at) = (seq, now);
        self.hold(now, if self.in_flight { ACTIVE } else { PASSIVE });
        true
    }
    /// The registry's answer (`Sessions::in_flight`). It is read after the output that may have started the work, so a
    /// yes also stretches that output's hold to the full `ACTIVE`.
    pub(crate) fn in_flight(&mut self, yes: bool) {
        self.in_flight = yes;
        if yes {
            self.hold(self.output_at, ACTIVE);
        }
    }
}
