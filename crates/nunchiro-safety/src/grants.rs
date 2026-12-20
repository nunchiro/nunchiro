//! Pure Launch Grants Resolver over closed facts (ADR 0003).
//!
//! Computes `(Bot [grants] intersect sealed servers) union (Project scope) union (Session-start preset)`
//! plus the separate `NativeMcp` (`inherit | off`) isolation bit and opt-in Home cloud connectors.
//! Zero I/O, `#![no_std]` + `alloc` only.
use alloc::{string::String, vec::Vec};
use core::fmt;
use nunchiro_vocab::{AgentKind, EffectiveGrants, NativeMcp};

/// Closed facts passed by `nunchiro-core` to resolve a seat's effective launch grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchGrantsInput {
    pub kind: AgentKind,
    pub home_lock: bool,
    pub is_bot: bool,
    /// `Some(true)` for private bots, `Some(false)` for non-private bots, `None` when no reach
    /// sidecar applies (non-bot seats or legacy bots without `reach.json`).
    pub bot_private: Option<bool>,
    /// Sealed MCP server names requested in `team/<bot>/grants.json`.
    pub bot_mcp: Vec<String>,
    /// Explicit native MCP policy override in `team/<bot>/grants.json`.
    pub bot_native_mcp: Option<NativeMcp>,
    /// Explicit opt-in for legacy Claude Mail/Calendar cloud connectors in `team/<bot>/grants.json`.
    pub bot_home_connectors: bool,
    /// Verified sealed MCP server names permitted for this launch scope (verified `home_only`
    /// servers for locked Home seats; verified non-`home_only` servers for non-Home seats).
    pub sealed_servers: Vec<String>,
    /// Verified project-scoped (and global) sealed own MCP servers for non-Home seats.
    pub project_servers: Vec<String>,
    /// Session-start preset MCP server names (always intersected with `sealed_servers`).
    pub session_preset_servers: Vec<String>,
    /// Verified skill names available to this seat.
    pub skills: Vec<String>,
    /// Legacy `home.connectors_off` feature setting (clamps Home connectors off when true).
    pub legacy_home_connectors_off: bool,
    /// No-owner-MCP request (`NO_MCP_ARG`, `without_owner_mcp`, side chat outside Home, etc.).
    pub request_no_mcp: bool,
    /// True only when explicit `--no-mcp` (`NO_MCP_ARG`) was passed on this launch (not internal
    /// `without_owner_mcp` for `private = false` bots or non-Home side chat).
    pub explicit_no_mcp: bool,
    /// Human-readable ACP runtime variant label for refusal diagnostics.
    pub acp_variant: String,
    /// True only when runtime isolation (`native_mcp == Off`) was behaviorally proved for this
    /// exact ACP runtime variant.
    pub acp_isolation_proved: bool,
    /// Parent seat's resolved effective grants for monotonic child attenuation (a child can never
    /// gain `home_connectors`, `native_mcp: Inherit`, or an MCP server / skill its parent lacked).
    pub parent_grants: Option<EffectiveGrants>,
}

/// Pure resolved launch grants returned by `resolve_launch_grants`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLaunchGrants {
    pub effective: EffectiveGrants,
}

/// Fail-closed refusal when the requested grants cannot be enforced by the target runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantsRefusal {
    AcpIsolationUnproved { variant: String },
    AcpNoMcpUnsupported { variant: String },
}

impl GrantsRefusal {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::AcpIsolationUnproved { .. } => "acp_isolation_unproved",
            Self::AcpNoMcpUnsupported { .. } => "acp_no_mcp_unsupported",
        }
    }
}

impl fmt::Display for GrantsRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcpIsolationUnproved { variant } => {
                if variant.is_empty() {
                    write!(
                        f,
                        "locked Home ACP seat requires native MCP isolation, which is not proved for this ACP runtime variant"
                    )
                } else {
                    write!(
                        f,
                        "locked Home ACP seat requires native MCP isolation, which is not proved for ACP runtime variant {variant}"
                    )
                }
            }
            Self::AcpNoMcpUnsupported { variant } => {
                if variant.is_empty() {
                    write!(
                        f,
                        "this ACP runtime does not support --no-mcp isolation (native MCP isolation is not proved)"
                    )
                } else {
                    write!(
                        f,
                        "ACP runtime variant {variant} does not support --no-mcp isolation (native MCP isolation is not proved)"
                    )
                }
            }
        }
    }
}

fn push_unique(out: &mut Vec<String>, name: &str) {
    if !name.is_empty() && !out.iter().any(|existing| existing == name) {
        out.push(String::from(name));
    }
}

fn is_sealed(sealed: &[String], name: &str) -> bool {
    sealed.iter().any(|s| s == name)
}

fn resolve_home_connectors(input: &LaunchGrantsInput) -> bool {
    if !input.home_lock
        || input.legacy_home_connectors_off
        || input.request_no_mcp
        || input.explicit_no_mcp
    {
        return false;
    }
    if !input.is_bot {
        return true;
    }
    if input.bot_private == Some(false) || input.bot_native_mcp == Some(NativeMcp::Off) {
        return false;
    }
    input.bot_home_connectors
}

