//! Pure authority lattice for a staffed seat (ADR 0003).
//!
//! `meet` is the greatest lower bound of every authority that bounds a seat: the role's slot, the place, the
//! starter (parent), a bot worn as a hat, the seat it follows, and the ceiling of each skill it loads. A component
//! is never above any input, so no input can raise a seat. Every field is a closed value or a set of names: there
//! is no free text, so what a bot remembers or wrote about itself cannot be an input.
//!
//! Zero I/O, `#![no_std]` + `alloc` only. The core converts its own `Reach` and machine access into these types.
use alloc::{collections::BTreeSet, string::String, vec::Vec};
use nunchiro_vocab::{NativeMcp, PermissionChoice};

/// A set of allowed names. `Any` is the identity of the meet: it adds no limit of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allow<T: Ord> {
    Any,
    Only(BTreeSet<T>),
}

impl<T: Ord + Clone> Allow<T> {
    /// Allows nothing.
    pub fn none() -> Self {
        Self::Only(BTreeSet::new())
    }

    pub fn only(items: impl IntoIterator<Item = T>) -> Self {
        Self::Only(items.into_iter().collect())
    }

    pub fn allows(&self, item: &T) -> bool {
        match self {
            Self::Any => true,
            Self::Only(set) => set.contains(item),
        }
    }

    /// Set intersection, with `Any` as the identity.
    pub fn meet(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Any, x) | (x, Self::Any) => x.clone(),
            (Self::Only(a), Self::Only(b)) => Self::Only(a.intersection(b).cloned().collect()),
        }
    }

    /// `self` allows nothing that `other` does not.
    pub fn le(&self, other: &Self) -> bool {
        match (self, other) {
            (_, Self::Any) => true,
            (Self::Any, Self::Only(_)) => false,
            (Self::Only(a), Self::Only(b)) => a.is_subset(b),
        }
    }
}

/// Which browser store a seat may use. `Named` carries the core's fixed-size profile key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Web {
    #[default]
    None,
    Sealed,
    Named([u8; 8]),
    /// No store constraint. Only a ceiling, never an actual browser store.
    Any,
}

/// A seat's reach across private data, browser stores and Mac apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reach {
    pub private: bool,
    pub web: Web,
    pub hands: bool,
}

/// `None` is below every store; concrete stores are incomparable.
fn web_le(child: Web, parent: Web) -> bool {
    parent == Web::Any || child == Web::None || child == parent
}

impl Reach {
    /// No reach constraint. This ceiling is not a private data source.
    pub const TOP: Self = Self {
        private: true,
        web: Web::Any,
        hands: true,
    };

    pub fn meet(self, other: Self) -> Self {
        meet_reach([&self, &other])
    }

    /// Component-wise order: a child never exceeds its parent.
    pub fn le(self, parent: Reach) -> bool {
        (!self.private || parent.private)
            && (!self.hands || parent.hands)
            && web_le(self.web, parent.web)
    }
}

/// Conservative greatest lower bound of the reaches. Two different browser stores meet at no store. No laundering:
/// when any input was `private`, the result never keeps the sealed open-web store, also when the result itself is
/// not private.
fn meet_reach<'a>(reaches: impl IntoIterator<Item = &'a Reach>) -> Reach {
    let mut acc = Reach::TOP;
    let mut any_private = false;
    for r in reaches {
        any_private |= r.private && *r != Reach::TOP;
        acc.private &= r.private;
        acc.hands &= r.hands;
        if acc.web == Web::Any {
            acc.web = r.web;
        } else if r.web != Web::Any && acc.web != r.web {
            acc.web = Web::None;
        }
    }
    if any_private && acc.web == Web::Sealed {
        acc.web = Web::None;
    }
    acc
}

/// The highest permission a session on a linked machine may run with. Ordered: a ceiling is the smaller of two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MachineAccess {
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}

