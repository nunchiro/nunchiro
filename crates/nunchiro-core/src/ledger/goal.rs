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
    /// When `stop` comes (ms), set at the start: the first such local time after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_at: Option<u64>,
    /// The core reached `stop_at` with the run not ended: no new seats; the coordinator wraps up and reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<u64>,
    /// The commit the judge passed on when the run ended (absent: no judge, or not ended).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<String>,
    /// The place's trusted point (`Place.trusted`) the run checks from: its end judges only reviewed task merges on top
    /// of it (`reviewed`), so nothing the run's agents commit by hand changes what the judge measures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The checkout's HEAD the card showed when it was drafted: Start accepts the checkout up to it, and is refused once
    /// the checkout moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<String>,
    /// The commits since the trusted point that are not exactly reviewed merges, as the card lists them (short commit
    /// and subject, at most `LISTED`), and how many there are in all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreviewed: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unreviewed_count: usize,
    /// The place had no trusted point when it was drafted: there is nothing to list from, and Start accepts the
    /// checkout as it is (a run under act, then report waits on this card instead).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untrusted: bool,
    /// What the run has used of its budget (`Place.run_budget`), from its Start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<super::budget::Tally>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The most unreviewed commits a Direction card names.
pub const LISTED: usize = 5;

impl Direction {
    /// Drafted, not started: no seat starts.
    pub fn waits(&self) -> bool {
        self.started.is_none()
    }
    /// Started and not ended.
    pub fn runs(&self) -> bool {
        self.started.is_some() && self.ended.is_none()
    }
    /// Its stop time has come at `now` while it runs: no new seat starts for it.
    pub fn past_stop(&self, now: u64) -> bool {
        self.runs() && self.stop_at.is_some_and(|t| now >= t)
    }
}

/// Local offset in seconds at a unix second (`usage::local_offset` in the core, a fixed one in a test).
pub type Offset<'a> = &'a dyn Fn(i64) -> i64;

fn stop_of(stop: Option<&str>, started: u64, offset: Offset) -> Option<u64> {
    stop.and_then(|s| crate::schedule::next_at(s, started, offset).ok())
}

/// The core's own stop line to the coordinator when the stop time comes.
pub fn stop_line(d: &Direction) -> String {
    format!(
        "The goal run's stop time{} has come: no new seat starts for it. Wrap up: finish or park the open tasks, then write the report.",
        d.stop
            .as_deref()
            .map(|s| format!(" {s}"))
            .unwrap_or_default()
    )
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
    offset: Offset,
) -> Result<Direction, String> {
    // A run under way, stopped or not, is never replaced by a draft: the user drops it (or it ends) first.
    if p.direction.as_ref().is_some_and(Direction::runs) {
        return Err(
            "a goal run is under way here: finish it first (`nunchiro task goal-done`), or the user drops it".into(),
        );
    }
    let act = p.unattended == "act";
    let stop = stop_time(stop.unwrap_or_default())?;
    Ok(Direction {
        goal: goal_of(goal)?,
        done: done_of(done)?,
        // The judge the user set on a waiting draft stays over a re-draft.
        judge: p
            .direction
            .as_ref()
            .filter(|d| d.waits())
            .and_then(|d| d.judge.clone()),
        stop_at: act.then(|| stop_of(stop.as_deref(), now, offset)).flatten(),
        stop,
        by: by.into(),
        at: now,
        started: act.then_some(now),
        report: act,
        ended: None,
        stopped: None,
        judged: None,
        base: None,
        shown: None,
        unreviewed: vec![],
        unreviewed_count: 0,
        untrusted: false,
        budget: None,
    })
}

/// What the user's Start carries: the draft it read (`at`) and every field as the card showed it or the user left it
/// (an empty done list clears the lines; `judge` as Settings writes it: a command, "" for none, "default").
pub struct Seen<'a> {
    pub at: u64,
    pub goal: &'a str,
    pub done: &'a [String],
    pub stop: &'a str,
    pub judge: &'a str,
}

/// The user's Start of the draft `d` it read. A re-drafted direction is refused; so is a stop time that passed since the
/// draft's day, unless the user changed it. `judge` is the place's judge, resolved now and kept with the run.
pub fn start(
    d: &Direction,
    seen: &Seen,
    judge: impl FnOnce(&str) -> Result<Option<String>, String>,
    now: u64,
    offset: Offset,
) -> Result<Direction, String> {
    if !d.waits() {
        return Err("this direction has already started".into());
    }
    if seen.at != d.at {
        return Err("the coordinator changed the direction; review it again".into());
    }
    let stop = stop_time(seen.stop)?;
    if stop == d.stop
        && let Some(at) = stop_of(stop.as_deref(), d.at, offset)
        && at <= now
    {
        return Err(format!(
            "the stop time {} has passed since the draft: change it on the card, then Start",
            stop.unwrap_or_default()
        ));
    }
    let mut d = d.clone();
    d.goal = goal_of(seen.goal)?;
    d.done = done_of(seen.done)?;
    d.stop = stop;
    d.judge = Some(judge(seen.judge)?.unwrap_or_default());
    d.started = Some(now);
    d.stop_at = stop_of(d.stop.as_deref(), now, offset);
    Ok(d)
}

