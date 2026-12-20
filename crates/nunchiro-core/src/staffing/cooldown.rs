//! Per-core quota windows. An older report cannot shorten a newer hold.
use super::Cooldown;
use nunchiro_vocab::PoolId;
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub(crate) struct Cooldowns(BTreeMap<PoolId, u64>);
impl Cooldowns {
    pub(crate) fn block(&mut self, pool: PoolId, until: u64) {
        let deadline = self.0.entry(pool).or_default();
        *deadline = (*deadline).max(until);
    }
    pub(crate) fn active(&self, now: u64) -> Vec<Cooldown> {
        self.0
            .iter()
            .filter(|(_, until)| **until > now)
            .map(|(pool, &until_ms)| Cooldown {
                pool: pool.clone(),
                until_ms,
                family: None,
            })
            .collect()
    }
}

/// A provider error without a reset timestamp buys one minute before another attempt.
/// Only a status line counts. A bare number in a prompt is not a rate-limit report.
pub(crate) fn retry_at_ms(text: &str, reset: Option<u64>, now: u64) -> Option<u64> {
    reset.filter(|at| *at > now).or_else(|| {
        text.lines()
            .rev()
            .take(12)
            .any(|line| {
                let line = line.trim_start_matches([' ', '⎿', '⏺', '•', '✻']);
                [
                    "API Error: 429",
                    "HTTP 429",
                    "429 Too Many Requests",
                    "Error: 429",
                ]
                .iter()
                .any(|prefix| {
                    line.strip_prefix(prefix)
                        .is_some_and(|tail| !tail.starts_with(|ch: char| ch.is_ascii_digit()))
                })
            })
            .then(|| now.saturating_add(60_000))
    })
}
