use super::*;
use crate::schedule::{self, Outcome, Run};
use crate::team::{self, Team, Teammate};
use std::sync::{Mutex, atomic::AtomicBool};

const TASK: &str = "Review the changes";

mod change;
mod project_routes;

struct Chats {
    reg: Mutex<Sessions>,
    home: PathBuf,
    old: String,
    here: String,
    place: PathBuf,
    bot: String,
    entry: schedule::Entry,
}

fn moved(old_first: bool, both: bool, check: impl FnOnce(&Chats)) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let mut core = Sessions::open(&home).unwrap();
    let mut chat = |name: &str| {
        let place = home.join(name);
        fs::create_dir_all(&place).unwrap();
        (cat_as(&mut core, &place, AgentKind::Claude), place)
    };
    let mut a = chat("north");
    let mut b = chat("south");
    if (a.0 < b.0) != old_first {
        std::mem::swap(&mut a, &mut b);
    }
    let (old, earlier) = a;
    let (here, place) = b;
    let team = Team::open(&home);
    let mate = team
        .save(
            None,
            Teammate {
                id: String::new(),
                name: "Helper".into(),
                job: "Reviews changes.".into(),
                kind: AgentKind::Claude,
                project: Some(earlier),
                lead: true,
                effort: None,
                model: None,
                level: None,
                level_max: None,
                next_level: None,
                agent: None,
            },
        )
        .unwrap()
        .remove(0);
    let bot = mate.id.clone();
    core.entries.get_mut(&old).unwrap().meta.teammate = Some(bot.clone());
    team.save(
        Some(bot.clone()),
        Teammate {
            project: Some(place.clone()),
            ..mate
        },
    )
    .unwrap();
    if both {
        core.entries.get_mut(&here).unwrap().meta.teammate = Some(bot.clone());
    }
    assert!(!core.seat_idle(&old));
    let run = Run {
        kind: AgentKind::Claude,
        project: place.clone(),
        label: "Helper".into(),
        task: Some(TASK.into()),
        teammate: Some(bot.clone()),
        model: None,
        effort: None,
        level: None,
    };
    let entry = core
        .schedules
        .add(
            run,
            "21:00".into(),
            true,
            None,
            &Default::default(),
            0,
            &|_| 0,
        )
        .unwrap();
    let c = Chats {
        reg: Mutex::new(core),
        home,
        old,
        here,
        place,
        bot,
        entry,
    };
    let before = handed(&c.reg, &c.old);
    check(&c);
    assert_eq!(handed(&c.reg, &c.old), before);
    let _ = c.reg.into_inner().unwrap().handle(Request::Stop);
}

fn scheduled(c: &Chats) {
    let fired = schedule::fire(&c.reg, &AtomicBool::new(false), c.entry.next_ms, &|_| 0);
    assert_eq!(fired, vec![Ok(c.here.clone())]);
    assert!(handed(&c.reg, &c.here).iter().any(|s| s.contains(TASK)));
}

#[test]
fn schedule_with_the_old_chat_first() {
    moved(true, true, scheduled);
}

#[test]
fn schedule_with_the_current_chat_first() {
    moved(false, true, scheduled);
}

#[test]
fn run_now_names_both_folders_without_a_waiter() {
    moved(true, false, |c| {
        let why = schedule::run_now(&c.reg, &c.entry.id).err().unwrap();
        assert!(why.contains("north") && why.contains("south"), "{why}");
        assert!(crate::pressure::take_key(&format!("schedule:{}", c.entry.id)).is_none());
        let s = c.reg.lock().unwrap();
        assert!(s.queue.has_schedule_failed(&c.entry.id));
        let all = s.schedules.list().unwrap();
        let last = all[0].last.as_ref().unwrap();
        assert_eq!(last.result, Some(Outcome::Failed));
        let reason = last.reason.as_deref().unwrap();
        assert!(reason.contains("north") && reason.contains("south"));
    });
}

#[test]
fn retry_uses_the_current_chat() {
    moved(true, true, |c| {
        c.reg
            .lock()
            .unwrap()
            .schedule_reruns
            .push(schedule::retry_key(&c.entry.id));
        let _ = schedule::fire(&c.reg, &AtomicBool::new(false), 1, &|_| 0);
        assert!(handed(&c.reg, &c.here).iter().any(|s| s.contains(TASK)));
    });
}

#[test]
fn a_hand_over_needs_a_chat_in_the_bots_project() {
    moved(true, false, |c| {
        let hand = team::Op::BotHand {
            id: c.bot.clone(),
            worktree: c.place.clone(),
            goal: Some(TASK.into()),
        };
        assert!(team::window(&c.reg, &c.home, hand).is_err());
    });
}

#[test]
fn a_lead_wake_does_not_prompt_the_old_chat() {
    moved(true, false, |c| {
        c.reg
            .lock()
            .unwrap()
            .goal_wakes
            .push((c.bot.clone(), TASK.into()));
        team::wake_goals(&c.reg);
    });
}

#[test]
fn a_note_reaches_the_lead_in_its_place() {
    moved(true, true, |c| {
        let note = crate::room::TeamNote {
            what: "told".into(),
            worktree: None,
            name: None,
            branch: None,
            merged: None,
            seat: None,
        };
        c.reg
            .lock()
            .unwrap()
            .team_note(&c.place, &c.bot, None, TASK.into(), note);
        let messages = crate::room::Log::open(&c.home, &c.place).read().unwrap();
        assert_eq!(messages.last().unwrap().to, c.here);
    });
}
