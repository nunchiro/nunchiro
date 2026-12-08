//! Ticket 1081 part A (owner-approved "Team auto-advance"): the core sees a stalled seat, nudges it once, tells the
//! owner when the nudge did not help, and wakes the lead on a heartbeat when something waits. Part B: the core starts
//! the Reviewer of a done report (`review_plan`) and forwards its findings to the Builder. Part C (the merge step,
//! clean-up) adds its steps here.
//!
//! One thread, a pass about every `EVERY`: what the registry knows is read under its lock, then the ledger, the
//! reports and the room are read with no lock held, then each action is done under the lock again, right after `recheck` (security look 3: every start, close or
//! line into a session re-validates its own preconditions there, and a change means nothing is done). `plan` and
//! `beat` are pure (the clock is a parameter) and carry the rules; the rest only reads and acts.
use crate::ledger::{Advance, Ledger, Seat, Stalled, Task, View};
mod lines;
pub(crate) use lines::{beat_line, nudge_line, stall_line};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const EVERY_MS: u64 = 30_000;

/// Effective poll interval of `advance::spawn` (`EVERY_MS` in release; overridable via `NUNCHIRO_ADVANCE_EVERY_MS` >= 500 ms in debug builds).
fn every_ms() -> u64 {
    #[cfg(debug_assertions)]
    {
        std::env::var("NUNCHIRO_ADVANCE_EVERY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|ms| ms.max(500))
            .unwrap_or(EVERY_MS)
    }
    #[cfg(not(debug_assertions))]
    {
        EVERY_MS
    }
}
const MIN: u64 = 60_000;
/// A queued row older than this is a stalled seat (rule 1a).
const QUEUED_MS: u64 = 5 * MIN;
/// An idle seat this quiet, its task open and no done report, is stalled (rule 1b).
const QUIET_MS: u64 = 20 * MIN;
/// A seat marked working with no activity this long counts as idle: a turn was seen marked working for hours.
const WORKING_QUIET_MS: u64 = 25 * MIN;
/// Still stalled this long after the nudge: the owner is asked (rule 3).
const CARD_MS: u64 = 5 * MIN;
/// The lead hears what waits at most this often (rule 4).
const BEAT_MS: u64 = 10 * MIN;
/// Done keys kept per task, newest last: enough for every seat's few stalls.
const DONE_KEPT: usize = 50;
/// Part B rule 3: review rounds forwarded to the Builder; one more "changes" asks the user instead.
const ROUNDS: u32 = 3;
/// Review SHOULD 2: failed Reviewer starts tried per revision; then the user is asked once.
const TRIES: usize = 3;
/// The review prompts: the quoted blocks of the guide's review.md, the one text the lead pastes too.
const REVIEW_MD: &str = include_str!("../../nunchiro/guides/orchestration/review.md");

/// What the registry knows about one seat's session now (`Sessions::seat_facts`).
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    pub live: bool,
    pub working: bool,
    /// It waits for someone (a question or permission card, `agent ask --wait`): not stalled.
    pub waits: bool,
    /// Its last activity and its last start or prompt (ms).
    pub last: u64,
    pub since: u64,
    /// Its oldest queued send row: id and time.
    pub queued: Option<(String, u64)>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Rule 2a: deliver the waiting row again.
    Resend {
        seat: String,
        name: String,
        row: String,
        why: String,
    },
    /// Rule 2b: one line to the quiet seat.
    Nudge {
        seat: String,
        name: String,
        minutes: u64,
    },
    /// Rule 3a: tell the lead to replace the stalled seat before asking the user.
    TellLead {
        seat: String,
        name: String,
        why: String,
    },
    /// Rule 3b: still stalled after telling the lead: the owner's card.
    Card {
        seat: String,
        name: String,
        why: String,
    },
    /// The seat moves again; `card`: the task's card goes with it.
    Moved {
        seat: String,
        name: String,
        card: bool,
    },
    /// Part B rule 2: start one fresh Reviewer (`name`, its seat's name) for the done report at `rev`.
    Staff { name: String, rev: String },
    /// Part B rule 3: the review's changes to the Builder, as review round `round`.
    Forward {
        seat: String,
        name: String,
        rev: String,
        round: u32,
        line: String,
    },
    /// Part B rule 3: a review asked for changes again after `ROUNDS` rounds: the user is asked.
    Rounds {
        seat: String,
        name: String,
        rev: String,
    },
    /// Review SHOULD 1: the Reviewer the core started recorded its verdict and ended its turn: it is closed.
    Close { seat: String, name: String },
}

/// The room line of each act, typed by the core.
fn room_line(act: &Act) -> String {
    match act {
        Act::Resend { name, why, .. } => {
            format!("core sent the waiting message to {name} again ({why})")
        }
        Act::Nudge { name, minutes, .. } => format!("core nudged {name} (quiet {minutes} min)"),
        Act::TellLead { name, why, .. } => format!("core told the lead about {name} ({why})"),
        Act::Card { name, why, .. } => format!("core asked the user about {name} ({why})"),
        Act::Moved { name, .. } => format!("core: {name} moves again"),
        Act::Staff { name, rev } => format!("core started {name} (report done at {})", short(rev)),
        Act::Forward { name, round, .. } => {
            format!("core sent the review's changes to {name} (round {round})")
        }
        Act::Rounds { name, .. } => {
            format!("core asked the user about {name} ({ROUNDS} review rounds without a pass)")
        }
        Act::Close { name, .. } => format!("core closed {name} (its review is recorded)"),
    }
}

