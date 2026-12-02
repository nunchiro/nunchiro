//! A goal run's budget and a place's daily budget (ledger/budget.rs) against the weekly records the core keeps: one
//! card at 80%, a clean stop at 100%, unknown usage never stops anything.
use super::*;
use crate::ledger::{Ledger, Place, goal};
use crate::usage::Limit;

const RESET: i64 = 10_000_000;

/// A core with one live agent of `kind` in a place the ledger keeps, and a goal run under way there ("Act, then
/// report") when `run` is set. `rules` sets the budgets.
fn place_core(
    name: &str,
    kind: AgentKind,
    run: bool,
    rules: impl FnOnce(&mut Place),
) -> (Sessions, PathBuf) {
    let home = fs::canonicalize(scratch(name)).unwrap();
    let mut core = Sessions::open(&home).unwrap();
    cat_as(&mut core, &home, kind);
    Ledger::open(&home)
        .set_rule(&home, |p| {
            rules(p);
            if run {
                let act = Place {
                    unattended: "act".into(),
                    ..p.clone()
                };
                p.direction = Some(goal::draft(&act, "s1", "Docs pass", &[], None, 1, &|_| 0)?);
            }
            Ok(())
        })
        .unwrap();
    (core, home)
}
fn week(used: u8) -> std::collections::BTreeMap<String, Limit> {
    [(
        crate::accounts::OWN.to_string(),
        Limit {
            left_pct: 100 - used,
            resets_at: RESET,
        },
    )]
    .into()
}
fn budget_cards(core: &Sessions, scope: &str) -> usize {
    core.queue
        .owner_items()
        .iter()
        .filter(
            |i| matches!(&i.owner, Some(queue::OwnerAsk::Budget { scope: s, .. }) if s == scope),
        )
        .count()
}

/// One card at 80% of the run's budget (25% of the week by default), once; at 100% the run stops: no new seat, and the
/// card the user did not answer is updated.
#[test]
fn a_run_gets_one_card_at_80_and_stops_at_100() {
    let (mut core, home) = place_core("budget-run", AgentKind::Claude, true, |_| {});
    let claude = crate::accounts::Agent::Claude;
    let now = 1_000;
    core.budget_check(claude, &week(30), now);
    core.budget_check(claude, &week(49), now);
    assert_eq!(budget_cards(&core, "run"), 0, "19 of 25 is under 80%");
    core.budget_check(claude, &week(50), now);
    assert_eq!(budget_cards(&core, "run"), 1, "20 of 25 is 80%");
    let card = core
        .queue
        .owner_items()
        .into_iter()
        .find_map(|i| match i.owner {
            Some(queue::OwnerAsk::Budget {
                lines, used, limit, ..
            }) => Some((lines, used, limit)),
            _ => None,
        })
        .unwrap();
    assert_eq!((card.1, card.2), (20, 25));
    assert_eq!(card.0, ["Claude · Default: 20 of 25% of its week"]);
    core.budget_check(claude, &week(52), now);
    assert_eq!(budget_cards(&core, "run"), 1, "once per run");
    let place = || Ledger::open(&home).place(&home);
    assert!(goal::seat_gate(&place(), 2).is_ok(), "under 100%");
    core.budget_check(claude, &week(55), now);
    let p = place();
    let d = p.direction.as_ref().unwrap();
    assert!(d.stopped.is_some() && d.ended.is_none(), "{d:?}");
    let used = core
        .queue
        .owner_items()
        .into_iter()
        .find_map(|i| match i.owner {
            Some(queue::OwnerAsk::Budget { used, .. }) => Some(used),
            _ => None,
        });
    assert_eq!(
        (budget_cards(&core, "run"), used),
        (1, Some(25)),
        "the unanswered card stays, updated: its yes lets the run go on"
    );
    assert!(
        goal::seat_gate(&p, 3)
            .unwrap_err()
            .contains("used its budget"),
        "no new seat"
    );
    // The day's tally counted the same 25 points of its 40: no day card.
    assert_eq!(p.day.as_ref().map(|d| d.tally.used()), Some(25));
    assert_eq!(budget_cards(&core, "day"), 0);
    fs::remove_dir_all(home).unwrap();
}

