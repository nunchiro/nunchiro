//! The sessions of a home with the task database.
use super::*;
use crate::{
    api::BoardReq,
    sessions::tests::{finish, two_shells},
};

/// With the task database board.json no longer changes: a save beside the sessions must move the key too, inside the
/// idle clock.
#[test]
fn the_board_sees_a_save_in_the_database_at_once() {
    let (mut core, home, target, _) = two_shells("dbboard");
    let seen = BoardReq::BoardSeen {
        id: target,
        completion_seq: 0,
    };
    assert!(core.handle(Request::Board(seen)).is_ok());
    let ledger = crate::ledger::Ledger::open(&home);
    ledger.make(&home, None, "Old", &[], false, 1).unwrap();
    for half in ["prepare", "finish"] {
        crate::database::move_home(&home, half).unwrap();
    }
    let _running = crate::database::start(&home).unwrap();
    let mut built = || {
        core.observe_board();
        core.snapshots.load(std::sync::atomic::Ordering::SeqCst)
    };
    let before = built();
    assert_eq!(built(), before, "nothing was saved");
    ledger.make(&home, None, "New", &[], false, 2).unwrap();
    assert_eq!(built(), before + 2, "the save was not seen");
    finish(core, home);
}