/// A revision as a room line shows it: each worktree's commit cut to 9 characters.
fn short(rev: &str) -> String {
    rev.split(' ')
        .map(|r| r.chars().take(9).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Part B rule 3: the Builder's one line about a review that asked for changes.
pub(crate) fn forward_line(by: &str, rev: &str, note: &str, round: u32) -> String {
    format!(
        "Review round {round} of {ROUNDS} asked for changes at {}: {note}. {by} sends you the full findings as a room \
         message (agent send): read them with `nunchiro agent check`, fix them, commit, and write REPORT.md again.",
        short(rev)
    )
}

/// Part B rule 2: review.md's prompt filled in for this task. `strict`: the security review's block too, for the same
/// one Reviewer. The findings go to the Builder by name, so the core's forwarded line can point at them.
pub(crate) fn review_prompt(
    strict: bool,
    worktree: &Path,
    branch: &str,
    base: &str,
    builder: &Seat,
) -> String {
    let mut blocks: Vec<String> = vec![];
    let mut open = false;
    for line in REVIEW_MD.lines() {
        match line.strip_prefix("> ") {
            Some(text) if open => {
                let last = blocks.last_mut().expect("an open block");
                last.push(' ');
                last.push_str(text);
            }
            Some(text) => blocks.push(text.into()),
            None => {}
        }
        open = line.starts_with("> ");
    }
    let take = if strict { 2 } else { 1 };
    let text = blocks
        .into_iter()
        .take(take)
        .collect::<Vec<_>>()
        .join("\n\nAt level strict you are also the security reviewer: ");
    format!(
        "{}\n\nBefore you record the verdict, send your full findings to {} with \
         `nunchiro agent send --to {} \"<findings>\"`.",
        text.replace("<lane-branch>", branch)
            .replace("<base>", base)
            .replace("<worktree>", &worktree.display().to_string()),
        builder.name,
        builder.session
    )
}

/// Part B rules 2-5 for one open task of a team or strict place (`way`), after part A's `plan` (`adv`). `rev` is the
/// task's revision now (`revision_of`), `free`: the place is under its safety limit. `reported`: a seat's done report
/// since its last start or prompt.
pub(crate) fn review_plan(
    task: &Task,
    mut adv: Advance,
    way: &str,
    rev: Option<&str>,
    facts: &dyn Fn(&str) -> Facts,
    reported: &dyn Fn(&Facts) -> bool,
    free: bool,
) -> (Vec<Act>, Advance) {
    let mut acts = vec![];
    let writer = task.seats.iter().rev().find(|s| s.writes);
    let (Some(writer), Some(rev), true) = (
        writer,
        rev.filter(|r| !r.is_empty()),
        matches!(way, "team" | "strict"),
    ) else {
        adv.review.clear();
        return (acts, adv);
    };
    // Rule 3: a "changes" for the files as they are now goes to the Builder once.
    if let Some(r) = task
        .review
        .as_ref()
        .filter(|r| !r.pass && r.revision == rev)
    {
        let key = format!("forward:{rev}");
        if !adv.done.contains(&key) {
            adv.done.push(key);
            let (seat, name) = (writer.session.clone(), writer.name.clone());
            if adv.round < ROUNDS {
                adv.round += 1;
                acts.push(Act::Forward {
                    seat,
                    name,
                    rev: rev.into(),
                    round: adv.round,
                    line: forward_line(&r.name, rev, &r.note, adv.round),
                });
            } else if adv.round == ROUNDS {
                adv.round += 1;
                acts.push(Act::Rounds {
                    seat,
                    name,
                    rev: rev.into(),
                });
            }
        }
    }
    // Review SHOULD 1: a Reviewer the core started is closed once its verdict is recorded and its turn is over.
    for s in task.seats.iter().filter(|s| !s.writes) {
        let f = facts(&s.session);
        let key = format!("closed:{}", s.session);
        if adv.done.contains(&format!("reviewer:{}", s.session))
            && task.review.as_ref().is_some_and(|r| r.by == s.session)
            && f.live
            && !f.working
            && !f.waits
            && !adv.done.contains(&key)
        {
            adv.done.push(key);
            acts.push(Act::Close {
                seat: s.session.clone(),
                name: s.name.clone(),
            });
        }
    }
    // Rule 2, and rule 5: a Reviewer still at work (or not yet started on its prompt) holds every new one.
    let reviewing = task.seats.iter().filter(|s| !s.writes).any(|s| {
        let f = facts(&s.session);
        f.live && (f.working || f.waits || f.queued.is_some() || f.last < s.at)
    });
    let turn_done = task.seats.iter().filter(|s| s.writes).all(|s| {
        let f = facts(&s.session);
        !(f.live && f.working)
    });
    let key = format!("review:{rev}");
    let due = !rev.contains('+')
        && task.review.as_ref().is_none_or(|r| r.revision != rev)
        && turn_done
        && reported(&facts(&writer.session))
        && !reviewing
        && !adv.done.contains(&key);
    if due && free {
        adv.done.push(key);
        adv.review = "started".into();
        acts.push(Act::Staff {
            name: crate::roles::seat_name("Reviewer", &task.title),
            rev: rev.into(),
        });
    } else if due {
        adv.review = "waits".into();
    } else if adv.review == "waits" || !reviewing {
        adv.review.clear();
    }
    let extra = adv.done.len().saturating_sub(DONE_KEPT);
    adv.done.drain(..extra);
    (acts, adv)
}

/// The way a task is reviewed by: its place's, except that a required review path holds whatever the way. A task
/// whose files (`touched`, read only when it matters) touch one is reviewed as in a team place: the merge is refused
/// without a review, so with no Reviewer from the core it would stall. Paths are prefixes, relative to the project.
pub(crate) fn review_way<'a>(
    way: &'a str,
    paths: &[String],
    touched: impl FnOnce() -> Vec<String>,
) -> &'a str {
    if matches!(way, "team" | "strict") || paths.is_empty() {
        return way;
    }
    let hit = touched().iter().any(|f| crate::ledger::under(f, paths));
    if hit { "team" } else { way }
}

/// The files a task's worktrees changed since they forked from the place's checkout, committed or not (git, so with no
/// lock held). A worktree git cannot read adds nothing.
pub(crate) fn touched(task: &Task) -> Vec<String> {
    let wait = std::time::Duration::from_secs(10);
    let read = |dir: &Path, args: &[&str]| {
        crate::process::git_read(dir, args, wait)
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let Some(base) = read(&task.place, &["rev-parse", "HEAD"]) else {
        return vec![];
    };
    let mut files = vec![];
    for w in &task.worktrees {
        let Some(fork) = read(w, &["merge-base", "HEAD", base.trim()]) else {
            continue;
        };
        if let Some(names) = read(
            w,
            &["diff", "--name-only", "-z", "--no-renames", fork.trim()],
        ) {
            files.extend(
                names
                    .split('\0')
                    .filter(|n| !n.is_empty())
                    .map(String::from),
            );
        }
    }
    files
}

pub(crate) fn auto_line(on: bool) -> String {
    if on {
        "The user turned auto-advance on here: the core nudges a stalled seat, asks the user when that did not help, and tells you what waits.".into()
    } else {
        "The user turned auto-advance off here: the core no longer nudges seats or tells you what waits.".into()
    }
}

/// Why a live seat of open `task` is stalled now: (queued?, the stall's start, a plain reason). `excused`: it has a
/// done report since its last start, or an open ask in the room (read only when asked, it costs a file read).
fn stalled(
    task: &Task,
    seat: &Seat,
    f: &Facts,
    excused: &dyn Fn(&Seat, &Facts) -> bool,
    now: u64,
) -> Option<(bool, u64, String)> {
    if let Some((_, at)) = f.queued
        && now.saturating_sub(at) >= QUEUED_MS
    {
        let m = now.saturating_sub(at) / MIN;
        return Some((
            true,
            at,
            format!("a message has waited {m} min to be delivered"),
        ));
    }
    // A Reviewer that recorded its review is finished; a seat that never moved has no quiet to count.
    if f.waits || f.last == 0 || task.review.as_ref().is_some_and(|r| r.by == seat.session) {
        return None;
    }
    let quiet = now.saturating_sub(f.last);
    let limit = if f.working {
        WORKING_QUIET_MS
    } else {
        QUIET_MS
    };
    if quiet < limit || excused(seat, f) {
        return None;
    }
    Some((false, f.last, format!("quiet for {} min", quiet / MIN)))
}

/// Rules 1-3 for one open task: what to do now, and the task's record after it.
/// Rule 3: tell the lead first (`CARD_MS` after the nudge), and ask the user only if the seat stays stalled another
/// `CARD_MS` after the lead was told.
fn escalate_stall(s: &mut Stalled, done: &mut Vec<String>, acts: &mut Vec<Act>, now: u64) {
    if s.card {
        return;
    }
    match s.told {
        None if now.saturating_sub(s.at) >= CARD_MS => {
            s.told = Some(now);
            let key = format!("told:{}:{}", s.session, s.n);
            if !done.contains(&key) {
                acts.push(Act::TellLead {
                    seat: s.session.clone(),
                    name: s.name.clone(),
                    why: s.why.clone(),
                });
                done.push(key);
            }
        }
        Some(told) if now.saturating_sub(told) >= CARD_MS => {
            s.card = true;
            let key = format!("card:{}:{}", s.session, s.n);
            if !done.contains(&key) {
                acts.push(Act::Card {
                    seat: s.session.clone(),
                    name: s.name.clone(),
                    why: s.why.clone(),
                });
                done.push(key);
            }
        }
        _ => {}
    }
}

pub(crate) fn plan(
    task: &Task,
    facts: &dyn Fn(&str) -> Facts,
    excused: &dyn Fn(&Seat, &Facts) -> bool,
    now: u64,
) -> (Vec<Act>, Advance) {
    let mut adv = task.advance.clone();
    let mut acts = vec![];
    let mut removed_carded = vec![];
    adv.stalled.retain(|s| {
        let keep = task.seats.iter().any(|seat| seat.session == s.session);
        if !keep && s.card {
            removed_carded.push((s.session.clone(), s.name.clone()));
        }
        keep
    });
    for seat in &task.seats {
        let f = facts(&seat.session);
        let why = f
            .live
            .then(|| stalled(task, seat, &f, excused, now))
            .flatten();
        let was = adv.stalled.iter().position(|s| s.session == seat.session);
        let (session, name) = (seat.session.clone(), seat.name.clone());
        match (why, was) {
            (None, None) => {}
            (None, Some(i)) => {
                let gone = adv.stalled.remove(i);
                let card = gone.card && !adv.stalled.iter().any(|s| s.card);
                acts.push(Act::Moved {
                    seat: session,
                    name,
                    card,
                });
            }
            (Some((queued, n, why)), None) => {
                let key = format!("nudge:{session}:{n}");
                if !adv.done.contains(&key) {
                    acts.push(match (&f.queued, queued) {
                        (Some((row, _)), true) => Act::Resend {
                            seat: session.clone(),
                            name: name.clone(),
                            row: row.clone(),
                            why: why.clone(),
                        },
                        _ => Act::Nudge {
                            seat: session.clone(),
                            name: name.clone(),
                            minutes: now.saturating_sub(n) / MIN,
                        },
                    });
                    adv.done.push(key);
                }
                adv.stalled.push(Stalled {
                    session,
                    name,
                    why,
                    n,
                    at: now,
                    told: None,
                    card: false,
                });
            }
            (Some(_), Some(i)) => {
                escalate_stall(&mut adv.stalled[i], &mut adv.done, &mut acts, now)
            }
        }
    }
    if let Some((seat, name)) = removed_carded.into_iter().next()
        && !adv.stalled.iter().any(|s| s.card)
        && !acts
            .iter()
            .any(|a| matches!(a, Act::Moved { card: true, .. }))
    {
        acts.push(Act::Moved {
            seat,
            name,
            card: true,
        });
    }
    let extra = adv.done.len().saturating_sub(DONE_KEPT);
    adv.done.drain(..extra);
    (acts, adv)
}

/// Rule 4: the lead's one line about what waits in its open tasks; none when nothing waits.
pub(crate) fn beat(views: &[View]) -> Option<String> {
    let open = || views.iter().filter(|v| v.task.closed.is_none());
    let review = open()
        .filter(|v| v.waits.as_deref() == Some("review"))
        .count();
    let merge = open()
        .filter(|v| v.waits.as_deref() == Some("merge"))
        .count();
    let stalled: usize = open().map(|v| v.task.advance.stalled.len()).sum();
    beat_line(review, merge, stalled)
}

/// The core's auto-advance thread; it ends with the core.
pub(crate) fn spawn(
    registry: Arc<Mutex<crate::sessions::Sessions>>,
    home: PathBuf,
    stopping: Arc<AtomicBool>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    // The bots' night tidy has its own thread, started beside this one (server.rs is at its size limit).
    crate::team::tidy_spawn(registry.clone(), home.clone(), stopping.clone())?;
    std::thread::Builder::new()
        .name("advance".into())
        .spawn(move || {
            let mut beats = BTreeMap::new();
            let mut last = 0;
            let every = every_ms();
            let sleep_ms = every.min(1_000);
            while !stopping.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                let now = crate::queue::now_ms();
                if now.saturating_sub(last) < every {
                    continue;
                }
                last = now;
                let kernel = registry
                    .lock()
                    .ok()
                    .map(|s| {
                        crate::liveness::shadow::mode(
                            s.feature::<String>(crate::liveness::shadow::FEATURE)
                                .as_deref(),
                        )
                    })
                    .unwrap_or(crate::liveness::shadow::Mode::Live);
                match kernel {
                    // ORCH-2 O2-10 (Phase 2 switch): liveness.rs runs live; advance.rs Part A, heartbeat and Resend
                    // are off, and policy drives classic places too.
                    crate::liveness::shadow::Mode::Live => {
                        crate::liveness::live::pass_in_mode(&registry, &home, kernel, now);
                    }
                    // Phase 2 rollback: orch.kernel = "shadow" re-enables advance.rs beside shadow logging.
                    crate::liveness::shadow::Mode::Shadow => {
                        if let Err(e) = pass(&registry, &home, &mut beats, now) {
                            eprintln!("auto-advance: {e}");
                        }
                        crate::liveness::shadow::pass_in_mode(&registry, &home, kernel, now);
                    }
                    // orch.kernel = "off": liveness watch and policy pass disabled.
                    crate::liveness::shadow::Mode::Off => {}
                }
                // ORCH-2 O2-09 / O2-10: policy pass using the same mode read for this tick.
                crate::policy::run::pass_in_mode(&registry, &home, kernel, now);
                // Not part of auto-advance: a lead hears what a landing freed in every place (typed into its box where
                // auto-advance is on, in the room elsewhere).
                release(&registry, &home);
            }
        })
}

