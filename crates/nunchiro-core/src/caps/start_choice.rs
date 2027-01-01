//! Which mode a new conversation begins in, and which modes the user can pick for it: one rule for every agent and every
//! place that starts one. It draws no conclusion for the start itself, which checks its limits again.
use crate::api::{AgentKind, CanonicalMode, PermissionChoice};
use nunchiro_safety::caps::{rank, resolve};

/// Why a mode cannot be picked for this start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    AboveGiver,
    NotOffered,
    /// `Allow Full access` is off.
    Locked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartChoice {
    /// None: the agent's own configuration decides.
    pub first: Option<CanonicalMode>,
    /// Why `first` is not the mode of the setting.
    pub lowered: Option<Why>,
    /// The five modes in their fixed order. Empty for an agent without modes, and while nobody knows its modes.
    pub rows: Vec<(CanonicalMode, Option<Why>)>,
}

/// `offered`: the modes of the agent; None for an ACP agent that has not reported them yet. `giver`: the most that the
/// chat which hands over allows.
pub fn start_choice(
    kind: AgentKind,
    setting: PermissionChoice,
    allow_full: bool,
    offered: Option<&[CanonicalMode]>,
    giver: Option<PermissionChoice>,
) -> StartChoice {
    use CanonicalMode::*;
    if offered.is_some_and(<[_]>::is_empty) {
        return StartChoice {
            first: None,
            lowered: Some(Why::NotOffered),
            rows: vec![],
        };
    }
    // The giver comes first: with two reasons, the one of the lower limit explains where the start ends up.
    let why = |mode: CanonicalMode| {
        let above = |most| rank(super::canonical::to_choice(mode)) > rank(resolve(most, None));
        if giver.is_some_and(above) {
            Some(Why::AboveGiver)
        } else if offered.is_some_and(|modes| !modes.contains(&mode)) {
            Some(Why::NotOffered)
        } else {
            (mode == FullAccess && !allow_full).then_some(Why::Locked)
        }
    };
    // Under the lock Claude and Codex do not begin in a mode of their own, which could be Full access (`apply_permission`).
    let held = setting == PermissionChoice::Own && !allow_full && kind != AgentKind::Acp;
    let want = match super::canonical::from_choice(setting) {
        None if held => Some(FullAccess),
        want => want,
    };
    // Plan is no step on the way down: it does other work.
    let steps = [FullAccess, Auto, AcceptEdits, Manual];
    let first = want.and_then(|want| {
        let mut steps = steps.into_iter().skip_while(|step| *step != want);
        steps.find(|step| why(*step).is_none())
    });
    let rows = [Manual, AcceptEdits, Plan, Auto, FullAccess];
    StartChoice {
        first,
        lowered: want.and_then(why),
        rows: match offered {
            Some(_) => rows.map(|mode| (mode, why(mode))).to_vec(),
            None => vec![],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Why::*, *};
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
}