/// The run's end after its judge: only the run that was read before the judge ran (`at`, `started`).
pub fn end(
    d: &Direction,
    at: u64,
    started: Option<u64>,
    judged: Option<String>,
    now: u64,
) -> Result<Direction, String> {
    if d.at != at || d.started != started || d.ended.is_some() {
        return Err("the run changed while the judge ran: nothing was ended".into());
    }
    Ok(Direction {
        ended: Some(now),
        judged,
        ..d.clone()
    })
}

/// The most commits a run's end reads on the checkout's first-parent line; more is refused (the user ends the run).
const REVIEWED_MAX: usize = 500;

/// The commits on `place`'s first-parent line from `base` to `tip` (a commit already read) that do not bring in exactly
/// reviewed work, oldest first,
/// with their subjects. A commit brings in reviewed work when its tree is the tree a plain merge (`git merge-tree`) of
/// its first parent with a commit a yes let merge (`granted`) makes: a `--no-ff` merge, a squash merge (as a pull
/// request host makes) and a fast-forward to that commit. A commit by hand, an edited merge or an edited squash is
/// listed; a history that no longer holds `base`, or more than `REVIEWED_MAX` commits, is an error.
pub fn unreviewed(
    place: &std::path::Path,
    base: &str,
    tip: &str,
    granted: &[String],
) -> Result<Vec<(String, String)>, String> {
    let git = |args: &[&str]| {
        crate::process::git_read(place, args, std::time::Duration::from_secs(10))
            .map(|o| String::from_utf8_lossy(&o).trim().to_string())
    };
    git(&["merge-base", "--is-ancestor", base, tip]).map_err(|_| {
        format!(
            "the checkout no longer holds the commit the user last accepted ({})",
            short(base)
        )
    })?;
    let range = format!("{base}..{tip}");
    let max = format!("--max-count={}", REVIEWED_MAX + 1);
    let list = git(&["rev-list", "--first-parent", "--parents", &max, &range])?;
    let lines: Vec<&str> = list.lines().filter(|l| !l.is_empty()).collect();
    if lines.len() > REVIEWED_MAX {
        return Err(format!(
            "more than {REVIEWED_MAX} commits came since the commit the user last accepted"
        ));
    }
    let mut out = vec![];
    for line in lines.iter().rev() {
        let ids: Vec<&str> = line.split(' ').collect();
        let tree = git(&["rev-parse", &format!("{}^{{tree}}", ids[0])]).ok();
        let merged = ids.len() >= 2
            && tree.is_some()
            && granted.iter().any(|x| {
                git(&["merge-tree", "--write-tree", ids[1], x])
                    .ok()
                    .and_then(|t| t.lines().next().map(str::to_string))
                    == tree
            });
        if !merged {
            let subject = git(&["log", "-1", "--format=%s", ids[0]]).unwrap_or_default();
            out.push((ids[0].to_string(), super::line(&subject, 80)));
        }
    }
    Ok(out)
}

/// A goal run's end: nothing but reviewed work from the run's `base` to `tip`, the commit the judge then runs on
/// (`unreviewed`), so the judge measures only reviewed work. The refusal names the first other commit. Under "Act,
/// then report" (`act`) the next draft starts with no card, so the way to accept the commits names that switch.
pub fn reviewed(
    place: &std::path::Path,
    base: Option<&str>,
    tip: &str,
    granted: &[String],
    act: bool,
) -> Result<(), String> {
    let out = |what: String| {
        if act {
            format!(
                "{what}: the judge did not run and the run goes on. The user can end it (`nunchiro task direction-drop`), or accept these commits: set \"Before an unattended run\" to Direction card (Settings > Team > How this place works), then start the next run from its card"
            )
        } else {
            format!(
                "{what}: the judge did not run and the run goes on. The user can end it (`nunchiro task direction-drop`), or accept these commits by starting the next run from its Direction card"
            )
        }
    };
    let base =
        base.ok_or_else(|| out("this place has no checkout commit the user accepted yet".into()))?;
    let bad = unreviewed(place, base, tip, granted).map_err(out)?;
    match bad.first() {
        None => Ok(()),
        Some((commit, subject)) => Err(out(format!(
            "commit {} (\"{subject}\"){} came on the checkout since the user last accepted it and is not exactly a merge of reviewed task work the user's rules or yes let merge",
            short(commit),
            if bad.len() > 1 {
                format!(" and {} more", bad.len() - 1)
            } else {
                String::new()
            }
        ))),
    }
}