/// The open tasks of a lead in a place whose auto-advance is on (rule 5: off, the module does nothing there).
fn watched(ledger: &Ledger) -> Result<Vec<Task>, String> {
    let tasks: Vec<Task> = ledger
        .list()?
        .into_iter()
        .filter(|t| t.closed.is_none() && t.lead.is_some())
        .collect();
    let places: BTreeSet<PathBuf> = tasks.iter().map(|t| t.place.clone()).collect();
    // In shadow rollback mode, a place policy drives in shadow (`unattended` or custom rows) is policy's alone.
    let auto: BTreeSet<PathBuf> = places
        .into_iter()
        .filter(|p| {
            let rules = ledger.place(p);
            rules.auto && !crate::policy::drives_in_shadow(&rules)
        })
        .collect();
    Ok(tasks
        .into_iter()
        .filter(|t| auto.contains(&t.place))
        .collect())
}

/// Its worktree's REPORT.md says `STATUS: done` (`wake::status_of` reads its common forms), written since its last
/// start or prompt.
fn reported(f: &Facts) -> bool {
    crate::sessions::report_status(&f.cwd, f.since).is_some_and(|s| crate::sessions::says_done(&s))
}

/// Review NOTE: the live seats of `place` against the safety limit (`ledger::SAFETY_LIMIT`): the seats of every task
/// there, open or closed, and the tasks' leads, each once.
pub(crate) fn live_seats(
    all: &[Task],
    place: &Path,
    live: &dyn Fn(&str) -> bool,
    lead_seat: &dyn Fn(&str) -> Option<String>,
) -> usize {
    let here = || all.iter().filter(|t| t.place == place);
    here()
        .flat_map(|t| t.seats.iter().map(|s| s.session.clone()))
        .chain(here().filter_map(|t| lead_seat(t.lead.as_deref()?)))
        .filter(|s| live(s))
        .collect::<BTreeSet<_>>()
        .len()
}

/// The safety limit reached since the plan (a lost race) is no failed start: a later pass plans it again, no try.
fn limit_skips(e: String) -> String {
    match crate::ledger::at_limit(&e) {
        true => format!("skipped: {e}"),
        false => e,
    }
}

/// Review SHOULD 2: a failed Reviewer start (`counted`) is tried again on the next pass, at most `TRIES` times per
/// revision; at the last one its key stays and the user is asked once (true). A start skipped because the task is no
/// longer due counts no try.
fn start_failed(adv: &mut Advance, rev: &str, counted: bool) -> bool {
    adv.review.clear();
    let tried = format!("tried:{rev}");
    if counted {
        adv.done.push(tried.clone());
    }
    if adv.done.iter().filter(|k| **k == tried).count() >= TRIES {
        return true;
    }
    let key = format!("review:{rev}");
    adv.done.retain(|k| *k != key);
    false
}

/// What the core is about to do in a session, for `recheck`.
pub(crate) enum Step<'a> {
    /// Part B: start the Reviewer (the safety limit too).
    Start,
    /// Part B: type the started Reviewer's first prompt.
    Prompt,
    /// Part A rule 4: the heartbeat line to the lead about this task's place (and rule 3's stall line).
    Beat,
    /// A planned act; `was`: what `pass` read of its seat for the plan; `rev`: for a Close, the task's revision read
    /// again (git, so off the lock) just before the lock.
    Act {
        act: &'a Act,
        was: &'a Facts,
        rev: Option<&'a str>,
    },
}