/// The day's budget gives its own card once, at 80% of 40% by default, with no goal run under way.
#[test]
fn a_day_gets_one_card_at_80() {
    let (mut core, home) = place_core("budget-day", AgentKind::Claude, false, |_| {});
    let claude = crate::accounts::Agent::Claude;
    core.budget_check(claude, &week(0), 1_000);
    core.budget_check(claude, &week(31), 1_000);
    assert_eq!(budget_cards(&core, "day"), 0);
    core.budget_check(claude, &week(32), 1_000);
    assert_eq!(budget_cards(&core, "day"), 1);
    core.queue.answer_owner(|_| true).unwrap();
    core.budget_check(claude, &week(35), 1_000);
    assert_eq!(budget_cards(&core, "day"), 0, "once per day");
    fs::remove_dir_all(home).unwrap();
}

/// An account with no weekly record (an API-key account, or none reported yet) is unknown: it never gives a card and
/// never stops the run, however small the budget.
#[test]
fn unknown_usage_never_stops_a_run() {
    let (mut core, home) = place_core("budget-unknown", AgentKind::Codex, true, |p| {
        p.run_budget = 10;
        p.day_budget = 20;
    });
    for now in [1_000, 2_000, 3_000] {
        core.budget_check(crate::accounts::Agent::Codex, &Default::default(), now);
    }
    let p = Ledger::open(&home).place(&home);
    let d = p.direction.as_ref().unwrap();
    assert!(d.stopped.is_none(), "{d:?}");
    assert_eq!(d.budget.as_ref().unwrap().unknown, ["codex:own"]);
    assert!(goal::seat_gate(&p, 4).is_ok());
    assert_eq!(core.queue.owner_items().len(), 0);
    fs::remove_dir_all(home).unwrap();
}

/// Out follows the share in force: a run stopped at its budget goes on when the user raises it, and the day's card
/// yes works once the day is out.
#[test]
fn a_raised_budget_or_the_cards_yes_lifts_the_stop() {
    let (mut core, home) = place_core("budget-raise", AgentKind::Claude, true, |_| {});
    let claude = crate::accounts::Agent::Claude;
    core.budget_check(claude, &week(0), 1_000);
    core.budget_check(claude, &week(25), 1_000);
    let place = || Ledger::open(&home).place(&home);
    assert!(place().direction.unwrap().stopped.is_some());
    Ledger::open(&home)
        .set_rule(&home, |p| crate::ledger::rule(p, "run-budget", "50", None))
        .unwrap();
    let p = place();
    assert!(
        p.direction.as_ref().unwrap().stopped.is_none(),
        "raised: it goes on"
    );
    assert!(goal::seat_gate(&p, queue::now_ms()).is_ok());
    // The day at 40% is out; its card's yes adds 10 points and lifts it.
    core.budget_check(claude, &week(40), 1_000);
    assert!(crate::ledger::budget::day_out(&place(), 1_000_000));
    let day = place().day.unwrap().date;
    Ledger::open(&home)
        .budget_answer(
            &home,
            crate::ledger::budget::Scope::Day,
            day,
            true,
            1_000_000,
        )
        .unwrap();
    assert!(!crate::ledger::budget::day_out(&place(), 1_000_000));
    fs::remove_dir_all(home).unwrap();
}

/// A day at 100% with no goal run: an agent starts no new seat in the place (the user's own starts still do), and the
/// day's card is raised again with what it used.
#[test]
fn a_spent_day_refuses_agent_seats_and_shows_its_card() {
    let (mut core, home) = place_core("budget-dayout", AgentKind::Claude, false, |p| {
        p.day_budget = 20
    });
    let claude = crate::accounts::Agent::Claude;
    core.budget_check(claude, &week(0), 1_000);
    core.budget_check(claude, &week(16), 1_000);
    assert_eq!(budget_cards(&core, "day"), 1, "80% of 20");
    core.budget_check(claude, &week(20), 1_000);
    let p = Ledger::open(&home).place(&home);
    let now = 1_000_000;
    assert_eq!(
        crate::ledger::budget::agent_gate(&p, now).unwrap_err(),
        crate::ledger::budget::DAY_OUT
    );
    assert!(goal::seat_gate(&p, now).is_ok(), "the user's own starts");
    let used = core
        .queue
        .owner_items()
        .into_iter()
        .find_map(|i| match i.owner {
            Some(queue::OwnerAsk::Budget { used, .. }) => Some(used),
            _ => None,
        });
    assert_eq!(
        (budget_cards(&core, "day"), used),
        (1, Some(20)),
        "the card again, updated"
    );
    fs::remove_dir_all(home).unwrap();
}