/// The card's lines for `unreviewed` commits: at most `LISTED`, with the count of all.
pub fn listed(bad: &[(String, String)]) -> (Vec<String>, usize) {
    (
        bad.iter()
            .take(LISTED)
            .map(|(c, s)| format!("{} {s}", short(c)).trim().to_string())
            .collect(),
        bad.len(),
    )
}

fn short(commit: &str) -> &str {
    &commit[..commit.len().min(12)]
}

/// No new seat for the run while its direction waits for the user's Start, or once its stop time came: the one check
/// every way a seat starts reads (`task staff` and the core's own Reviewers through `staff_plan`, `task assign`, a
/// teammate's open).
pub fn seat_gate(p: &Place, now: u64) -> Result<(), String> {
    match p.direction.as_ref() {
        Some(d) if d.waits() => Err(
            "a goal run's direction waits for the user's Start: no seat starts before it".into(),
        ),
        Some(d) if d.runs() && d.budget.as_ref().is_some_and(|b| b.halted) => Err(
            "the goal run used its budget: no new seat starts for it; wrap up the open tasks and write the report".into(),
        ),
        Some(d) if d.past_stop(now) => Err(format!(
            "the goal run stopped at {}: no new seat starts for it; wrap up the open tasks and write the report",
            d.stop.clone().unwrap_or_default()
        )),
        _ => Ok(()),
    }
}