/// Security look 3: the module's one gate. Every act that starts, closes or writes into a session runs it under the
/// registry lock immediately before it acts (`in_core`, `act`): `pass` planned from older reads, and when a fact the
/// act stands on changed since (a follow-up, auto-advance off, the task closed, the lead's token revoked), nothing is
/// done and a later pass plans again.
pub(crate) fn recheck(
    sessions: &crate::sessions::Sessions,
    task: &Task,
    lead: &str,
    step: &Step,
) -> Result<(), String> {
    let ledger = Ledger::open(sessions.home());
    let all = ledger.list()?;
    let now = all
        .iter()
        .find(|t| t.id == task.id)
        .ok_or("skipped: the task is gone")?;
    let place = ledger.place(&now.place);
    let live = |s: &str| sessions.seat_facts(s).live;
    let lead_seat = |l: &str| sessions.seat_of(l);
    let part_b = !matches!(
        step,
        Step::Beat
            | Step::Act {
                act: Act::Nudge { .. }
                    | Act::Resend { .. }
                    | Act::TellLead { .. }
                    | Act::Card { .. },
                ..
            }
    );
    let why = if now.closed.is_some() {
        "the task was closed"
    } else if !place.auto {
        "auto-advance was turned off"
    } else if part_b && !matches!(place.way.as_str(), "team" | "strict") {
        "the way of working is no longer team or strict"
    } else if now.lead != task.lead
        || now.lead.as_deref().and_then(lead_seat).as_deref() != Some(lead)
    {
        "the lead's seat is not running"
    } else if let Err(why) = sessions.core_may(lead) {
        // The core acts with the lead's authority: where its lead may not be acted for, it acts no more, for that reason.
        return Err(why);
    } else {
        match step {
            Step::Start
                if live_seats(&all, &now.place, &live, &lead_seat)
                    >= crate::ledger::SAFETY_LIMIT =>
            {
                "the place is at its safety limit of live seats"
            }
            Step::Start if !crate::ledger::blockers(now, &all).is_empty() => {
                "the task waits for another task"
            }
            Step::Act {
                act: Act::Nudge { seat, .. } | Act::TellLead { seat, .. } | Act::Card { seat, .. },
                was,
                ..
            } if moved(&sessions.seat_facts(seat), was) => "the seat moved since the plan",
            Step::Act {
                act: Act::Resend { seat, row, .. },
                ..
            } if sessions.seat_facts(seat).queued.map(|q| q.0).as_ref() != Some(row) => {
                "the message is no longer the one waiting"
            }
            Step::Act {
                act: Act::Forward { seat, rev, .. },
                ..
            } if now
                .seats
                .iter()
                .rev()
                .find(|s| s.writes)
                .map(|s| &s.session)
                != Some(seat)
                || !now
                    .review
                    .as_ref()
                    .is_some_and(|r| !r.pass && r.revision == *rev) =>
            {
                "the review changed since the plan"
            }
            Step::Act {
                act: Act::Close { seat, .. },
                rev,
                ..
            } if !now
                .review
                .as_ref()
                .is_some_and(|r| r.by == *seat && Some(r.revision.as_str()) == *rev) =>
            {
                "its verdict is not for the files as they are now"
            }
            _ => return Ok(()),
        }
    };
    Err(format!("skipped: {why}"))
}

/// A planned act, done only when `recheck` passes under the same lock right before it. A Resend the delivery checks
/// canceled adds its seat to `refused`. Owner cards (Card, Moved, Rounds) start and close nothing; `TellLead` warns
/// the lead before a stalled seat raises `Card`.
pub(crate) fn act(
    sessions: &mut crate::sessions::Sessions,
    task: &Task,
    lead: &str,
    act: &Act,
    was: &Facts,
    rev: Option<&str>,
    refused: &mut Vec<String>,
) -> Result<(), String> {
    if matches!(
        act,
        Act::Resend { .. }
            | Act::Nudge { .. }
            | Act::TellLead { .. }
            | Act::Card { .. }
            | Act::Forward { .. }
            | Act::Rounds { .. }
            | Act::Close { .. }
    ) {
        recheck(sessions, task, lead, &Step::Act { act, was, rev })?;
    }
    match act {
        Act::Resend { seat, row, .. } => match sessions.resend_queued(seat, row) {
            Ok(false) => {
                refused.push(seat.clone());
                Err("the delivery checks refused the waiting message and canceled it".into())
            }
            r => r.map(drop),
        },
        Act::Nudge { seat, minutes, .. } => sessions.core_line(seat, nudge_line(*minutes)),
        Act::TellLead { seat, name, why } => {
            let role = task
                .seats
                .iter()
                .find(|s| s.session == *seat)
                .map_or("Builder", |s| s.role.as_str());
            sessions.core_line(lead, stall_line(name, seat, &task.id, role, why))
        }
        Act::Card { seat, name, why } => {
            sessions.stall_card(
                &check_in(task, seat, name, format!("{why}, still after one nudge")),
                true,
            );
            Ok(())
        }
        Act::Moved {
            seat,
            name,
            card: true,
        } => {
            sessions.stall_card(&check_in(task, seat, name, String::new()), false);
            Ok(())
        }
        Act::Moved { .. } => Ok(()),
        Act::Forward { seat, line, .. } => sessions.core_line(seat, line.clone()),
        Act::Rounds { seat, name, .. } => {
            sessions.stall_card(
                &check_in(
                    task,
                    seat,
                    name,
                    format!("{ROUNDS} review rounds without a pass"),
                ),
                true,
            );
            Ok(())
        }
        Act::Close { seat, .. } => close_guarded(sessions, seat, was, false),
        Act::Staff { .. } => Err("a Reviewer is started by staff".into()),
    }
}

/// Part A's stall rule: the seat did nothing since `was` (no turn, no activity, no question).
fn moved(f: &Facts, was: &Facts) -> bool {
    !f.live || f.waits || f.working != was.working || f.last != was.last || f.since != was.since
}

/// The core's one close of a session (review Close, and a Reviewer whose first prompt was not typed), under the lock:
/// only a seat that did nothing since `was` and holds no input. `fresh`: nothing ever went into its input box
/// (`seat_untouched`); else a turn ended since its last input (`seat_idle`). Sessions::close stops the process and
/// drops composed text, so any doubt leaves the seat open.
fn close_guarded(
    sessions: &mut crate::sessions::Sessions,
    seat: &str,
    was: &Facts,
    fresh: bool,
) -> Result<(), String> {
    let idle = if fresh {
        sessions.seat_untouched(seat)
    } else {
        sessions.seat_idle(seat)
    };
    if moved(&sessions.seat_facts(seat), was) || !idle {
        return Err("skipped: the Reviewer has work or input since the plan".into());
    }
    sessions.close(seat, false, false).map(drop)
}

/// Security look 4: the Reviewer `staff` started whose first prompt was not typed is closed only through
/// `close_guarded`; one the user typed into or started work in since its start (`was`) stays open, and the room says
/// so.
pub(crate) fn unprompted(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    lead: &str,
    id: &str,
    was: &Facts,
) {
    let closed = registry
        .lock()
        .map_err(|_| "session registry unavailable".to_string())
        .and_then(|mut sessions| close_guarded(&mut sessions, id, was, true));
    match closed {
        Ok(()) => {}
        Err(e) if e.starts_with("skipped") => {
            let name = crate::roles::seat_name("Reviewer", &task.title);
            let line = format!("core left {name} open: it was used");
            if let Err(e) = crate::room::Log::open(home, &task.place).team(
                lead,
                line.clone(),
                team_note(&line, Some(id)),
            ) {
                eprintln!("auto-advance: room line not written: {e}");
            }
        }
        Err(e) => eprintln!("auto-advance: the unprompted Reviewer {id} was not closed: {e}"),
    }
}

/// A skipped act is planned again by a later pass: its done key goes.
fn undo(adv: &mut Advance, act: &Act) {
    match act {
        Act::Nudge { seat, .. } | Act::Resend { seat, .. } => {
            if let Some(i) = adv.stalled.iter().position(|s| s.session == *seat) {
                let key = format!("nudge:{seat}:{}", adv.stalled.remove(i).n);
                adv.done.retain(|k| *k != key);
            }
        }
        Act::TellLead { seat, .. } => {
            if let Some(s) = adv.stalled.iter_mut().find(|s| s.session == *seat) {
                s.told = None;
                let key = format!("told:{seat}:{}", s.n);
                adv.done.retain(|k| *k != key);
            }
        }
        Act::Card { seat, .. } => {
            if let Some(s) = adv.stalled.iter_mut().find(|s| s.session == *seat) {
                s.card = false;
                let key = format!("card:{seat}:{}", s.n);
                adv.done.retain(|k| *k != key);
            }
        }
        Act::Forward { rev, .. } | Act::Rounds { rev, .. } => {
            let key = format!("forward:{rev}");
            adv.done.retain(|k| *k != key);
            adv.round = adv.round.saturating_sub(1);
        }
        Act::Close { seat, .. } => {
            let key = format!("closed:{seat}");
            adv.done.retain(|k| *k != key);
        }
        _ => {}
    }
}

