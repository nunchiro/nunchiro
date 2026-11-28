//! The user's rules for a place as a file in the project (`.nunchiro/playbook.toml`): Settings > Team > How this place
//! works writes it, and "Open as file" opens it. The ledger stays the rules in force. The invariant: an edit made to the
//! file outside Settings (an agent's, or the user's own in an editor) takes no effect until the user says yes on a
//! Decisions card; until then the old rules hold, and a no writes the file back from them.
use crate::ledger::Place;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_MAX: u64 = 64 * 1024;

pub(crate) fn path(project: &Path) -> PathBuf {
    project.join(".nunchiro").join("playbook.toml")
}

/// The file's rules: every one a user may write, all optional (a missing one keeps its value).
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    #[serde(skip_serializing_if = "Option::is_none")]
    into_main_ask: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_work_ask: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    way_of_working: Option<String>,
    /// Absent: the project's test command; "": none.
    #[serde(skip_serializing_if = "Option::is_none")]
    judge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_review_paths: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    before_unattended_run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    small_fixes: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_advance: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seats: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    live_seats: Option<u32>,
    /// 0: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    coordinator_turn_budget: Option<u32>,
}

fn rules_of(p: &Place) -> Rules {
    Rules {
        into_main_ask: Some(p.ask_main),
        task_work_ask: Some(p.ask_merge),
        way_of_working: Some(p.way.clone()),
        judge: p.judge.clone(),
        required_review_paths: Some(p.review_paths.clone()),
        before_unattended_run: Some(p.unattended.clone()),
        small_fixes: Some(p.small_fixes),
        auto_advance: Some(p.auto),
        seats: Some(p.seats.clone()),
        live_seats: Some(p.cap),
        coordinator_turn_budget: Some(p.turn_budget),
    }
}

/// The file's text for these rules.
pub(crate) fn render(p: &Place) -> String {
    format!(
        "# How this place works (Settings > Team > How this place works). Only you change these rules.\n\
         # An edit made here outside Settings comes to Decisions first; until you say yes the old rules hold.\n\
         # judge: absent is the project's test command, \"\" is none. coordinator_turn_budget: 0 is none.\n\n{}",
        toml::to_string(&rules_of(p)).unwrap_or_default()
    )
}

/// `current` with the file's rules applied, each one checked as Settings checks it.
fn apply(current: &Place, text: &str) -> Result<Place, String> {
    let r: Rules = toml::from_str(text)
        .map_err(|e| format!("playbook.toml does not read: {}", e.message()))?;
    let mut p = current.clone();
    let mut set = |op: &str, text: String| crate::ledger::rule(&mut p, op, &text, None);
    let word = |b: bool| if b { "on" } else { "off" }.to_string();
    if let Some(v) = r.into_main_ask {
        set("main-ask", word(v))?;
    }
    if let Some(v) = r.small_fixes {
        set("small-fixes", word(v))?;
    }
    if let Some(v) = r.judge {
        set("judge", v)?;
    }
    if let Some(v) = r.required_review_paths {
        set("review-paths", v.join("\n"))?;
    }
    if let Some(v) = r.before_unattended_run {
        set("unattended", v)?;
    }
    if let Some(v) = r.coordinator_turn_budget {
        set(
            "turn-budget",
            if v == 0 { "none".into() } else { v.to_string() },
        )?;
    }
    if let Some(v) = r.task_work_ask {
        p.ask_merge = v;
    }
    if let Some(v) = r.auto_advance {
        p.auto = v;
    }
    if let Some(v) = r.way_of_working {
        if !["solo", "team", "strict"].contains(&v.as_str()) {
            return Err("way_of_working is solo, team or strict".into());
        }
        p.way = v;
    }
    if let Some(v) = r.seats {
        if !["ask", "edits"].contains(&v.as_str()) {
            return Err("seats is ask or edits".into());
        }
        p.seats = v;
    }
    if let Some(v) = r.live_seats {
        if !crate::ledger::CAPS.contains(&v) {
            return Err("live_seats is 2, 4, 6 or 8".into());
        }
        p.cap = v;
    }
    Ok(p)
}

