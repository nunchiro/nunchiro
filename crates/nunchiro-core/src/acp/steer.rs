//! ACP turn cancellation and mid-turn steer state (UX-MID-01 Part C / §4.1).
use super::{Acp, Ask, NOT_ALLOWED, refusal};
use crate::queue::Queue;
use serde_json::Value;
use std::time::{Duration, Instant};

/// A stop asked for so that a waiting message can go in. In memory; ends with the prompt it names.
pub(super) struct Steer {
    pub(super) send: String,
    pub(super) prompt: u64,
    pub(super) at: Instant,
    pub(super) slow_told: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopPhase {
    Stopping,
    Slow,
}

/// Display only. No delivery decision reads it.
const STEER_SLOW: Duration = Duration::from_secs(10);

fn steer_slow() -> Duration {
    std::env::var("NUNCHIRO_STEER_SLOW_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
        .map_or(STEER_SLOW, |ms| Duration::from_millis(ms.max(50)))
}

impl Acp {
    pub fn prompting(&self) -> bool {
        self.prompting
    }

    /// Whether the agent took its last prompt: by its first work after it, else by the end of the turn.
    pub(crate) fn took(&self) -> Option<bool> {
        let sign = |d: &Value| match d["state"].as_str() {
            Some(end) => Some(end == "completed" && d["refused"] != true),
            None => (d["notice"] != true).then_some(true),
        };
        let chat = self.feed.events.iter().rev().map(|(e, _)| &e.data);
        let first = (chat.take_while(|d| d["role"] != "user").filter_map(sign)).last();
        let writes = (self.chunk.as_ref()).is_some_and(|(who, ..)| *who != "user"); // it may repeat the prompt
        first.or_else(|| (writes || !self.asks.is_empty()).then_some(true))
    }

    /// Ok(true): one `session/cancel` was written. Ok(false): a stop for this prompt is already on its way.
    pub fn steer(&mut self, queue: &mut Queue, send: &str) -> Result<bool, String> {
        let _ = self.session.as_ref().ok_or("agent is starting")?;
        if !self.prompting || self.prompt_id == 0 {
            return Err("agent is not in a turn".into());
        }
        if let Some(st) = self.steer.as_mut()
            && st.prompt == self.prompt_id
        {
            if st.send.is_empty() {
                st.send = send.to_string();
            }
            return Ok(false);
        }
        self.cancel(queue)?;
        self.steer = Some(Steer {
            send: send.to_string(),
            prompt: self.prompt_id,
            at: Instant::now(),
            slow_told: false,
        });
        Ok(true)
    }

    pub fn steer_phase(&self) -> Option<(&str, StopPhase)> {
        let st = self.steer.as_ref()?;
        if st.send.is_empty() {
            return None;
        }
        let phase = if st.slow_told || st.at.elapsed() >= steer_slow() {
            StopPhase::Slow
        } else {
            StopPhase::Stopping
        };
        Some((&st.send, phase))
    }

    /// Stop phase for an active steer, even if the first row was dropped while another steer row waits behind it.
    pub fn steer_stop_phase(&self) -> Option<StopPhase> {
        let st = self.steer.as_ref()?;
        Some(if st.slow_told || st.at.elapsed() >= steer_slow() {
            StopPhase::Slow
        } else {
            StopPhase::Stopping
        })
    }

    /// The row was taken back. The turn still stops; from here it is an ordinary Stop.
    pub fn steer_drop(&mut self, send: &str) {
        if let Some(st) = self.steer.as_mut()
            && st.send == send
        {
            st.send.clear();
        }
    }

    /// Reports one revision bump when an active steer crosses `STEER_SLOW`.
    pub(super) fn tick_steer_slow(&mut self) {
        if let Some(st) = self.steer.as_mut()
            && !st.slow_told
            && st.at.elapsed() >= steer_slow()
        {
            st.slow_told = true;
            self.steer_dirty = true;
        }
    }

    pub fn take_steer_dirty(&mut self) -> bool {
        std::mem::take(&mut self.steer_dirty)
    }

    #[cfg(test)]
    pub(crate) fn backdate_steer(&mut self, ago: Duration) {
        if let Some(st) = self.steer.as_mut()
            && let Some(earlier) = Instant::now().checked_sub(ago)
        {
            st.at = earlier;
        }
    }

    /// Cancels the turn: every open permission answers `cancelled` (an elicitation `cancel`), then `session/cancel`.
    /// While a steer is active, requests the agent makes after this are refused until `TurnEnd` (otherwise they reach
    /// the queue like any other).
    pub fn cancel(&mut self, queue: &mut Queue) -> Result<(), String> {
        let session = self.session.clone().ok_or("agent is starting")?;
        for (item, ask) in std::mem::take(&mut self.asks) {
            // Removed durably before answering: a crash can lose an answer, never replay one.
            queue.remove(&item)?;
            self.refuse(&ask)?;
        }
        self.client.cancel(&session)
    }

    /// What an unanswerable, cancelled or denied request gets: `refusal`, or (ticket 1149) an error for a terminal.
    pub(super) fn refuse(&self, ask: &Ask) -> Result<(), String> {
        match ask.terminal {
            Some(_) => self.client.refuse(&ask.rpc, NOT_ALLOWED),
            None => self
                .client
                .respond(&ask.rpc, refusal(ask.options.is_some())),
        }
    }
}