/// The brief's and the handoff's line for a run under way: what it is for, and when it is done.
pub fn sentence(d: &Direction, judge: Option<&str>) -> String {
    let mut out = format!("A goal run is under way: \"{}\".", d.goal);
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

impl super::Ledger {
    /// The earliest stop time of a run under way and not stopped yet.
    pub fn next_goal_stop(&self) -> Option<u64> {
        self.read()
            .ok()?
            .places
            .into_values()
            .filter_map(|p| {
                p.direction
                    .filter(|d| d.runs() && d.stopped.is_none())?
                    .stop_at
            })
            .min()
    }

    /// Goal runs whose stop time has come at `now`: each is marked stopped (once) and returned with its place.
    pub fn stop_goal_runs(&self, now: u64) -> Result<Vec<(std::path::PathBuf, Direction)>, String> {
        self.change(|s| {
            let mut out = vec![];
            for (place, p) in s.places.iter_mut() {
                if let Some(d) = p.direction.as_mut()
                    && d.stopped.is_none()
                    && d.past_stop(now)
                {
                    d.stopped = Some(now);
                    out.push((place.clone(), d.clone()));
                }
            }
            let changed = !out.is_empty();
            Ok((out, changed))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: fn(i64) -> i64 = |_| 0;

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
            &UTC,
        )
        .unwrap();
        assert!(d.waits() && !d.report && !d.runs());
        assert_eq!(d.done, ["rows findable"]);
        assert_eq!(d.stop.as_deref(), Some("07:00"));
        let a = draft(&rules("act"), "s1", "Search ships", &[], None, 5, &UTC).unwrap();
        assert!(
            a.runs() && a.report,
            "act: started at once, posted as a report"
        );
        // Bad drafts are refused.
        assert!(draft(&rules("card"), "s1", " ", &[], None, 5, &UTC).is_err());
        assert!(draft(&rules("card"), "s1", "g", &[], Some("7pm"), 5, &UTC).is_err());
        assert!(
            draft(
                &rules("card"),
                "s1",
                "g",
                &vec!["x".into(); 9],
                None,
                5,
                &UTC
            )
            .is_err()
        );
        // A run under way is never replaced; a waiting draft is.
        let mut p = rules("card");
        p.direction = Some(a);
        assert!(draft(&p, "s1", "other", &[], None, 6, &UTC).is_err());
        p.direction = Some(d.clone());
        assert!(draft(&p, "s1", "other", &[], None, 6, &UTC).is_ok());
    }

    #[test]
    fn start_takes_what_the_user_read_once() {
        let day = 20_000u64 * 86_400_000;
        let d = draft(
            &rules("card"),
            "s1",
            "Search ships",
            &["a".into()],
            Some("07:00"),
            day,
            &UTC,
        )
        .unwrap();
        let judge = |j: &str| {
            Ok(Some(if j == "default" {
                "cargo test".to_string()
            } else {
                j.to_string()
            }))
        };
        let seen = |at: u64, done: &'static [String], stop: &'static str| Seen {
            at,
            goal: "Search ships, keyboard first",
            done,
            stop,
            judge: "default",
        };
        // The draft the user read, with its edits; an emptied done box clears the lines; the judge is resolved and kept.
        let s = start(&d, &seen(d.at, &[], ""), judge, day + 60_000, &UTC).unwrap();
        assert_eq!(
            (
                s.goal.as_str(),
                s.done.len(),
                s.stop.as_deref(),
                s.started,
                s.judge.as_deref()
            ),
            (
                "Search ships, keyboard first",
                0,
                None,
                Some(day + 60_000),
                Some("cargo test")
            )
        );
        assert!(
            start(&s, &seen(s.at, &[], ""), judge, day + 70_000, &UTC).is_err(),
            "started once"
        );
        // A re-drafted direction is not the one the user read.
        let e = start(&d, &seen(d.at + 1, &[], ""), judge, day + 60_000, &UTC).unwrap_err();
        assert!(e.contains("review it again"), "{e}");
        // 07:00 has passed since the draft's day (it is 08:00 now): Start refuses unless the user changed it.
        let late = day + 8 * 3_600_000;
        let e = start(&d, &seen(d.at, &[], "07:00"), judge, late, &UTC).unwrap_err();
        assert!(e.contains("has passed since the draft"), "{e}");
        let ok = start(&d, &seen(d.at, &[], "09:00"), judge, late, &UTC).unwrap();
        assert_eq!(ok.stop_at, Some(day + 9 * 3_600_000));
        // A waiting draft's user judge stays over a re-draft.
        let mut p = rules("card");
        p.direction = Some(Direction {
            judge: Some("make check".into()),
            ..d.clone()
        });
        assert_eq!(
            draft(&p, "s1", "again", &[], None, day + 1, &UTC)
                .unwrap()
                .judge
                .as_deref(),
            Some("make check")
        );
        let line = sentence(&s, Some("cargo test"));
        assert!(
            line.contains("\"Search ships, keyboard first\"") && line.contains("`cargo test`"),
            "{line}"
        );
    }

    /// The end binds to the run read before the judge ran; a stopped run is not replaced by a draft; the seat gate.
    #[test]
    fn the_end_binds_and_the_gate_holds() {
        let d = draft(&rules("act"), "s1", "Docs", &[], Some("09:00"), 0, &UTC).unwrap();
        let e = end(&d, d.at + 1, d.started, None, 5).unwrap_err();
        assert!(e.contains("changed while the judge ran"), "{e}");
        assert!(end(&d, d.at, Some(99), None, 5).is_err());
        let done = end(&d, d.at, d.started, Some("abc".into()), 5).unwrap();
        assert_eq!((done.ended, done.judged.as_deref()), (Some(5), Some("abc")));
        let mut p = rules("act");
        p.direction = Some(Direction {
            stopped: Some(9),
            ..d.clone()
        });
        assert!(
            draft(&p, "s1", "next", &[], None, 10, &UTC).is_err(),
            "a stopped run needs the user's drop first"
        );
        assert!(
            seat_gate(&p, d.stop_at.unwrap() + 1)
                .unwrap_err()
                .contains("stopped at 09:00")
        );
        p.direction = Some(draft(&rules("card"), "s1", "w", &[], None, 0, &UTC).unwrap());
        assert!(
            seat_gate(&p, 1)
                .unwrap_err()
                .contains("waits for the user's Start")
        );
        p.direction = Some(done);
        assert!(seat_gate(&p, u64::MAX).is_ok());
    }

    /// A run with a stop time one minute ahead: staffing is open before it and closed after it (an injected clock).
    #[test]
    fn a_run_closes_to_new_seats_at_its_stop_time() {
        // 08:59:00 UTC on some day; the stop is 09:00.
        let day = 20_000u64 * 86_400_000;
        let now = day + (8 * 60 + 59) * 60_000;
        let d = draft(
            &rules("act"),
            "s1",
            "Docs pass",
            &[],
            Some("09:00"),
            now,
            &UTC,
        )
        .unwrap();
        assert_eq!(d.stop_at, Some(day + 9 * 60 * 60_000));
        assert!(!d.past_stop(now + 30_000));
        assert!(d.past_stop(now + 61_000));
        assert!(stop_line(&d).contains("09:00") && stop_line(&d).contains("write the report"));
        // Ended (the judge passed first): never past its stop.
        let ended = Direction {
            ended: Some(now + 10_000),
            ..d.clone()
        };
        assert!(!ended.past_stop(now + 61_000));
    }
}