fn beat_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|at| now.saturating_sub(at) >= BEAT_MS)
}

/// The seats that wait for an answer to their open ask in the place's room.
fn open_asks(home: &Path, place: &Path) -> BTreeSet<String> {
    let all = crate::room::Log::open(home, place)
        .read()
        .unwrap_or_default();
    all.iter()
        .filter(|m| m.kind == crate::room::Kind::Ask && crate::sessions::open_ask(&all, m))
        .map(|m| m.from.clone())
        .collect()
}

/// One pass. `beats`: each place's last heartbeat (memory only: a restart may send one early, once).
pub(crate) fn pass(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    beats: &mut BTreeMap<PathBuf, Beat>,
    now: u64,
) -> Result<(), String> {
    let ledger = Ledger::open(home);
    let tasks = watched(&ledger)?;
    let all = ledger.list()?;
    // Under the lock: the leads' seats, what each seat does now, and (part B rule 4) each place's live seats.
    let (leads, facts, mut busy) = {
        let sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        let leads: BTreeMap<String, String> = tasks
            .iter()
            .filter_map(|t| t.lead.as_ref())
            .filter_map(|l| Some((l.clone(), sessions.seat_of(l)?)))
            .collect();
        let facts: BTreeMap<String, Facts> = tasks
            .iter()
            .flat_map(|t| &t.seats)
            .map(|s| (s.session.clone(), sessions.seat_facts(&s.session)))
            .collect();
        let live = |s: &str| sessions.seat_facts(s).live;
        let lead_seat = |l: &str| sessions.seat_of(l);
        let busy: BTreeMap<PathBuf, usize> = tasks
            .iter()
            .map(|t| {
                (
                    t.place.clone(),
                    live_seats(&all, &t.place, &live, &lead_seat),
                )
            })
            .collect();
        (leads, facts, busy)
    };
    let lead_of = |t: &Task| t.lead.as_ref().and_then(|l| leads.get(l)).cloned();
    let mut asks: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    for task in tasks.iter().filter(|t| lead_of(t).is_some()) {
        let lead = lead_of(task).unwrap_or_default();
        let asks = std::cell::RefCell::new(&mut asks);
        let excused = |seat: &Seat, f: &Facts| {
            reported(f)
                || asks
                    .borrow_mut()
                    .entry(task.place.clone())
                    .or_insert_with(|| open_asks(home, &task.place))
                    .contains(&seat.session)
        };
        let fact = |s: &str| facts.get(s).cloned().unwrap_or_default();
        let (acts, adv) = plan(task, &fact, &excused, now);
        // Part B, its git read with no lock held.
        let place = ledger.place(&task.place);
        let way = review_way(&place.way, &place.review_paths, || touched(task));
        let rev = matches!(way, "team" | "strict")
            .then(|| crate::ledger::revision_of(task))
            .flatten();
        let free = busy.get(&task.place).copied().unwrap_or(0) < crate::ledger::SAFETY_LIMIT;
        // A task that waits for another gets no Reviewer from the core.
        let (more, adv) = if crate::ledger::blockers(task, &all).is_empty() {
            review_plan(task, adv, way, rev.as_deref(), &fact, &reported, free)
        } else {
            (vec![], adv)
        };
        let acts: Vec<Act> = acts.into_iter().chain(more).collect();
        if adv != task.advance {
            ledger.set_advance(&task.id, adv.clone())?;
        }
        let saved = adv.clone();
        let mut adv = adv;
        if acts.is_empty() {
            continue;
        }
        // Security look 3: a Close stands on the verdict's revision, read again (git, so off the lock) right before it.
        let rev_now = acts
            .iter()
            .any(|a| matches!(a, Act::Close { .. }))
            .then(|| crate::ledger::revision_of(task))
            .flatten();
        let mut sessions = registry
            .lock()
            .map_err(|_| "session registry unavailable")?;
        // Seats whose waiting row the delivery checks canceled: that row stalls them no more.
        let mut refused = vec![];
        for a in &acts {
            if matches!(a, Act::Staff { .. }) {
                continue; // started below, with no lock held
            }
            let seat = act_seat_facts(a, &fact);
            match act(
                &mut sessions,
                task,
                &lead,
                a,
                &seat,
                rev_now.as_deref(),
                &mut refused,
            ) {
                Ok(()) => note(home, &task.place, &lead, a, None),
                // Nothing was done: no room line; a later pass plans it again.
                Err(e) if e.starts_with("skipped") => {
                    eprintln!("auto-advance: task {}: {e}", task.id);
                    undo(&mut adv, a);
                }
                // The room says what happened: an act that failed says so with its reason (review SHOULD 1).
                Err(e) => {
                    eprintln!("auto-advance: task {}: {e}", task.id);
                    note(home, &task.place, &lead, a, Some(&e));
                }
            }
        }
        drop(sessions);
        for act in &acts {
            let Act::Staff { rev, .. } = act else {
                continue;
            };
            match staff(registry, home, task, &lead, rev, place.way == "strict") {
                Ok((id, untrusted)) => {
                    *busy.entry(task.place.clone()).or_default() += 1;
                    adv.done.push(format!("reviewer:{id}"));
                    // The Digest's line for this task; a Reviewer of the other family takes it away again.
                    adv.untrusted = untrusted.map(|agent| (agent, now));
                    note(home, &task.place, &lead, act, None);
                }
                Err(e) => {
                    // A memory hold has its own once-per-task line (`pressure::check_once`).
                    // So does design first: it holds until the user approves.
                    if !e.strip_prefix("skipped: ").is_some_and(|e| {
                        crate::pressure::is_held(e) || e == crate::project_notes::DESIGN_HOLD
                    }) {
                        eprintln!("auto-advance: task {}: {e}", task.id);
                    }
                    if !e.starts_with("skipped") {
                        note(home, &task.place, &lead, act, Some(&e));
                    }
                    if start_failed(&mut adv, rev, !e.starts_with("skipped"))
                        && let Some(w) = task.seats.iter().rev().find(|s| s.writes)
                    {
                        let why =
                            format!("the core could not start its Reviewer {TRIES} times: {e}");
                        registry
                            .lock()
                            .map_err(|_| "session registry unavailable")?
                            .stall_card(&check_in(task, &w.session, &w.name, why), true);
                    }
                }
            }
        }
        adv.stalled.retain(|s| !refused.contains(&s.session));
        if adv != saved {
            ledger.set_advance(&task.id, adv)?;
        }
        crate::events::tasks(&task.place);
    }
    heartbeats(registry, home, &ledger, &leads, beats, tasks, now)
}

/// Rule 4's state per place: when its lead last heard a heartbeat, and which waits that one named.
#[derive(Default)]
pub(crate) struct Beat {
    /// The last try and the last line that went.
    at: u64,
    sent: u64,
    print: String,
    /// The owner already has the stall card for these waits.
    carded: bool,
}

/// Which open tasks wait for review or merge, and which seats stall (by stall count): changes when the waits do.
pub(crate) fn waiting(views: &[View]) -> String {
    let mut keys: Vec<String> = views
        .iter()
        .filter(|v| v.task.closed.is_none())
        .flat_map(|v| {
            let waits = match v.waits.as_deref() {
                Some(w @ ("review" | "merge")) => Some(format!("{}:{w}", v.task.id)),
                _ => None,
            };
            let stalled = v
                .task
                .advance
                .stalled
                .iter()
                .map(|s| format!("{}:{}:{}", v.task.id, s.session, s.n));
            waits.into_iter().chain(stalled)
        })
        .collect();
    keys.sort();
    keys.join(" ")
}

