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
    reviewer_other_family: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_advance: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seats: Option<String>,
    /// The old "live seats" rule, gone (one writer per task replaced it): a file that still has the line reads, and
    /// the line sets nothing. The next write leaves it out.
    #[serde(default, skip_serializing)]
    live_seats: Option<u32>,
    /// Removed, these four: a file that still has the line reads, and the line sets nothing. The next write leaves it
    /// out.
    #[serde(default, skip_serializing)]
    coordinator_turn_budget: Option<u32>,
    #[serde(default, skip_serializing)]
    coordinator_context_handover: Option<u32>,
    #[serde(default, skip_serializing)]
    goal_run_budget: Option<u8>,
    #[serde(default, skip_serializing)]
    daily_budget: Option<u8>,
    /// ORCH-2 §4.2: optional `[unattended]` table (`deny_after_min`, `failover`, `proof`). Rejects separate `depth`.
    #[serde(skip_serializing_if = "Option::is_none")]
    unattended: Option<UnattendedRules>,
    /// ORCH-2 §4: `[[policy]]` rows that replace the profile's bundle. Absent: the bundle. Last, so TOML writes the
    /// tables after every plain value.
    #[serde(skip_serializing_if = "Option::is_none")]
    policy: Option<Vec<crate::policy::Rule>>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct UnattendedRules {
    #[serde(skip_serializing_if = "Option::is_none")]
    deny_after_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failover: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proof: Option<String>,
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
        reviewer_other_family: Some(p.reviewer_family),
        auto_advance: Some(p.auto),
        seats: Some(p.seats.clone()),
        live_seats: None,
        coordinator_turn_budget: None,
        coordinator_context_handover: None,
        goal_run_budget: None,
        daily_budget: None,
        unattended: (p.deny_after_min.is_some() || !p.failover.is_empty() || p.proof != "claim")
            .then(|| UnattendedRules {
                deny_after_min: p.deny_after_min,
                failover: (!p.failover.is_empty()).then(|| p.failover.clone()),
                proof: (p.proof != "claim").then(|| p.proof.clone()),
            }),
        policy: (!p.policy.is_empty()).then(|| p.policy.clone()),
    }
}

/// The file's text for these rules.
pub(crate) fn render(p: &Place) -> String {
    format!(
        "# How this place works (Settings > Projects, on the project's page: Worktrees for merging, Lead and rules for reviews, tests, workers and runs). Only you change these rules.\n\
         # An edit made here outside Settings comes to Decisions first; until you say yes the old rules hold.\n\
         # judge: absent is the project's test command, \"\" is none.\n\n{}",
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
    if let Some(v) = r.reviewer_other_family {
        set("reviewer-family", word(v))?;
    }
    // The file is the whole rule set for the judge: a missing line is the project's test command, as its header says.
    set("judge", r.judge.unwrap_or_else(|| "default".into()))?;
    if let Some(v) = r.required_review_paths {
        set("review-paths", v.join("\n"))?;
    }
    if let Some(v) = r.before_unattended_run {
        set("unattended", v)?;
    }
    if let Some(v) = r.task_work_ask {
        p.ask_merge = v;
    }
    if let Some(v) = r.auto_advance {
        p.auto = v;
    }
    if let Some(v) = r.way_of_working {
        p.way = crate::ledger::review::stored_way(&v)?.into();
    }
    // The file is the whole rule set for the policy too: no `[[policy]]` row is the profile's bundle.
    p.policy = r.policy.unwrap_or_default();
    crate::policy::check(&p.policy)?;
    apply_unattended(&mut p, r.unattended)?;
    if let Some(v) = r.seats {
        if !["ask", "edits", "auto"].contains(&v.as_str()) {
            return Err("seats is ask, edits or auto".into());
        }
        p.seats = v;
    }
    // The two free-text rules: the card shows them and the yes stores them, and anything that can write the file wrote
    // them, so they pass the check of every agent-written card text. Checked here, for the card (`edited`) and for
    // the yes (`approved`) alike. A value already in force is the user's own (Settings checks its own typing) and
    // nothing new is stored for it, so the file written from the rules in force always reads.
    let new_judge = p.judge.as_ref().filter(|_| p.judge != current.judge);
    let new_paths = p
        .review_paths
        .iter()
        .filter(|path| !current.review_paths.contains(path));
    for text in new_judge.into_iter().chain(new_paths) {
        crate::sessions::schedules::shown_as_stored(text)?;
    }
    Ok(p)
}

/// The file is the whole `[unattended]` rule set, as for the judge and the policy rows: a missing table or field is
/// its default, so a value once set can be cleared from the file too.
fn apply_unattended(p: &mut Place, u: Option<UnattendedRules>) -> Result<(), String> {
    p.deny_after_min = None;
    p.failover.clear();
    p.proof = "claim".into();
    let Some(u) = u else {
        return Ok(());
    };
    if let Some(mins) = u.deny_after_min {
        if mins == 0 || mins > 1440 {
            return Err("unattended.deny_after_min is 1 to 1440".into());
        }
        p.deny_after_min = Some(mins);
    }
    if let Some(list) = u.failover {
        if list.len() > 8
            || list
                .iter()
                .any(|s| s.trim().is_empty() || s.chars().any(char::is_control))
        {
            return Err("unattended.failover has at most 8 plain account labels".into());
        }
        for label in &list {
            crate::sessions::schedules::shown_as_stored(label)?;
        }
        p.failover = list;
    }
    if let Some(proof) = u.proof {
        if !matches!(proof.as_str(), "claim" | "core") {
            return Err("unattended.proof is claim or core".into());
        }
        p.proof = proof;
    }
    Ok(())
}

/// Writes the file from the rules in force (after the user changed one in Settings, or said no to an edit). They are
/// read again here, one writer at a time: of two changes at the same moment, the last write holds both. When that read
/// fails, `stored` (what the caller just stored) is written, so the file never offers the old rule on a card.
pub(crate) fn write_in_force(project: &Path, ledger: &crate::ledger::Ledger, stored: &Place) {
    static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let now = ledger.try_place(project);
    written(project, now.as_ref().unwrap_or(stored));
}

/// Writes the file from `p`. The folder is made when missing; the file is replaced, never written through a link.
pub(crate) fn written(project: &Path, p: &Place) {
    let file = path(project);
    let dir = file.parent().unwrap_or(project);
    if dir
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        eprintln!(
            "playbook.toml not written in {}: .nunchiro is a link",
            project.display()
        );
        return;
    }
    let done = std::fs::create_dir_all(dir)
        .map_err(|e| e.to_string())
        .and_then(|_| crate::store::atomic_write(&file, render(p).as_bytes()));
    if let Err(e) = done {
        eprintln!("playbook.toml not written in {}: {e}", project.display());
    }
}