/// Writes the file from the rules in force (after the user changed one in Settings, or said no to an edit). The
/// folder is made when missing; the file is replaced, never written through a link.
pub(crate) fn written(project: &Path, p: &Place) {
    let file = path(project);
    let done = std::fs::create_dir_all(file.parent().unwrap_or(project))
        .map_err(|e| e.to_string())
        .and_then(|_| crate::store::atomic_write(&file, render(p).as_bytes()));
    if let Err(e) = done {
        eprintln!("playbook.toml not written in {}: {e}", project.display());
    }
}

/// What the file asks that the rules in force do not have: `None` when it is absent or says the same. `Some(Ok)`: the
/// rules it would set; `Some(Err)`: it does not read as rules.
pub(crate) fn edited(project: &Path, current: &Place) -> Option<Result<Place, String>> {
    let text = read_text(project)?;
    match apply(current, &text) {
        Ok(p) if p == *current => None,
        got => Some(got),
    }
}

/// The card's line: each rule the file changes, as `name: was → now`.
pub(crate) fn changes(current: &Place, next: &Place) -> String {
    let was = toml::Table::try_from(rules_of(current)).unwrap_or_default();
    let now = toml::Table::try_from(rules_of(next)).unwrap_or_default();
    let mut out: Vec<String> = now
        .iter()
        .filter(|(k, v)| was.get(*k) != Some(*v))
        .map(|(k, v)| match was.get(k) {
            Some(w) => format!("{k}: {w} → {v}"),
            None => format!("{k}: {v}"),
        })
        .collect();
    if current.judge.is_some() && next.judge.is_none() {
        out.push("judge: the project's test command".into());
    }
    out.join(", ")
}

/// The rules a card's yes sets: the file's text as the card read it, applied to the rules in force now.
pub(crate) fn approved(current: &Place, text: &str) -> Result<Place, String> {
    apply(current, text)
}

/// The text a card carries: the file as read, so the yes sets what the user saw.
pub(crate) fn read_text(project: &Path) -> Option<String> {
    let file = crate::store::open_regular(&path(project)).ok()?;
    crate::store::read_capped(file, FILE_MAX)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "nunchiro-playbook-{name}-{}",
            crate::store::new_id().unwrap()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn the_file_settings_write_reads_back_as_the_same_rules() {
        let p = project("same");
        let rules = Place {
            ask_main: false,
            judge: Some("make check".into()),
            review_paths: vec!["crates/core/src/ledger".into()],
            turn_budget: 0,
            ..Place::default()
        };
        assert!(edited(&p, &rules).is_none(), "no file: nothing to ask");
        written(&p, &rules);
        assert!(edited(&p, &rules).is_none(), "{}", read_text(&p).unwrap());
        let _ = std::fs::remove_dir_all(p);
    }

    /// The invariant: an edit outside Settings changes nothing by itself; it is a proposal the user answers.
    #[test]
    fn an_edit_outside_settings_is_only_a_proposal() {
        let p = project("edit");
        let rules = Place::default();
        written(&p, &rules);
        let text = read_text(&p)
            .unwrap()
            .replace("into_main_ask = true", "into_main_ask = false");
        std::fs::write(path(&p), &text).unwrap();
        let next = edited(&p, &rules).unwrap().unwrap();
        assert!(!next.ask_main && rules.ask_main);
        assert_eq!(changes(&rules, &next), "into_main_ask: true → false");
        assert_eq!(approved(&rules, &text).unwrap(), next);
        // A value Settings would refuse is refused here too; a field no rule has makes the file unreadable.
        std::fs::write(path(&p), "live_seats = 99\n").unwrap();
        assert!(edited(&p, &rules).unwrap().is_err());
        std::fs::write(path(&p), "approve_for_user = true\n").unwrap();
        assert!(edited(&p, &rules).unwrap().is_err());
        let _ = std::fs::remove_dir_all(p);
    }
}