/// What a seat may do. Every field is a ceiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    pub write: bool,
    /// An unresolved `Own` counts as `Ask`.
    pub permission: PermissionChoice,
    pub reach: Reach,
    /// A machine link's ceiling. `None`: this input names no link, so it adds no limit.
    pub machine: Option<MachineAccess>,
    /// Sealed MCP server names.
    pub mcp: Allow<String>,
    pub native_mcp: NativeMcp,
    /// Skill names.
    pub skills: Allow<String>,
    /// Folder paths, compared as exact text: a folder inside an allowed one is not allowed by it.
    pub folders: Allow<String>,
}

impl Authority {
    /// The top of the lattice: the owner's own authority, before any ceiling.
    pub fn top() -> Self {
        Self {
            write: true,
            permission: PermissionChoice::FullAccess,
            reach: Reach::TOP,
            machine: None,
            mcp: Allow::Any,
            native_mcp: NativeMcp::Inherit,
            skills: Allow::Any,
            folders: Allow::Any,
        }
    }

    /// `self` is at or below `other` in every component.
    pub fn le(&self, other: &Authority) -> bool {
        let permission = crate::caps::rank(crate::caps::resolve(self.permission, None))
            <= crate::caps::rank(crate::caps::resolve(other.permission, None));
        let machine = match (self.machine, other.machine) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(b)) => a <= b,
        };
        let native = self.native_mcp == NativeMcp::Off || other.native_mcp == NativeMcp::Inherit;
        (!self.write || other.write)
            && permission
            && self.reach.le(other.reach)
            && machine
            && native
            && self.mcp.le(&other.mcp)
            && self.skills.le(&other.skills)
            && self.folders.le(&other.folders)
    }
}

/// What the role requires of the seat. A seat that cannot have all of it does not start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Need {
    pub write: bool,
    pub mcp: BTreeSet<String>,
    pub skills: BTreeSet<String>,
}

/// The meet is below what the role needs. `missing` names each short part: `write`, `mcp`, `skills`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityShort {
    pub missing: Vec<&'static str>,
}

fn meet_two(a: &Authority, b: &Authority) -> Authority {
    Authority {
        write: a.write && b.write,
        permission: crate::caps::meet(a.permission, b.permission),
        // Folded over all inputs at once by `meet`: the no-laundering rule needs every input's `private`.
        reach: a.reach,
        machine: match (a.machine, b.machine) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, None) | (None, x) => x,
        },
        mcp: a.mcp.meet(&b.mcp),
        native_mcp: if a.native_mcp == NativeMcp::Off || b.native_mcp == NativeMcp::Off {
            NativeMcp::Off
        } else {
            NativeMcp::Inherit
        },
        skills: a.skills.meet(&b.skills),
        folders: a.folders.meet(&b.folders),
    }
}

/// The seat's authority: the meet of `slot` (the role), `place`, `parent` (the starter), `bot` (a hat, as a ceiling
/// only), `prior` (the seat this one follows) and every skill ceiling. The order of the inputs never changes the
/// result. `Err` when the result is below `need`: the caller takes the next candidate, a seat never starts
/// half-equipped.
pub fn meet(
    slot: &Authority,
    place: &Authority,
    parent: &Authority,
    bot: Option<&Authority>,
    prior: Option<&Authority>,
    skill_ceilings: &[Authority],
    need: &Need,
) -> Result<Authority, AuthorityShort> {
    let inputs: Vec<&Authority> = [slot, place, parent]
        .into_iter()
        .chain(bot)
        .chain(prior)
        .chain(skill_ceilings)
        .collect();
    let mut out = meet_two(slot, slot);
    for input in &inputs[1..] {
        out = meet_two(&out, input);
    }
    out.reach = meet_reach(inputs.iter().map(|a| &a.reach));
    let mut missing = Vec::new();
    if need.write && !out.write {
        missing.push("write");
    }
    if !need.mcp.iter().all(|name| out.mcp.allows(name)) {
        missing.push("mcp");
    }
    if !need.skills.iter().all(|name| out.skills.allows(name)) {
        missing.push("skills");
    }
    if missing.is_empty() {
        Ok(out)
    } else {
        Err(AuthorityShort { missing })
    }
}