fn beat_news(last: Option<&Beat>, print: &str) -> bool {
    last.is_none_or(|b| b.print != print)
}

/// The lead heard these waits and has done nothing since, for CARD_MS: the owner gets the stall card, once.
fn lead_stuck(b: &Beat, f: &Facts, now: u64) -> bool {
    !b.carded
        && f.live
        && !f.working
        && !f.waits
        && f.last <= b.sent
        && now.saturating_sub(b.sent) >= CARD_MS
}

/// Rule 4: per place with a live lead, at most every BEAT_MS, only when something waits that the lead has not heard.
fn heartbeats(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    ledger: &Ledger,
    leads: &BTreeMap<String, String>,
    beats: &mut BTreeMap<PathBuf, Beat>,
    tasks: Vec<Task>,
    now: u64,
) -> Result<(), String> {
    let mut by_place: BTreeMap<(PathBuf, String), Vec<Task>> = BTreeMap::new();
    for t in tasks {
        if let Some(lead) = t.lead.as_ref().and_then(|l| leads.get(l)).cloned() {
            by_place.entry((t.place.clone(), lead)).or_default().push(t);
        }
    }
    for ((place, lead), tasks) in by_place {
        if !beat_due(beats.get(&place).map(|b| b.at), now) {
            continue;
        }
        // Re-read: this pass may have changed the stalled seats.
        let ids: BTreeSet<String> = tasks.iter().map(|t| t.id.clone()).collect();
        let fresh = ledger
            .list()?
            .into_iter()
            .filter(|t| ids.contains(&t.id))
            .collect();
        let views = crate::ledger::views(registry, home, fresh)?;
        let Some(line) = beat(&views) else {
            // Nothing waits: the next wait is news, even the same one again.
            if let Some(b) = beats.get_mut(&place) {
                b.print.clear();
            }
            continue;
        };
        // The same waits the lead already heard: no model turn for them again (the stall card still goes, `run`).
        let print = waiting(&views);
        if !beat_news(beats.get(&place), &print) {
            if let Some(b) = beats.get_mut(&place) {
                let mut sessions = registry
                    .lock()
                    .map_err(|_| "session registry unavailable")?;
                if lead_stuck(b, &sessions.seat_facts(&lead), now) {
                    let m = now.saturating_sub(b.sent) / MIN;
                    let why = format!(
                        "the lead has not acted on what waits for {m} min, still after the heartbeat"
                    );
                    if let Some(v) = views.iter().find(|v| v.task.closed.is_none()) {
                        sessions.stall_card(&check_in(&v.task, &lead, "Lead", why), true);
                        b.carded = true;
                    }
                }
            }
            continue;
        }
        let sent = {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            // Security look 4: the heartbeat goes through the one gate too, for any of its tasks still due.
            let due = tasks
                .iter()
                .map(|t| recheck(&sessions, t, &lead, &Step::Beat))
                .find(Result::is_ok)
                .unwrap_or_else(|| Err("skipped: no task of the place is still due".into()));
            due.and_then(|()| sessions.core_line(&lead, line.clone()))
        };
        // A skipped heartbeat waits its 10 minutes too: the log says so once then, not every pass.
        let b = beats.entry(place.clone()).or_default();
        b.at = now;
        if sent.is_ok() {
            b.sent = now;
            b.print = print;
            b.carded = false;
        }
        match sent {
            Ok(()) => {
                let said = format!("core told the lead: {line}");
                if let Err(e) = crate::room::Log::open(home, &place).team(
                    &lead,
                    said.clone(),
                    team_note(&said, None),
                ) {
                    eprintln!("auto-advance: room line not written: {e}");
                }
            }
            Err(e) => eprintln!("auto-advance: heartbeat to {lead} not sent ({e})"),
        }
    }
    Ok(())
}

/// What a closed task's waiters' lead is told: `blocker` closed; `waiters` are the open tasks that waited for it and
/// whose lead was not told yet; `line` names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Release {
    pub blocker: String,
    pub place: PathBuf,
    pub lead: String,
    pub waiters: Vec<String>,
    pub line: String,
}

/// Each closed task some open task still names in `after` and whose lead was not told (`Task.released`): one line per
/// closed task and lead, however many it frees. Every task is read: no cap on the scan. A task with no lead: nothing.
pub(crate) fn releases(all: &[Task]) -> Vec<Release> {
    let mut out = vec![];
    for a in all.iter().filter(|t| t.closed.is_some()) {
        let mut by_lead: BTreeMap<&str, Vec<&Task>> = BTreeMap::new();
        for w in all.iter().filter(|w| {
            w.closed.is_none() && w.after.contains(&a.id) && !w.released.contains(&a.id)
        }) {
            if let Some(lead) = w.lead.as_deref() {
                by_lead.entry(lead).or_default().push(w);
            }
        }
        for (lead, waiters) in by_lead {
            out.push(Release {
                blocker: a.id.clone(),
                place: a.place.clone(),
                lead: lead.into(),
                waiters: waiters.iter().map(|w| w.id.clone()).collect(),
                line: release_line(a, &waiters, all),
            });
        }
    }
    out
}

/// `"a" landed. "b" no longer waits: start it when you are ready. "d" still waits for 1 task.`, or for a task that
/// closed without landing, one sentence per waiter.
fn release_line(a: &Task, waiters: &[&Task], all: &[Task]) -> String {
    let landed = a
        .closed
        .as_ref()
        .is_some_and(|c| c.how == "merged" || c.how == "done");
    if !landed {
        let each: Vec<(&str, &str)> = waiters
            .iter()
            .map(|w| (w.title.as_str(), w.id.as_str()))
            .collect();
        return dropped_line(&a.title, &each);
    }
    let (free, still): (Vec<&&Task>, Vec<&&Task>) = waiters
        .iter()
        .partition(|w| crate::ledger::blockers(w, all).is_empty());
    let free: Vec<&str> = free.iter().map(|w| w.title.as_str()).collect();
    let still: Vec<(&str, usize)> = still
        .iter()
        .map(|w| (w.title.as_str(), crate::ledger::blockers(w, all).len()))
        .collect();
    landed_line(&a.title, &free, &still)
}

/// The lead's line for a landing: what it freed, and what still waits (with how many it still waits for). One of the
/// automatic line forms the lead's chat folds (`tests/fixtures/automatic-lines.json`).
pub(crate) fn landed_line(a: &str, free: &[&str], still: &[(&str, usize)]) -> String {
    let mut line = format!("\"{a}\" landed.");
    let names = crate::ledger::quoted(free.iter().copied());
    match free.len() {
        0 => {}
        1 => line += &format!(" {names} no longer waits: start it when you are ready."),
        _ => line += &format!(" {names} no longer wait: start them when you are ready."),
    }
    for (title, n) in still {
        let tasks = if *n == 1 { "task" } else { "tasks" };
        line += &format!(" \"{title}\" still waits for {n} {tasks}.");
    }
    line
}

/// The lead's line for a task dropped while others waited for it: each waiter (title, id) and what to do.
pub(crate) fn dropped_line(a: &str, waiters: &[(&str, &str)]) -> String {
    let each: Vec<String> = waiters
        .iter()
        .map(|(title, id)| {
            format!(
                "\"{title}\" waited for it: stop waiting (nunchiro task after {id} --none) or drop it."
            )
        })
        .collect();
    format!("\"{a}\" was dropped. {}", each.join(" "))
}

