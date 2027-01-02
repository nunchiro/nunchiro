//! A display hint for snapshots and linked windows. Never used to grant a role.
use crate::api::{ProjectLead, Session, SessionState};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

type Stamp = Option<(u64, i64, i64)>;

#[derive(Default)]
struct LeadRows {
    home: PathBuf,
    stamp: [Stamp; 3],
    named: BTreeMap<String, ProjectLead>,
    places: BTreeSet<PathBuf>,
    bots: BTreeMap<PathBuf, String>,
}

// A window or a relay can read many snapshots between edits. Retain just the last projection on
// this reader, keyed by home and the files the ledger and roster replace on save.
thread_local! {
    static ROWS: RefCell<LeadRows> = RefCell::default();
}

pub(super) fn mark(home: &Path, rows: &mut [Session]) {
    let [bots, team] = ["team/bots.json", "team/team.json"].map(|file| {
        std::fs::symlink_metadata(home.join(file))
            .ok()
            .map(|m| (m.ino(), m.mtime(), m.mtime_nsec()))
    });
    let stamp = [crate::ledger::Ledger::stamp(home), bots, team];
    ROWS.with_borrow_mut(|cache| {
        if cache.home != home || cache.stamp != stamp {
            *cache = LeadRows::read(home, stamp).unwrap_or_default();
        }
        for row in rows {
            row.project_lead = cache.role(row);
        }
    });
}

impl LeadRows {
    fn read(home: &Path, stamp: [Stamp; 3]) -> Result<Self, String> {
        let mut rows = Self {
            home: home.to_owned(),
            stamp,
            ..Self::default()
        };
        for (project, place) in crate::ledger::Ledger::open(home).places()? {
            if let Some(history) = place.handed {
                for id in history.from {
                    rows.named.insert(id, ProjectLead::Former);
                }
            }
            if let Some(id) = place.coordinator {
                rows.named.insert(id, ProjectLead::Current);
                rows.places.insert(project);
            }
        }
        for bot in crate::team::Team::open(home).list().unwrap_or_default() {
            if bot.lead
                && let Some(project) = bot.project
            {
                rows.bots.insert(project, bot.id);
            }
        }
        Ok(rows)
    }

    fn role(&self, row: &Session) -> Option<ProjectLead> {
        if row.machine.is_some() || row.side_chat || row.state == SessionState::Closed {
            return None;
        }
        if let Some(bot) = &row.teammate
            && self.bots.get(&row.project) == Some(bot)
        {
            return Some(if self.places.contains(&row.project) {
                ProjectLead::Former
            } else {
                ProjectLead::Current
            });
        }
        self.named.get(&row.id).copied()
    }
}
