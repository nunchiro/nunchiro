//! The identity of a refusal by time, the startup step (U4's `pause_for_unknown` for runs whose end is unknown after a
//! restart), and the words of `task profile` and `task policy list`.
use super::*;
use crate::ledger::Who;
use std::path::{Path, PathBuf};

/// The `Who` that asks the owner after a refusal at `place` (K3): the place coordinator's authority (it decides) and no more: it is a
/// session to every check, so the owner's rules refuse it, and it is no seat of any task, so it never records a
/// verdict. Its name is the identity `policy:<place>`.
pub(crate) fn who(place: &Path, lead: Option<String>) -> Who {
    let id = identity(place);
    Who {
        conversation: None,
        place: Some(place.to_path_buf()),
        lead,
        decides: true,
        session: Some(id.clone()),
        name: id,
    }
}

/// The core's startup step, once per core (U4), run by `Sessions::open` before the registry is shared: before any
/// event is observed and before any schedule follows a run (`observe_events` would mark a lost run `failed` first, and
/// a failed run never enters the pause). Each repeating schedule whose last run's session `unknown` names (the core
/// cannot see how it ended) enters its system pause (K8). True when any entered.
pub(crate) fn startup(
    schedules: &mut crate::schedule::Schedules,
    unknown: &dyn Fn(&str) -> bool,
) -> bool {
    let paused = match schedules.pause_unknown_runs(unknown, crate::queue::now_ms()) {
        Ok(ids) => {
            for id in &ids {
                eprintln!("policy: schedule {id} paused: its last run's end is unknown");
            }
            !ids.is_empty()
        }
        Err(e) => {
            eprintln!("policy: pause_for_unknown not checked: {e}");
            false
        }
    };
    schedules.mark_unproved_on_start() || paused
}

/// U4: an end of `state` the core observed itself, from a state it had seen before (an exit, a failure, a turn end
/// it recorded), is a verified terminal receipt for a run paused as unknown. A first state (`before` is `None`: a row
/// read at start reads `exited` when its process could not be found) and `lost` are not.
pub(crate) fn observed_end(before: Option<&str>, state: &str) -> bool {
    before.is_some() && matches!(state, "exited" | "failed" | "waiting")
}

/// `place` without its old mode: the word and the rows.
pub fn without_mode(place: &Place) -> Place {
    Place {
        profile: None,
        policy: vec![],
        ..place.clone()
    }
}

/// Which limits in force only the old mode holds: the refusal by time, the core's proof. `watch`: the pass that refuses
/// runs (`orch.kernel`).
fn held_by_mode(place: &Place, watch: bool) -> (bool, bool) {
    let own = without_mode(place);
    let time = watch && deny_after_ms(place).is_some() && deny_after_ms(&own).is_none();
    (time, core_proof(place) && !core_proof(&own))
}

/// The answer of `task profile interactive` at a place that was `was`: only what ends.
pub fn cleared(was: &Place, watch: bool) -> String {
    let (time, proof) = held_by_mode(was, watch);
    let mut out = vec!["Cleared."];
    if proof {
        out.push(
            "This project no longer asks for the core's proof at each close; a single change can still need it.",
        );
    }
    if time {
        out.push("Requests that nobody answers now wait without a time limit.");
    }
    if out.len() == 1 {
        out.push("No limit ends.");
    }
    out.join(" ")
}

/// `task policy list`: the two limits in force at each place, and the old mode where one comes from it.
pub fn listing(places: &[(PathBuf, Place)], watch: bool) -> String {
    if places.is_empty() {
        return "No project has stored rules: nothing is refused by time.".into();
    }
    let one = |(path, p): &(PathBuf, Place)| {
        format!("{}: {}", path.display(), limits(p, watch).join("\n  "))
    };
    places.iter().map(one).collect::<Vec<_>>().join("\n")
}

fn limits(place: &Place, watch: bool) -> Vec<String> {
    let refusal: String = match deny_after_ms(place) {
        _ if !place.auto => "nothing is refused by time: auto-advance is off".into(),
        _ if !watch => "nothing is refused by time: the watch is off (orch.kernel)".into(),
        Some(ms) => format!(
            "a waiting permission or outward request is refused after {} min, never allowed",
            ms / 60_000
        ),
        None => "nothing is refused by time".into(),
    };
    let proof = if core_proof(place) {
        "an agent's close needs the core's receipt (proof core)"
    } else {
        "the project asks for no core receipt at each close; a single change can still need one"
    };
    let mut out = vec![refusal, proof.into()];
    let source = match held_by_mode(place, watch) {
        (true, true) => "both come",
        (true, false) => "the refusal time comes",
        (false, true) => "the proof rule comes",
        (false, false) => return out,
    };
    out.push(format!(
        "{source} from the old mode unattended; \"nunchiro task profile interactive\" clears it"
    ));
    out
}