/// Tells each lead what a closed task freed (`releases`), once: the waiters are marked under the registry lock right
/// before the line, so a restart or a second caller sends nothing again. A lead whose seat is not running hears it when
/// it runs (the next pass). The line goes through the delivery queue, behind a running turn, and into the room.
pub(crate) fn release(registry: &Mutex<crate::sessions::Sessions>, home: &Path) {
    let ledger = Ledger::open(home);
    let Ok(all) = ledger.list() else { return };
    for r in releases(&all) {
        let sent = (|| -> Result<Option<(String, String)>, String> {
            let mut sessions = registry
                .lock()
                .map_err(|_| "session registry unavailable")?;
            let Some(seat) = sessions.seat_of(&r.lead) else {
                return Ok(None);
            };
            // The core types a line into the lead's box only where auto-advance is on (`core_may`); elsewhere the lead
            // hears it in the room, as it hears the user's choices for its place.
            let typed = sessions.core_may(&seat).is_ok();
            if !typed && !sessions.seat_facts(&seat).live {
                return Ok(None);
            }
            let now = ledger.mark_released(&r.blocker, &r.waiters)?;
            if now.is_empty() {
                return Ok(None);
            }
            // Another caller marked some meanwhile: the line names only the ones marked now.
            let line = if now == r.waiters {
                r.line.clone()
            } else {
                let all = ledger.list()?;
                let a = all.iter().find(|t| t.id == r.blocker).ok_or("task lost")?;
                let ws: Vec<&Task> = all.iter().filter(|t| now.contains(&t.id)).collect();
                release_line(a, &ws, &all)
            };
            if !typed {
                let note = crate::room::TeamNote {
                    what: "after".into(),
                    worktree: None,
                    name: None,
                    branch: None,
                    merged: None,
                    seat: None,
                };
                sessions.team_note(&r.place, &r.lead, None, line, note);
                crate::events::tasks(&r.place);
                return Ok(None);
            }
            sessions.core_line(&seat, line.clone())?;
            Ok(Some((seat, line)))
        })();
        match sent {
            Ok(Some((seat, line))) => {
                let said = format!("core told the lead: {line}");
                if let Err(e) = crate::room::Log::open(home, &r.place).team(
                    &seat,
                    said.clone(),
                    team_note(&said, None),
                ) {
                    eprintln!("task {}: room line not written: {e}", r.blocker);
                }
                crate::events::tasks(&r.place);
            }
            Ok(None) => {}
            Err(e) => eprintln!("task {}: its lead was not told: {e}", r.blocker),
        }
    }
}

/// Part B rule 2: one fresh Reviewer through the lead's own staffing path (`staff_plan` with its level floor, then
/// `seat_up`); `in_core` runs the steps. The started session; a seat that started but did not get its prompt is closed.
/// With it, the agent that has not been trusted in the seat's folder when the Reviewer runs on the writer's family
/// for that reason (`folder_trust::agent`).
fn staff(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    lead: &str,
    rev: &str,
    strict: bool,
) -> Result<(String, Option<String>), String> {
    let pick = crate::ledger::reviewer_kind(registry, home, task);
    if let Some((_, _, why)) = &pick {
        eprintln!("task {}: its Reviewer: {why}", task.id);
    }
    let untrusted = pick
        .as_ref()
        .and_then(|(_, _, why)| crate::folder_trust::agent(why))
        .map(String::from);
    let started = reviewer_start(
        pick,
        &mut |kind| staff_on(registry, home, task, lead, rev, strict, kind),
        &mut |line| {
            // The trust line names no task: a place's room holds it once, however many tasks and passes meet it. A
            // line the room did not take (below: a full room) is not held, so the next Reviewer start says it again;
            // a start that fails after the line was written finds it held on the next pass and says nothing twice.
            if crate::folder_trust::said(home, &task.place, &line) {
                return;
            }
            if let Err(e) = crate::room::Log::open(home, &task.place).team(
                lead,
                line.clone(),
                team_note(&line, None),
            ) {
                eprintln!("auto-advance: room line not written: {e}");
            }
        },
    );
    started.map(|id| (id, untrusted))
}

/// The Reviewer start of a family pick (`ledger::reviewer_kind`): on the picked agent; when that agent's own start
/// fails (`start` says `true`: its account, its program, its launch), at once on the writer's family with one room line
/// why, so a failing pick is never what a later pass tries again alone. A hold or a failure any family would meet (the
/// files changed, no worktree, no Builder) is returned as it is: the fallback would meet it too.
fn reviewer_start(
    pick: Option<(crate::api::AgentKind, crate::api::AgentKind, String)>,
    start: &mut dyn FnMut(Option<crate::api::AgentKind>) -> Result<String, (String, bool)>,
    say: &mut dyn FnMut(String),
) -> Result<String, String> {
    let Some((kind, same, why)) = pick else {
        return start(None).map_err(|(e, _)| e);
    };
    // The other family is signed in but has not been trusted in the seat's folder: the pick is the writer's family
    // already (nothing starts into that question), and the room hears why and how the owner trusts it.
    if let Some(line) = crate::folder_trust::line(same, &why) {
        say(line);
    }
    match start(Some(kind)) {
        Err((e, true)) if kind != same && !e.starts_with("skipped") => {
            say(format!(
                "The Reviewer on {kind:?} did not start ({e}); a fresh {same:?} session reviews instead."
            ));
            start(Some(same)).map_err(|(e, _)| e)
        }
        started => started.map_err(|(e, _)| e),
    }
}

/// One Reviewer start on `kind` (`None`: the Reviewer role's own agent). The safety limit and one writer per task
/// make it a skip that a later pass plans again, never a failed start.
fn staff_on(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    lead: &str,
    rev: &str,
    strict: bool,
    kind: Option<crate::api::AgentKind>,
) -> Result<String, (String, bool)> {
    let mut agent_failed = false;
    let on = (kind, &mut agent_failed);
    let started = staff_reviewer(registry, home, task, lead, rev, strict, on);
    started.map_err(|e| (limit_skips(e), agent_failed))
}
fn staff_reviewer(
    registry: &Mutex<crate::sessions::Sessions>,
    home: &Path,
    task: &Task,
    lead: &str,
    rev: &str,
    strict: bool,
    // The agent to start on, and where to say whether a failed start was that agent's own.
    (kind, agent_failed): (Option<crate::api::AgentKind>, &mut bool),
) -> Result<String, String> {
    // Planned for the lead whose start (`in_core`) takes its staffing note.
    let plan = crate::ledger::staff_plan(
        registry,
        home,
        task,
        "Reviewer",
        None,
        None,
        None,
        None,
        kind,
        Some(lead),
    )?;
    let crate::api::Reply::Staff {
        folder: Some(worktree),
        ..
    } = &plan
    else {
        return Err("the task has no worktree to review".into());
    };
    let builder = task
        .seats
        .iter()
        .rev()
        .find(|s| s.writes)
        .ok_or("the task has no Builder")?;
    let head = |dir: &Path| {
        crate::process::git_read(
            dir,
            &["symbolic-ref", "--quiet", "HEAD"],
            std::time::Duration::from_secs(10),
        )
        .ok()
        .and_then(|out| String::from_utf8(out).ok())
        .and_then(|s| s.trim().strip_prefix("refs/heads/").map(String::from))
    };
    let branch = head(worktree).unwrap_or_else(|| "HEAD".into());
    // shortcut: the base is the project's checked-out branch (main when it is detached); the brief names the real
    // base when it differs. Upgrade when a worktree record keeps its base.
    let base = head(&task.place).unwrap_or_else(|| "main".into());
    let prompt = review_prompt(strict, worktree, &branch, &base, builder);
    let mut started = None;
    let done = crate::ledger::seat_up(plan, Some(prompt), &mut |r| {
        let reply = match r {
            // Whose failure a start's is: the agent's own, or one the writer's family would meet too.
            crate::api::Request::Start {
                session,
                folder,
                receipt,
                ..
            } => start_step(registry, task, lead, rev, session, folder, receipt).map_err(
                |(e, mine)| {
                    *agent_failed = mine;
                    e
                },
            ),
            r => in_core(registry, task, lead, rev, r),
        };
        if let Ok(crate::api::Reply::Started { session }) = &reply {
            // What the seat looked like at its start; the cleanup closes it only while it is unchanged.
            let was = registry
                .lock()
                .map(|s| s.seat_facts(&session.id))
                .unwrap_or_default();
            started = Some((session.id.clone(), was));
        }
        reply
    });
    match (done, started) {
        (Ok((_, session, _)), _) => Ok(session.id),
        (Err(e), Some((id, was))) => {
            unprompted(registry, home, task, lead, &id, &was);
            Err(e)
        }
        (Err(e), None) => Err(e),
    }
}