/// The owner reset the account's meter mid-day: the weekly reading falls from 57 to 11 and rises to 20. The day used
/// 9 points, not 43, and an agent may start a new seat; a real overspend after that still refuses one, and the room
/// line says how the figure was made.
#[test]
fn a_reset_meter_is_no_spent_day() {
    let (mut core, home) = place_core("budget-fall", AgentKind::Claude, false, |_| {});
    let claude = crate::accounts::Agent::Claude;
    for used in [57, 11, 20] {
        core.budget_check(claude, &week(used), 1_000);
    }
    let place = || Ledger::open(&home).place(&home);
    assert_eq!(place().day.unwrap().tally.used(), 9);
    assert!(crate::ledger::budget::agent_gate(&place(), 1_000_000).is_ok());
    core.budget_check(claude, &week(51), 1_000);
    assert_eq!(
        crate::ledger::budget::agent_gate(&place(), 1_000_000).unwrap_err(),
        crate::ledger::budget::DAY_OUT
    );
    let day = place().day.unwrap().tally;
    assert_eq!(
        crate::sessions::seats::out_line(
            crate::ledger::budget::Scope::Day,
            day.used(),
            40,
            &day.how(&|_| "Claude · Default".into())
        ),
        "This project used its daily budget (40 of 40% of an account's week; Claude · Default 11% → 51%): no new seat \
         an agent starts here today, and a goal run under way stops. Wrap up: let the seats finish their turn, write \
         the handoff note and the report."
    );
    fs::remove_dir_all(home).unwrap();
}

/// A yes that cannot be applied (the run it was for is over) leaves the card.
#[test]
fn a_yes_that_fails_keeps_the_card() {
    let (mut core, home) = place_core("budget-keep", AgentKind::Claude, true, |_| {});
    let item = core
        .queue
        .ask_owner(
            "user",
            queue::OwnerAsk::Budget {
                place: home.clone(),
                scope: "run".into(),
                key: 12_345,
                limit: 25,
                used: 20,
                lines: vec![],
            },
        )
        .unwrap();
    let yes = core.handle(Request::Answer {
        item,
        answer: queue::Answer::AllowOnce,
        confirmed: true,
    });
    assert!(yes.is_err(), "{yes:?}");
    assert_eq!(budget_cards(&core, "run"), 1);
    fs::remove_dir_all(home).unwrap();
}

/// A session the place's coordinator started counts for the place wherever it runs (here in another folder, on
/// another account).
#[test]
fn a_session_the_coordinator_started_counts_wherever_it_runs() {
    let (mut core, home) = place_core("budget-chain", AgentKind::Claude, false, |_| {});
    let coord = core.entries.keys().next().unwrap().clone();
    Ledger::open(&home)
        .set_rule(&home, |p| {
            p.coordinator = Some(coord.clone());
            Ok(())
        })
        .unwrap();
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let child = cat_as(&mut core, &elsewhere, AgentKind::Codex);
    let meta = &mut core.entries.get_mut(&child).unwrap().meta;
    meta.parent = Some(coord);
    meta.config_dir = Some(home.join("accounts/codex/work"));
    let weekly: std::collections::BTreeMap<String, Limit> = [(
        "work".to_string(),
        Limit {
            left_pct: 90,
            resets_at: RESET,
        },
    )]
    .into();
    core.budget_check(crate::accounts::Agent::Codex, &weekly, 1_000);
    let day = Ledger::open(&home).place(&home).day.unwrap();
    assert!(day.tally.accounts.contains_key("codex:work"), "{day:?}");
    fs::remove_dir_all(home).unwrap();
}

/// The budget card is kept through a core restart (its kind is one the queue reads).
#[test]
fn a_budget_card_survives_a_reopen() {
    let home = fs::canonicalize(scratch("budget-reopen")).unwrap();
    let card = queue::OwnerAsk::Budget {
        place: "/p".into(),
        scope: "run".into(),
        key: 5,
        limit: 25,
        used: 20,
        lines: vec!["Claude · Your own: 20 of 25% of its week".into()],
    };
    queue::Queue::open(&home)
        .unwrap()
        .ask_owner("s1", card.clone())
        .unwrap();
    let items = queue::Queue::open(&home).unwrap().owner_items();
    assert_eq!(items.len(), 1, "a core restart dropped the budget card");
    assert_eq!(items[0].owner, Some(card));
    fs::remove_dir_all(home).unwrap();
}

/// The usage check's "one at a time" flag is cleared when its thread panics, so a later tick reads again.
#[test]
fn a_panicking_usage_check_clears_its_flag() {
    static FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    let ended = std::thread::spawn(|| {
        let _busy = super::super::seats::ClearOnDrop(&FLAG);
        panic!("a usage read that failed");
    })
    .join();
    assert!(ended.is_err());
    assert!(!FLAG.load(std::sync::atomic::Ordering::SeqCst));
}