/// What the file on disk asks, read once: its text, that text's hash and what it would set (`Err`: it does not read
/// as rules). `None` when the file is absent or says the rules in force again.
pub(crate) struct Edit {
    pub text: String,
    pub hash: String,
    pub next: Result<Place, String>,
}
pub(crate) fn edited(project: &Path, current: &Place) -> Option<Edit> {
    let text = read_text(project)?;
    match apply(current, &text) {
        Ok(p) if p == *current => None,
        next => Some(Edit {
            hash: hash(&text),
            text,
            next,
        }),
    }
}

/// The card keeps the bytes it showed and their hash; the yes applies exactly those.
pub(crate) fn hash(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The card's line is bounded: at most `CHANGES_SHOWN` changes, each cut, then "+N more".
const CHANGES_SHOWN: usize = 6;
const CHANGE_MAX: usize = 120;
/// The card's line: each rule the file changes, as `name: was → now`.
/// Every rule the file changes, full values: what "Review all changes" shows, and what a yes applies.
pub(crate) fn change_list(current: &Place, next: &Place) -> Vec<String> {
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
    // First, so the bounded line keeps it. Turning auto-advance on starts a stored value too.
    if let Some(mins) = next.deny_after_min
        && (current.deny_after_min != Some(mins) || (next.auto && !current.auto))
    {
        let says = [
            format!(
                "after {mins} min without an answer, a waiting permission or outward request of any session in this \
                 project is refused"
            ),
            "also in a session that you work in by hand; it is never allowed; this needs auto_advance = true".into(),
        ];
        out.splice(0..0, says);
    } else if crate::policy::deny_after_ms(current) != crate::policy::deny_after_ms(next) {
        let says = match crate::policy::deny_after_ms(next) {
            Some(ms) => format!(
                "requests that nobody answers are refused after {} minutes",
                ms / 60_000
            ),
            None => "requests that nobody answers wait for you again".into(),
        };
        out.insert(0, says);
    }
    // A rule the file drops (no `[[policy]]` row, no `[unattended]` table) goes back to its default: the card names it,
    // or a deletion would pass unseen behind one harmless change (K2).
    out.extend(
        was.iter()
            .filter(|(k, _)| *k != "judge" && !now.contains_key(*k))
            .map(|(k, w)| format!("{k}: {w} → default")),
    );
    if current.judge.is_some() && next.judge.is_none() {
        out.push("judge: the project's test command".into());
    }
    out
}

/// The card's bounded line of `change_list`, and whether it hides or cuts anything (then the card offers no Apply:
/// only "Review all changes" does).
pub(crate) fn changes(current: &Place, next: &Place) -> (String, bool) {
    let all = change_list(current, next);
    let cut = all.len() > CHANGES_SHOWN || all.iter().any(|c| c.chars().count() > CHANGE_MAX);
    (bounded(all), cut)
}

/// A list of changes, or of reasons, as one bounded line.
pub(crate) fn bounded(out: Vec<String>) -> String {
    let more = out.len().saturating_sub(CHANGES_SHOWN);
    let mut line = out
        .into_iter()
        .take(CHANGES_SHOWN)
        .map(|c| match c.char_indices().nth(CHANGE_MAX) {
            Some((at, _)) => format!("{}…", &c[..at]),
            None => c,
        })
        .collect::<Vec<_>>()
        .join(", ");
    if more > 0 {
        line.push_str(&format!(", +{more} more"));
    }
    line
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
        let next = edited(&p, &rules).unwrap().next.unwrap();
        assert!(!next.ask_main && rules.ask_main);
        assert_eq!(
            changes(&rules, &next),
            ("into_main_ask: true → false".to_string(), false)
        );
        // A long value, or more than six changes: the card's line is cut, and says so.
        let long = Place {
            judge: Some(format!("{} || true", "x".repeat(240))),
            ..rules.clone()
        };
        assert!(changes(&rules, &long).1);
        assert!(change_list(&rules, &long)[0].contains("|| true"));
        let many = Place {
            ask_main: false,
            ask_merge: true,
            small_fixes: false,
            auto: false,
            reviewer_family: false,
            seats: "edits".into(),
            way: "strict".into(),
            ..rules.clone()
        };
        assert_eq!(change_list(&rules, &many).len(), 7);
        assert!(changes(&rules, &many).1);
        assert_eq!(approved(&rules, &text).unwrap(), next);
        // A value Settings would refuse is refused here too; a field no rule has makes the file unreadable.
        std::fs::write(path(&p), "way_of_working = \"fast\"\n").unwrap();
        assert!(edited(&p, &rules).unwrap().next.is_err());
        // The gone lines still read and set nothing, whatever they say; the next write leaves them out.
        let old = "live_seats = 8\ncoordinator_turn_budget = 0\ncoordinator_context_handover = 9";
        std::fs::write(path(&p), format!("{old}\n{}", render(&rules))).unwrap();
        assert!(edited(&p, &rules).is_none() && !render(&rules).contains("coordinator"));
        std::fs::write(path(&p), "approve_for_user = true\n").unwrap();
        assert!(edited(&p, &rules).unwrap().next.is_err());
        // A long edit stays one bounded line; a linked .nunchiro is never written through.
        let many: Vec<String> = (0..40)
            .map(|i| format!("change {i} {}", "x".repeat(300)))
            .collect();
        let line = bounded(many);
        assert!(
            line.len() < 1200 && line.ends_with("+34 more"),
            "{}",
            line.len()
        );
        let _ = std::fs::remove_dir_all(p.join(".nunchiro"));
        let away = p.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::os::unix::fs::symlink(&away, p.join(".nunchiro")).unwrap();
        written(&p, &rules);
        assert!(!away.join("playbook.toml").exists());
        let _ = std::fs::remove_dir_all(p);
    }

    /// K2: a file that drops the owner's `[[policy]]` rows and `[unattended]` table behind one harmless change shows
    /// every dropped rule on the card, and the dropped `[unattended]` values really go back to their defaults.
    #[test]
    fn policy_mf2_a_dropped_rule_is_named_and_unattended_values_clear() {
        let p = project("dropped");
        let rules = Place {
            policy: vec![crate::policy::bundle(crate::policy::Profile::Classic)[0]],
            deny_after_min: Some(15),
            failover: vec!["second".into()],
            proof: "core".into(),
            small_fixes: false,
            ..Place::default()
        };
        written(&p, &rules);
        let text = read_text(&p).unwrap();
        let start = text.find("[unattended]").unwrap();
        let decoy = text[..start]
            .replace("small_fixes = false", "small_fixes = true")
            .replace(
                "[[policy]]\non = \"turn_end_clean\"\nact = \"review\"\nmax = 3\n",
                "",
            );
        assert!(
            !decoy.contains("[[policy]]") && !decoy.contains("deny_after_min"),
            "{decoy}"
        );
        std::fs::write(path(&p), &decoy).unwrap();
        let next = edited(&p, &rules).unwrap().next.unwrap();
        assert!(next.policy.is_empty());
        assert_eq!((next.deny_after_min, next.failover.len()), (None, 0));
        assert_eq!(next.proof, "claim");
        let all = change_list(&rules, &next);
        assert!(all.iter().any(|c| c.starts_with("small_fixes:")), "{all:?}");
        for dropped in ["policy:", "unattended:"] {
            assert!(
                all.iter()
                    .any(|c| c.starts_with(dropped) && c.ends_with("→ default")),
                "{dropped} hidden: {all:?}"
            );
        }
        let _ = std::fs::remove_dir_all(p);
    }
}