/// `seat_up`'s steps as the core runs them. Review MUST 1: the start is the lead's own `task staff` start: on the lead's
/// account (`launch_as`), through `start_granted` (its account check, its seat on the task, the lead as parent), never
/// on the owner's default account. Review MUST 2: `recheck` under the lock right before the start and the prompt, the
/// revision read again (git, so off the lock) just before that lock; any change starts nothing. The level; the first
/// prompt only through `core_line`.
pub(crate) fn in_core(
    registry: &Mutex<crate::sessions::Sessions>,
    task: &Task,
    lead: &str,
    rev: &str,
    request: crate::api::Request,
) -> crate::api::Response {
    use crate::api::{Reply, Request};
    let lock = || {
        registry
            .lock()
            .map_err(|_| "session registry unavailable".to_string())
    };
    match request {
        Request::Start {
            session,
            folder,
            receipt,
            ..
        } => start_step(registry, task, lead, rev, session, folder, receipt).map_err(|(e, _)| e),
        // Ticket 1095: the Reviewer's prompt goes with the task's package and is kept as its brief.
        Request::Task {
            operation,
            id: Some(task_id),
            session: Some(seat),
            text,
            ..
        } if operation == "brief" => {
            let home = lock()?.home().to_path_buf();
            crate::ledger::Ledger::open(&home)
                .brief(&task_id, &seat, &text, crate::queue::now_ms())
                .map(|text| Reply::Text { text })
        }
        // `start_granted` recorded the seat; only its level is left.
        Request::Task {
            session: Some(id),
            level,
            ..
        } => {
            if let Some(level) = level {
                lock()?.role_seat_level(&id, level)?;
            }
            Ok(Reply::Ack)
        }
        Request::AgentPrompt { id, text } => {
            let mut sessions = lock()?;
            recheck(&sessions, task, lead, &Step::Prompt)?;
            sessions.core_line(&id, text).map(|()| Reply::Ack)
        }
        _ => Err("not a staffing step".into()),
    }
}

/// A start refusal any agent would meet: the hidden safety limit, one writer per task, a hold.
fn not_the_agents(e: &str) -> bool {
    crate::ledger::at_limit(e)
        || crate::ledger::writer_refusal(e)
        || e.starts_with("skipped")
        || crate::api::RefusalCode::parse(e).is_some()
}

/// `in_core`'s start step. The error says whether it is the agent's own (its account, its program, its launch: `true`),
/// which a Reviewer of another family falls back from, or one any family would meet (`false`: held, the task moved on,
/// the core stopping).
fn start_step(
    registry: &Mutex<crate::sessions::Sessions>,
    task: &Task,
    lead: &str,
    rev: &str,
    session: crate::api::StartSession,
    folder: Option<std::path::PathBuf>,
    receipt: Option<String>,
) -> Result<crate::api::Reply, (String, bool)> {
    let lock = || {
        registry
            .lock()
            .map_err(|_| ("session registry unavailable".to_string(), false))
    };
    let mine = |e: String| (e, true);
    let any = |e: String| (e, false);
    // Held under memory pressure as "skipped": a later pass plans it again, and no try is counted.
    // Logged once per task until it starts or the level changes: a pass retries it every 30 s.
    let who = crate::pressure::Who::Session;
    crate::pressure::check_once(&session, who, "reviewer", &task.id)
        .map_err(|e| any(format!("skipped: {e}")))?;
    // The Reviewer is started for a lead, as the lead's own start would be: a plugin's check holds.
    let home = lock()?.home().to_path_buf();
    crate::plugins::check_start(&home, crate::plugins::Asker::Agent, &session)
        .map_err(|e| any(format!("skipped: {e}")))?;
    let cap = crate::machines::admission::effective_cap(&home, None).map_err(any)?;
    let (caller, launch, token) = {
        let mut sessions = lock()?;
        recheck(&sessions, task, lead, &Step::Start).map_err(any)?;
        if let Some(ref r) = receipt
            && let Some(existing) = sessions.find_session_by_receipt(Some(lead), r)
        {
            return Ok(crate::api::Reply::Started { session: existing });
        }
        let caller = crate::grants::Caller {
            id: lead.into(),
            project: sessions.session_of(lead).map_err(any)?.project,
        };
        let token = sessions.reserve_worker_slot(cap).map_err(any)?;
        // Design first holds the start as "skipped": no try is used, and a pass after the approval starts it.
        let launch = match sessions.launch_as(Some(&caller), session, false) {
            Ok(l) => l,
            Err(e) => {
                sessions.release_worker_slot(token);
                return Err(match e == crate::project_notes::DESIGN_HOLD {
                    true => any(format!("skipped: {e}")),
                    false => mine(e),
                });
            }
        };
        (caller, launch.with_folder(folder), token)
    };
    let mut guard = crate::machines::admission::SlotGuard::new(registry, token);
    let mut launch = launch.prepare().map_err(mine)?;
    if crate::ledger::revision_of(task).as_deref() != Some(rev) {
        // Spelled as an `Err(".."` so the window's refusal ledger finds it (web/tests/core-reasons.ts).
        let changed: Result<crate::api::Reply, String> =
            Err("skipped: the files changed since the done report".into());
        return changed.map_err(any);
    }
    let mut sessions = lock()?;
    if sessions.stopped() {
        guard.cancel(&mut sessions);
        return Err(any("core is stopping".into()));
    }
    if let Err(e) = recheck(&sessions, task, lead, &Step::Start) {
        guard.cancel(&mut sessions);
        return Err(any(e));
    }
    guard.commit(&mut sessions, cap).map_err(any)?;
    // The core's own limits refuse a start whatever its agent (the safety limit, a spent day, a hold): not the agent's.
    let session = sessions
        .start_granted(&caller, &launch, false)
        .map_err(|e| {
            let mine = !not_the_agents(&e);
            (e, mine)
        })?;
    if receipt.is_some() {
        sessions.mark_started_receipt(&session.id, receipt, false);
    }
    launch.committed = true;
    Ok(crate::api::Reply::Started { session })
}

/// The stall card's own record (Ledger::Stall's card path, ticket 1004), with the reason as its error.
fn check_in(task: &Task, seat: &str, name: &str, why: String) -> crate::ledger::CheckIn {
    crate::ledger::CheckIn {
        task: task.clone(),
        session: seat.into(),
        name: name.into(),
        error: Some(why),
        cwd: None,
        since: 0,
        writes: false,
        writer_shim: None,
    }
}

/// `line` rides in `name`: the window draws an "advance" note as that line (lead.note.advance).
pub(crate) fn team_note(line: &str, seat: Option<&str>) -> crate::room::TeamNote {
    crate::room::TeamNote {
        what: "advance".into(),
        worktree: None,
        name: Some(line.into()),
        branch: None,
        merged: None,
        seat: seat.map(Into::into),
    }
}

fn act_seat_facts(act: &Act, fact: &dyn Fn(&str) -> Facts) -> Facts {
    match act {
        Act::Resend { seat, .. }
        | Act::Nudge { seat, .. }
        | Act::TellLead { seat, .. }
        | Act::Card { seat, .. }
        | Act::Close { seat, .. } => fact(seat),
        _ => Facts::default(),
    }
}

/// Rule 7: one room line per act, typed by the core, to the lead's seat.
fn note(home: &Path, place: &Path, lead: &str, act: &Act, failed: Option<&str>) {
    let seat = match act {
        Act::Resend { seat, .. }
        | Act::Nudge { seat, .. }
        | Act::TellLead { seat, .. }
        | Act::Card { seat, .. }
        | Act::Moved { seat, .. }
        | Act::Forward { seat, .. }
        | Act::Rounds { seat, .. }
        | Act::Close { seat, .. } => Some(seat.as_str()),
        Act::Staff { .. } => None,
    };
    let line = match failed {
        None => room_line(act),
        Some(e) => format!("core could not act ({}): {e}", room_line(act)),
    };
    if let Err(e) =
        crate::room::Log::open(home, place).team(lead, line.clone(), team_note(&line, seat))
    {
        eprintln!("auto-advance: room line not written: {e}");
    }
}

#[cfg(test)]
mod tests;