fn resolve_native_mcp(input: &LaunchGrantsInput, home_connectors: bool) -> NativeMcp {
    let no_mcp = input.request_no_mcp || input.explicit_no_mcp;
    if input.home_lock {
        if input.legacy_home_connectors_off || no_mcp {
            return NativeMcp::Off;
        }
        if !input.is_bot {
            return NativeMcp::Inherit;
        }
        if input.bot_private == Some(false) || input.bot_native_mcp == Some(NativeMcp::Off) {
            return NativeMcp::Off;
        }
        if home_connectors || input.bot_native_mcp == Some(NativeMcp::Inherit) {
            NativeMcp::Inherit
        } else {
            NativeMcp::Off
        }
    } else if no_mcp || input.bot_native_mcp == Some(NativeMcp::Off) {
        if input.kind == AgentKind::Acp && !input.acp_isolation_proved {
            NativeMcp::Inherit
        } else {
            NativeMcp::Off
        }
    } else {
        NativeMcp::Inherit
    }
}

fn resolve_mcp_servers(input: &LaunchGrantsInput) -> Vec<String> {
    let no_mcp = input.request_no_mcp || input.explicit_no_mcp;
    let mut out = Vec::new();
    if input.home_lock {
        if input.legacy_home_connectors_off
            || no_mcp
            || (input.is_bot && input.bot_private == Some(false))
        {
            return out;
        }
        if input.is_bot {
            for name in &input.bot_mcp {
                if is_sealed(&input.sealed_servers, name) {
                    push_unique(&mut out, name);
                }
            }
        } else {
            for name in &input.sealed_servers {
                push_unique(&mut out, name);
            }
        }
        for name in &input.session_preset_servers {
            if is_sealed(&input.sealed_servers, name) {
                push_unique(&mut out, name);
            }
        }
    } else {
        if no_mcp {
            return out;
        }
        for name in &input.bot_mcp {
            if is_sealed(&input.sealed_servers, name) {
                push_unique(&mut out, name);
            }
        }
        for name in &input.project_servers {
            push_unique(&mut out, name);
        }
        for name in &input.session_preset_servers {
            if is_sealed(&input.sealed_servers, name) {
                push_unique(&mut out, name);
            }
        }
    }
    out.sort();
    out
}

/// Monotonically attenuates `child` grants so a child session can never exceed its parent's
/// resolved grants (`home_connectors`, `native_mcp`, `mcp_servers`, or `skills`).
pub fn attenuate_grants(child: &mut EffectiveGrants, parent: &EffectiveGrants) {
    child.home_connectors = child.home_connectors && parent.home_connectors;
    if parent.native_mcp == NativeMcp::Off {
        child.native_mcp = NativeMcp::Off;
    }
    child
        .mcp_servers
        .retain(|s| parent.mcp_servers.iter().any(|p| p == s));
    child
        .skills
        .retain(|s| parent.skills.iter().any(|p| p == s));
}

/// Resolves effective launch grants and enforces fail-closed ACP runtime isolation.
pub fn resolve_launch_grants(
    input: &LaunchGrantsInput,
) -> Result<ResolvedLaunchGrants, GrantsRefusal> {
    let home_connectors = resolve_home_connectors(input);
    let native_mcp = resolve_native_mcp(input, home_connectors);
    let mcp_servers = resolve_mcp_servers(input);
    let mut skills = Vec::new();
    for skill in &input.skills {
        push_unique(&mut skills, skill);
    }
    skills.sort();
    let mut effective = EffectiveGrants {
        mcp_servers,
        skills,
        native_mcp,
        home_connectors,
    };
    if let Some(parent) = &input.parent_grants {
        attenuate_grants(&mut effective, parent);
    }
    if !input.home_lock
        && input.kind == AgentKind::Acp
        && input.explicit_no_mcp
        && !input.acp_isolation_proved
    {
        return Err(GrantsRefusal::AcpNoMcpUnsupported {
            variant: input.acp_variant.clone(),
        });
    }
    if !input.home_lock && input.kind == AgentKind::Acp && !input.acp_isolation_proved {
        effective.native_mcp = NativeMcp::Inherit;
    }
    if input.home_lock
        && input.kind == AgentKind::Acp
        && effective.native_mcp == NativeMcp::Off
        && !input.acp_isolation_proved
    {
        return Err(GrantsRefusal::AcpIsolationUnproved {
            variant: input.acp_variant.clone(),
        });
    }
    Ok(ResolvedLaunchGrants { effective })
}

/// Only declared readers can participate in the meet of a non-writing seat.
pub fn meet_servers(
    seat: &crate::authority::Authority,
    bot: Option<&crate::authority::Authority>,
    requested: &[String],
    readers: impl IntoIterator<Item = String>,
) -> Result<crate::authority::Authority, crate::authority::AuthorityShort> {
    use crate::authority::{self, Allow, Authority, Need};
    let mut scope = Authority::top();
    if !seat.write || bot.is_some_and(|b| !b.write) {
        scope.mcp = Allow::only(readers);
        scope.native_mcp = NativeMcp::Off;
    }
    let need = Need {
        mcp: requested.iter().cloned().collect(),
        ..Need::default()
    };
    authority::meet(seat, &scope, &Authority::top(), bot, None, &[], &need)
}
