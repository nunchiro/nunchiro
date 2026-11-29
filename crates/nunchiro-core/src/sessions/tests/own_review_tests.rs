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
