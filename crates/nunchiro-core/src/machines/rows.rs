//! What a machine link says after its hello. `Sent` is the relay's record, `Held` the receiver's, for one connection.
use super::{clean, policy::LinkView};
use crate::api::{Reply, Session};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// The receiver's line after its machine id. An older relay does not read it.
pub const ASK: &str = "rows 1";
/// Terminal output moves a clock at nearly every check.
const CLOCKS_EVERY: Duration = Duration::from_secs(10);

#[derive(Serialize, Deserialize)]
pub(super) struct Line {
    #[serde(flatten)]
    pub what: What,
    /// Rises by 1; an older relay sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// Another line of the same check follows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum What {
    Hello {
        protocol: u32,
        version: String,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    Peer {
        machine_id: String,
        link: Option<LinkView>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree: Option<Vec<super::projects::TreeProject>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decisions: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roads: Option<serde_json::Value>,
    },
    Sessions {
        sessions: Vec<Session>,
        /// The relay's `core_in_ssh_login`; absent from a relay that does not say.
        #[serde(default)]
        ssh_login: bool,
    },
    Row {
        /// `send_log` did not change and is left out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_log: bool,
        row: Box<Session>,
    },
    Gone {
        id: String,
    },
    /// Empty as a sign of life.
    Clocks {
        at: BTreeMap<String, u64>,
    },
}

#[derive(Default)]
pub struct Sent {
    seq: u64,
    ssh_login: bool,
    rows: Vec<SentRow>,
    clocks_due: Option<Instant>,
}
struct SentRow {
    id: String,
    /// The JSON without log and clock.
    body: String,
    log: String,
    clock: u64,
}
impl SentRow {
    fn of(s: &mut Session) -> serde_json::Result<Self> {
        let clock = std::mem::take(&mut s.attention.last_activity);
        let log = std::mem::take(&mut s.send_log);
        let row = Self {
            id: s.id.clone(),
            body: serde_json::to_string(s)?,
            log: serde_json::to_string(&log)?,
            clock,
        };
        (s.attention.last_activity, s.send_log) = (clock, log);
        Ok(row)
    }
    fn same(&self, other: &Self) -> bool {
        self.body == other.body && self.log == other.log
    }
}
impl Sent {
    /// The record is to be kept only once the lines are written.
    pub fn lines(
        &self,
        mut sessions: Vec<Session>,
        ssh_login: bool,
        by_row: bool,
        now: Instant,
    ) -> serde_json::Result<Option<(String, Self)>> {
        let rows: serde_json::Result<Vec<_>> = sessions.iter_mut().map(SentRow::of).collect();
        let mut rows = rows?;
        let due = self.clocks_due.is_none_or(|at| now >= at);
        let full = self.seq == 0
            || ssh_login != self.ssh_login
            || !self.keeps_order(&rows)
            || !by_row && self.differs(&rows, due);
        let said = match (full, by_row) {
            (true, _) => vec![What::Sessions {
                sessions,
                ssh_login,
            }],
            (false, true) => self.changes(sessions, &mut rows, due),
            (false, false) => vec![],
        };
        let (mut seq, last) = (self.seq, self.seq + said.len() as u64);
        if seq == last {
            return Ok(None);
        }
        let mut text = String::new();
        for what in said {
            seq += 1;
            let line = Line {
                what,
                seq: Some(seq),
                more: seq < last,
            };
            text += &serde_json::to_string(&line)?;
            text.push('\n');
        }
        let clocks_due = match full || due {
            true => Some(now + CLOCKS_EVERY),
            false => self.clocks_due,
        };
        Ok(Some((
            text,
            Self {
                seq,
                ssh_login,
                rows,
                clocks_due,
            },
        )))
    }
    /// The tabs read the order, and single rows can only put new ones at the end.
    fn keeps_order(&self, rows: &[SentRow]) -> bool {
        let now: BTreeSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        let old = self.rows.iter().map(|r| r.id.as_str());
        let kept: Vec<&str> = old.filter(|id| now.contains(id)).collect();
        let first = rows.iter().map(|r| r.id.as_str()).take(kept.len());
        first.eq(kept.iter().copied())
    }
    fn differs(&self, rows: &[SentRow], due: bool) -> bool {
        self.rows.len() != rows.len()
            || (self.rows.iter().zip(rows))
                .any(|(old, new)| !old.same(new) || due && old.clock != new.clock)
    }
    fn changes(&self, sessions: Vec<Session>, rows: &mut [SentRow], due: bool) -> Vec<What> {
        let now: BTreeSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        let gone = self.rows.iter().filter(|r| !now.contains(r.id.as_str()));
        let mut said: Vec<What> = gone.map(|r| What::Gone { id: r.id.clone() }).collect();
        let sent: BTreeMap<&str, &SentRow> = self.rows.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut at = BTreeMap::new();
        for (mut row, new) in sessions.into_iter().zip(rows) {
            let old = sent.get(new.id.as_str());
            match old.filter(|old| old.same(new)) {
                Some(old) if due && old.clock != new.clock => {
                    at.insert(row.id, new.clock);
                }
                Some(old) => new.clock = old.clock, // not sent yet
                None => {
                    let keep_log = old.is_some_and(|old| old.log == new.log);
                    if keep_log {
                        row.send_log = Default::default();
                    }
                    said.push(What::Row {
                        keep_log,
                        row: Box::new(row),
                    });
                }
            }
        }
        if due {
            said.push(What::Clocks { at });
        }
        said
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Check {
    Open,
    /// May be older than an answer given here.
    Clocks,
    Rows,
}
/// The rows as received: a card answered here stays in them, so a later push can show it again.
#[derive(Default)]
pub(super) struct Held {
    /// 0 also with a relay that sends no numbers.
    pub seq: u64,
    pub listed: bool,
    /// It did more than bring its first list.
    pub steady: bool,
    pub rows: Vec<Session>,
    pub ssh_login: bool,
    /// The open check holds more than clocks.
    pub changed: bool,
}
impl Held {
    /// An error is a gap: only a new connection repairs it.
    pub fn apply(&mut self, alias: &str, line: Line) -> Result<Check, String> {
        let list = matches!(line.what, What::Sessions { .. });
        if line.seq.is_some() || self.seq > 0 || !list {
            if line.seq != Some(self.seq + 1) || self.seq == 0 && !list {
                return Err(self.gap());
            }
            self.seq += 1;
        }
        self.changed |= !matches!(line.what, What::Clocks { .. });
        match line.what {
            What::Sessions {
                sessions,
                ssh_login,
            } => {
                (self.rows, self.ssh_login) = (clean(alias, sessions), ssh_login);
                self.listed = true;
                self.steady |= self.seq == 0;
            }
            What::Row { keep_log, row } => self.put(alias, keep_log, *row)?,
            What::Gone { id } => self.rows.retain(|r| r.id != id),
            What::Clocks { at } => {
                for row in &mut self.rows {
                    if let Some(at) = at.get(&row.id) {
                        row.attention.last_activity = *at;
                    }
                }
                self.steady = true;
            }
            What::Hello { .. } | What::Peer { .. } => {}
        }
        if line.more {
            return Ok(Check::Open);
        }
        Ok(match std::mem::take(&mut self.changed) {
            true => Check::Rows,
            false => Check::Clocks,
        })
    }
    fn gap(&self) -> String {
        format!(
            "a change of its sessions was lost or cannot be read (after number {})",
            self.seq
        )
    }
    fn put(&mut self, alias: &str, keep_log: bool, row: Session) -> Result<(), String> {
        // `clean` refused it in the full list too: no gap.
        let Some(mut row) = clean(alias, vec![row]).pop() else {
            return Ok(());
        };
        match self.rows.iter_mut().find(|r| r.id == row.id) {
            Some(held) => {
                if keep_log {
                    row.send_log = std::mem::take(&mut held.send_log);
                }
                *held = row;
            }
            None if keep_log => return Err(self.gap()),
            None => self.rows.push(row),
        }
        Ok(())
    }
}
pub(super) fn label(reply: &mut Reply, alias: &str) {
    match reply {
        Reply::Snapshot { sessions, .. } => {
            for s in sessions {
                s.machine = Some(alias.into());
            }
        }
        Reply::Started { session, .. } | Reply::Agent { session } => {
            session.machine = Some(alias.into())
        }
        _ => {}
    }
}
#[cfg(test)]
#[path = "rows_tests.rs"]
mod rows_tests;
