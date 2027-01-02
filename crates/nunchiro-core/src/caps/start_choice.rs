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
