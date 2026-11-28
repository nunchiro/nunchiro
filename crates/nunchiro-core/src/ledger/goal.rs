//! A goal run's direction (lead structure stage 2, mockup lead-structure-m1 F3). The coordinator drafts it (`task
//! direction`): the goal, what done means and a stop time. The judge and the budget come from the user's rules; the
//! user alone edits the run's judge and presses Start. With "Before an unattended run: Direction card" nothing staffs a
//! seat until that Start; with "Act, then report" the run starts at once and the same direction is its report. The run
//! ends when the coordinator says done and the judge passes (`task goal-done`).
use super::Place;
use serde::{Deserialize, Serialize};

const GOAL_MAX: usize = 300;
const DONE_MAX: usize = 8;
const DONE_LINE_MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Direction {
    pub goal: String,
    /// What done means, one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<String>,
    /// The run's judge as the user set it on the card; absent: the place's judge (`ops::judge_of`); empty: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<String>,
    /// When the run stops, `HH:MM` local time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    /// The session that drafted it.
    pub by: String,
    pub at: u64,
    /// The user's Start (or the draft itself under "Act, then report"); absent: the card waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<u64>,
    /// Started with no card ("Act, then report"): the card is the run's report.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// The judge passed and the coordinator said done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
}

impl Direction {
    /// Drafted, not started: no seat starts.
    pub fn waits(&self) -> bool {
        self.started.is_none()
    }
    /// Started and not ended.
    pub fn runs(&self) -> bool {
        self.started.is_some() && self.ended.is_none()
    }
}

fn stop_time(stop: &str) -> Result<Option<String>, String> {
    let stop = stop.trim();
    if stop.is_empty() {
        return Ok(None);
    }
    let ok = stop.split_once(':').is_some_and(|(h, m)| {
        h.len() == 2
            && m.len() == 2
            && h.parse::<u8>().is_ok_and(|h| h < 24)
            && m.parse::<u8>().is_ok_and(|m| m < 60)
    });
    ok.then(|| Some(stop.to_string()))
        .ok_or_else(|| "a stop time is HH:MM".to_string())
}

fn goal_of(goal: &str) -> Result<String, String> {
    let goal = super::line(goal, GOAL_MAX);
    if goal.is_empty() {
        return Err("a direction needs its goal in one line".into());
    }
    Ok(goal)
}

fn done_of(done: &[String]) -> Result<Vec<String>, String> {
    if done.len() > DONE_MAX {
        return Err(format!("done means at most {DONE_MAX} lines"));
    }
    Ok(done
        .iter()
        .map(|d| super::line(d, DONE_LINE_MAX))
        .filter(|d| !d.is_empty())
        .collect())
}

/// The coordinator's draft for place `p`. A run under way is never replaced; a draft that waits is. Under "Act, then
/// report" (`p.unattended == "act"`) it starts at once.
pub fn draft(
    p: &Place,
    by: &str,
    goal: &str,
    done: &[String],
    stop: Option<&str>,
    now: u64,
) -> Result<Direction, String> {
    if p.direction.as_ref().is_some_and(Direction::runs) {
        return Err(
            "a goal run is under way here: finish it first (`nunchiro task goal-done`)".into(),
        );
    }
    let act = p.unattended == "act";
    Ok(Direction {
        goal: goal_of(goal)?,
        done: done_of(done)?,
        judge: None,
        stop: stop_time(stop.unwrap_or_default())?,
        by: by.into(),
        at: now,
        started: act.then_some(now),
        report: act,
        ended: None,
    })
}

/// The user's Start, with the fields as the user left them on the card (an empty goal or done list keeps the draft's;
/// `stop` Some("") clears it).
pub fn start(
    d: &Direction,
    goal: &str,
    done: &[String],
    stop: Option<&str>,
    now: u64,
) -> Result<Direction, String> {
    if !d.waits() {
        return Err("this direction has already started".into());
    }
    let mut d = d.clone();
    if !goal.trim().is_empty() {
        d.goal = goal_of(goal)?;
    }
    if !done.is_empty() {
        d.done = done_of(done)?;
    }
    if let Some(stop) = stop {
        d.stop = stop_time(stop)?;
    }
    d.started = Some(now);
    Ok(d)
}

/// The brief's and the handoff's line for a run under way: what it is for, and when it is done.
pub fn sentence(d: &Direction, judge: Option<&str>) -> String {
    let mut out = format!("A goal run is under way: {}.", d.goal.trim_end_matches('.'));
    if !d.done.is_empty() {
        out.push_str(&format!(" Done means: {}.", d.done.join("; ")));
    }
    out.push_str(&match judge {
        Some(j) => format!(
            " It ends when you say done with `nunchiro task goal-done` and the judge `{j}` passes."
        ),
        None => " It ends when you say done with `nunchiro task goal-done`.".into(),
    });
    if let Some(stop) = &d.stop {
        out.push_str(&format!(" Stop at {stop}."));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(unattended: &str) -> Place {
        Place {
            unattended: unattended.into(),
            ..Place::default()
        }
    }

    #[test]
    fn a_draft_waits_for_start_unless_the_rules_say_act() {
        let done = vec!["rows findable".to_string(), " ".to_string()];
        let d = draft(
            &rules("card"),
            "s1",
            "Search ships",
            &done,
            Some("07:00"),
            5,
        )
        .unwrap();
        assert!(d.waits() && !d.report && !d.runs());
        assert_eq!(d.done, ["rows findable"]);
        assert_eq!(d.stop.as_deref(), Some("07:00"));
        let a = draft(&rules("act"), "s1", "Search ships", &[], None, 5).unwrap();
        assert!(
            a.runs() && a.report,
            "act: started at once, posted as a report"
        );
        // Bad drafts are refused.
        assert!(draft(&rules("card"), "s1", " ", &[], None, 5).is_err());
        assert!(draft(&rules("card"), "s1", "g", &[], Some("7pm"), 5).is_err());
        assert!(draft(&rules("card"), "s1", "g", &vec!["x".into(); 9], None, 5).is_err());
        // A run under way is never replaced; a waiting draft is.
        let mut p = rules("card");
        p.direction = Some(a);
        assert!(draft(&p, "s1", "other", &[], None, 6).is_err());
        p.direction = Some(d.clone());
        assert!(draft(&p, "s1", "other", &[], None, 6).is_ok());
    }

    #[test]
    fn start_takes_the_users_edits_once() {
        let d = draft(&rules("card"), "s1", "Search ships", &[], Some("07:00"), 5).unwrap();
        let s = start(
            &d,
            "Search ships, keyboard first",
            &["8 languages".into()],
            Some(""),
            9,
        )
        .unwrap();
        assert_eq!(
            (s.goal.as_str(), s.done.len(), s.stop.as_deref(), s.started),
            ("Search ships, keyboard first", 1, None, Some(9))
        );
        assert!(start(&s, "", &[], None, 10).is_err(), "started once");
        let kept = start(&d, "", &[], None, 9).unwrap();
        assert_eq!(
            (kept.goal.as_str(), kept.stop.as_deref()),
            ("Search ships", Some("07:00"))
        );
        let line = sentence(&s, Some("cargo test"));
        assert!(
            line.contains("Search ships, keyboard first")
                && line.contains("`cargo test`")
                && line.contains("goal-done"),
            "{line}"
        );
    }
}
