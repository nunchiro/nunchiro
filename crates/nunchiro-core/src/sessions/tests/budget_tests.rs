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
/// card the user did not answer is spent.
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
    assert_eq!(
        budget_cards(&core, "run"),
        0,
        "the unanswered card is spent"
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
