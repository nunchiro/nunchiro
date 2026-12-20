//! A writer never reviews its own task, also through a child it starts: a `review…` session the builder started in its
//! worktree (bot none, not writing) is its own work, while a reviewer started separately is not.
use super::*;
use crate::ledger::{Ledger, Seat};

fn seat(session: &str, writes: bool) -> Seat {
    Seat {
        session: session.into(),
        name: session.into(),
        role: if writes { "builder" } else { "reviewer" }.into(),
        writes,
        briefed: false,
        worktree: None,
        at: 1,
        bot: None,
        family: None,
        kind: None,
        follows: None,
        brief_delivery: None,
        briefed_by: None,
        keep_open: false,
        caps: None,
        route: None,
        verdict: None,
    }
}

#[test]
fn a_builders_own_review_child_is_its_own_work() {
    let home = scratch("own-review");
    let mut core = Sessions::open(&home).unwrap();
    let builder = cat_as(&mut core, &home, AgentKind::Claude);
    let child = cat_as(&mut core, &home, AgentKind::Claude);
    let grandchild = cat_as(&mut core, &home, AgentKind::Claude);
    let separate = cat_as(&mut core, &home, AgentKind::Codex);
    core.entries.get_mut(&child).unwrap().meta.parent = Some(builder.clone());
    core.entries.get_mut(&grandchild).unwrap().meta.parent = Some(child.clone());
    let (mut t, _) = Ledger::open(&home)
        .make(&home, None, "own", &[], false, 1)
        .unwrap();
    t.seats = vec![
        seat(&builder, true),
        seat(&child, false),
        seat(&grandchild, false),
        seat(&separate, false),
    ];
    assert!(
        crate::ledger::record::own_work(&t, &t.seats[1], &core),
        "the builder's child"
    );
    assert!(
        crate::ledger::record::own_work(&t, &t.seats[2], &core),
        "its child's child"
    );
    assert!(
        !crate::ledger::record::own_work(&t, &t.seats[3], &core),
        "a reviewer started separately"
    );
    let _ = fs::remove_dir_all(home);
}

/// A review child the builder bot's writer session started, then adopted by that bot's next seat (not on the task),
/// is still its own work: the walk up its starters meets a seat of a writer's bot. Another bot's child is not.
#[test]
fn a_review_child_adopted_by_the_builders_next_seat_is_its_own_work() {
    let home = scratch("own-review-adopted");
    let mut core = Sessions::open(&home).unwrap();
    let first = cat_as(&mut core, &home, AgentKind::Claude);
    let next = cat_as(&mut core, &home, AgentKind::Claude);
    let child = cat_as(&mut core, &home, AgentKind::Claude);
    let other = cat_as(&mut core, &home, AgentKind::Codex);
    let theirs = cat_as(&mut core, &home, AgentKind::Codex);
    for (id, bot) in [(&first, "mina"), (&next, "mina"), (&other, "ori")] {
        core.entries.get_mut(id).unwrap().meta.teammate = Some(bot.into());
    }
    core.entries.get_mut(&child).unwrap().meta.parent = Some(next.clone());
    core.entries.get_mut(&theirs).unwrap().meta.parent = Some(other.clone());
    let (mut t, _) = Ledger::open(&home)
        .make(&home, None, "adopted", &[], false, 1)
        .unwrap();
    let mut builder = seat(&first, true);
    builder.bot = Some("mina".into());
    t.seats = vec![builder, seat(&child, false), seat(&theirs, false)];
    assert!(
        crate::ledger::record::own_work(&t, &t.seats[1], &core),
        "adopted by the bot's next seat"
    );
    assert!(
        !crate::ledger::record::own_work(&t, &t.seats[2], &core),
        "another bot's child"
    );
    let _ = fs::remove_dir_all(home);
}
