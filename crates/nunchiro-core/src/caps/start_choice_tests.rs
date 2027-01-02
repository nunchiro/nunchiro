use super::start_choice::{Why::*, start_choice};
use crate::api::{AgentKind, CanonicalMode, PermissionChoice};
use AgentKind::{Acp, Claude, Codex};
use CanonicalMode as M;
use PermissionChoice as P;

const ALL: &[M] = &[M::Manual, M::AcceptEdits, M::Plan, M::Auto, M::FullAccess];
const CODEX: &[M] = &[M::Manual, M::Plan, M::Auto, M::FullAccess];
const ASKS: &[M] = &[M::Manual, M::Plan];

#[test]
fn a_start_begins_in_the_setting_or_in_the_next_lower_mode() {
    // agent, setting, Allow Full access, offered, giver: first mode, why it is lower
    let table = [
        (
            Claude,
            P::FullAccess,
            true,
            Some(ALL),
            None,
            Some(M::FullAccess),
            None,
        ),
        (
            Claude,
            P::AcceptEdits,
            true,
            Some(ALL),
            None,
            Some(M::AcceptEdits),
            None,
        ),
        (
            Claude,
            P::FullAccess,
            false,
            Some(ALL),
            None,
            Some(M::Auto),
            Some(Locked),
        ),
        (
            Codex,
            P::AcceptEdits,
            true,
            Some(CODEX),
            None,
            Some(M::Manual),
            Some(NotOffered),
        ),
        (
            Acp,
            P::Auto,
            true,
            Some(ASKS),
            None,
            Some(M::Manual),
            Some(NotOffered),
        ),
        (
            Acp,
            P::Auto,
            true,
            Some(&[M::Plan]),
            None,
            None,
            Some(NotOffered),
        ),
        // A mode of its own.
        (Claude, P::Own, true, Some(ALL), None, None, None),
        (
            Codex,
            P::Own,
            false,
            Some(CODEX),
            None,
            Some(M::Auto),
            Some(Locked),
        ),
        (Acp, P::Own, false, Some(ALL), None, None, None),
        // No modes, and modes that nobody knows yet.
        (Acp, P::Auto, true, Some(&[]), None, None, Some(NotOffered)),
        (Acp, P::Auto, true, None, None, Some(M::Auto), None),
        (
            Acp,
            P::FullAccess,
            false,
            None,
            None,
            Some(M::Auto),
            Some(Locked),
        ),
        // A hand-off.
        (
            Claude,
            P::Ask,
            true,
            Some(ALL),
            Some(P::Auto),
            Some(M::Manual),
            None,
        ),
        (
            Codex,
            P::FullAccess,
            true,
            Some(CODEX),
            Some(P::AcceptEdits),
            Some(M::Manual),
            Some(AboveGiver),
        ),
        (
            Claude,
            P::FullAccess,
            false,
            Some(ALL),
            Some(P::Ask),
            Some(M::Manual),
            Some(AboveGiver),
        ),
        (
            Claude,
            P::FullAccess,
            false,
            Some(ALL),
            Some(P::FullAccess),
            Some(M::Auto),
            Some(Locked),
        ),
    ];
    for row in table {
        let (kind, setting, allow, offered, giver, first, lowered) = row;
        let got = start_choice(kind, setting, allow, offered, giver);
        assert_eq!((got.first, got.lowered), (first, lowered), "{row:?}");
        let known = offered.is_some_and(|modes| !modes.is_empty());
        assert_eq!(got.rows.len(), if known { 5 } else { 0 }, "{row:?}");
    }
}

#[test]
fn each_row_names_why_it_cannot_be_picked() {
    let rows = |offered, allow, giver| {
        let got = start_choice(Codex, P::Ask, allow, Some(offered), giver);
        assert!(got.rows.iter().map(|(mode, _)| mode).eq(ALL));
        got.rows.into_iter().map(|(_, why)| why).collect::<Vec<_>>()
    };
    assert_eq!(rows(ALL, true, None), [None; 5]);
    let no_edits = Some(NotOffered);
    assert_eq!(
        rows(CODEX, false, None),
        [None, no_edits, None, None, Some(Locked)]
    );
    let above = Some(AboveGiver);
    // Plan is not above a chat in Manual.
    assert_eq!(
        rows(CODEX, false, Some(P::Ask)),
        [None, above, None, above, above]
    );
}
