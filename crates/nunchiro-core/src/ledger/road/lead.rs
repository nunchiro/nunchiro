//! A Lead may arrange cards, but cannot repair a plan or read task details through it.
use super::{GATE, Plan, Road, road_project};
use crate::api::{Reply, Response};
use crate::ledger::Ledger;
use serde_json::json;
use std::path::{Path, PathBuf};

pub(in crate::ledger) fn lead(
    home: &Path,
    named: &Path,
    words: &[&str],
    current_place: impl FnOnce() -> Option<PathBuf>,
) -> Response {
    const DENIED: &str = "only the local Lead of this project can arrange its road";
    const UNAVAILABLE: &str = "road unavailable, ask the user to open the plan";
    let team = crate::team::Team::open(home);
    let ledger = Ledger::open(home);
    // The registry is still locked. Resolve the current seat after waiting for any handoff.
    let _gate = GATE.lock().map_err(|_| UNAVAILABLE)?;
    let access = || -> Response {
        let place = current_place().ok_or(DENIED)?;
        // A failed ledger read must not look like a project without a named coordinator.
        ledger.try_place(&place).map_err(|_| DENIED)?;
        // Match the stored root or worktree without probing a caller-supplied path.
        if road_project(home, named).map_err(|_| DENIED)? != place {
            return Err(DENIED.into());
        }
        let plan = Plan::of(home, &place).map_err(|_| UNAVAILABLE)?;
        let (old, mut road) = plan.load().map_err(|_| UNAVAILABLE)?.ok_or(UNAVAILABLE)?;
        match words {
            ["show"] => {}
            ["move", id, name, dest @ ..] => {
                road.move_card(id, name, dest, true)?;
                plan.save(Some(&old), &road).map_err(|_| UNAVAILABLE)?;
            }
            _ => return Err("a Lead can only show the road or move a card".into()),
        }
        Ok(Reply::Text {
            text: summary(&road),
        })
    };
    team.hold_still(|| ledger.hold_still(access))??
}

fn summary(road: &Road) -> String {
    let mut stages = Vec::new();
    for stage in &road.stages {
        let cards: Vec<_> = stage
            .cards
            .iter()
            .map(|c| json!({"id":c.id,"by":c.by}))
            .collect();
        stages.push(json!({"name":stage.name,"cards":cards}));
    }
    json!({"stages":stages}).to_string()
}
