//! ORCH-2 K3 (Phase 0b, ticket O2-03): a seat's capabilities, written by the core from the launch it builds. Never from
//! a label or a role name: a name that starts with "review" is no read-only seat (`t97`).
//!
//! A child's capabilities are the meet of its request, its parent and its place (`clamp`). An explicit request above
//! that ceiling is refused with the command that would start it, never widened or narrowed in silence. Phase 0b runs
//! this in shadow: the core staffs seats through `clamp` from the owner's root (`Caps::owner`), and a recorded seat's
//! capabilities are derived from `Seat.writes` and its place (`of_seat`). The depth fence goes live in Phase 2.
//!
//! `bypass` finds and strips the flags that turn prompts off (step 5), `own` reads an agent's own permission for `Own`
//! (step 1) and `mode` holds an in-session mode change to the same ceiling.
use crate::agent_permission::ClaudeLimits;
use crate::api::{AgentKind, PermissionChoice};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

mod bypass;
pub mod canonical;
mod mode;
mod own;
mod reach;
mod security;
mod widen;
pub use crate::api::CanonicalMode;
pub use bypass::{names_bypass, strip_bypass};
pub(crate) use canonical::check_allow_full_access_flag;
pub use canonical::{
    ALLOW_FULL_ACCESS_KEY, ALLOW_FULL_ACCESS_REFUSAL, CanonicalModeInfo, FULL_ACCESS_HOME_NOTE,
    FULL_ACCESS_SUBTITLE, RuntimeModeSpec, allow_full_access_from_features, canonical,
};
pub use mode::{
    check_acp_mode_option, check_claude_mode_switch, check_reach_change, is_acp_mode_config_id,
    ran_choice, session_ceiling,
};
pub use own::resolve_own;
pub use reach::{
    ProfileKey, REACH_KEY, Reach, ReachAsk, ReachCeiling, WebReach, clamp_reach, meet_parent_reach,
    reach_enabled, reach_le, seat_profile_binding, shared_store_key, web_le,
};
pub(crate) use reach::{check_reach_flag, reach_summary};
pub use security::{SECURITY_FLAGS, security_value_known};
pub use widen::{names_reach_widening, names_widening};

/// The `settings.json` `features` key of the depth fence. Only the owner's settings write reaches it
/// (`Sessions::quit_settings`); no session, remote caller or browser role does.
pub(crate) const DEPTH_KEY: &str = "orch.depth";
pub const DEPTH_DEFAULT: u8 = 3;
const DEPTH_RANGE: std::ops::RangeInclusive<u8> = 1..=6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Caps {
    /// False: a read-only seat.
    pub write: bool,
    /// Resolved: never `Own` once `clamp` has run.
    pub permission: PermissionChoice,
    /// 0: started by the owner; a child is its parent's plus one.
    pub depth: u8,
    /// Forced false at `Limits.depth`.
    pub spawn: bool,
    /// The owner's MCP servers are reachable (today only in Home: `NO_MCP_ARG` outside it).
    pub owner_mcp: bool,
    /// What personal data, browser store, and Mac apps this seat may reach.
    #[serde(default)]
    pub reach: Reach,
}

impl Caps {
    /// The owner's own start: the root every lineage hangs from.
    pub fn owner() -> Self {
        Self {
            write: true,
            permission: PermissionChoice::FullAccess,
            depth: 0,
            spawn: true,
            owner_mcp: true,
            reach: Reach::default(),
        }
    }
}

/// What a start asks for. A field left out inherits the meet of the parent and the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapsAsk {
    /// The agent the child runs: a value it does not offer steps down (step 6).
    pub kind: AgentKind,
    pub write: Option<bool>,
    pub permission: Option<PermissionChoice>,
    pub spawn: Option<bool>,
    pub owner_mcp: Option<bool>,
    /// What the child agent's own configuration gives for `Own` (`resolve_own`); None when the core did not read it,
    /// which counts as `Ask`.
    pub own: Option<PermissionChoice>,
    /// The same for the parent's `Own`.
    pub parent_own: Option<PermissionChoice>,
    /// The arguments the caller passed: a bypass flag among them is refused below full access (step 5).
    pub args: Vec<String>,
    /// What Claude's own settings turn off (step 6).
    pub(crate) claude: ClaudeLimits,
    /// Reach request/derivation when `life.reach` is on; None leaves `reach` as `Reach::default()`.
    pub reach: Option<ReachAsk>,
    /// Place and per-bot rules governing Reach (R4).
    pub reach_ceiling: ReachCeiling,
}

impl CapsAsk {
    pub fn new(kind: AgentKind) -> Self {
        Self {
            kind,
            write: None,
            permission: None,
            spawn: None,
            owner_mcp: None,
            own: None,
            parent_own: None,
            args: vec![],
            claude: ClaudeLimits::default(),
            reach: None,
            reach_ceiling: ReachCeiling::default(),
        }
    }
}

/// The owner's fences (K7). Read from settings; never from a session's request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub depth: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: DEPTH_DEFAULT,
        }
    }
}

impl Limits {
    /// `orch.depth` from `settings.json` `features`: one global depth for every profile. A value outside `1..=6`, or no
    /// whole number, reads as the default, so a damaged file never lifts the fence.
    pub fn from_features(features: &BTreeMap<String, Value>) -> Self {
        Self {
            depth: depth_of(features.get(DEPTH_KEY)),
        }
    }
}

fn depth_of(value: Option<&Value>) -> u8 {
    value
        .and_then(Value::as_u64)
        .and_then(|d| u8::try_from(d).ok())
        .filter(|d| DEPTH_RANGE.contains(d))
        .unwrap_or(DEPTH_DEFAULT)
}

/// Settings save for `DEPTH_KEY`: null (the default) or a whole number in `1..=6`. Refused before anything is written.
pub(crate) fn check_depth(value: &Value) -> Result<(), String> {
    match value {
        Value::Null => Ok(()),
        v if v
            .as_u64()
            .and_then(|d| u8::try_from(d).ok())
            .is_some_and(|d| DEPTH_RANGE.contains(&d)) =>
        {
            Ok(())
        }
        _ => Err(format!(
            "{DEPTH_KEY}: expected a whole number from {} to {}",
            DEPTH_RANGE.start(),
            DEPTH_RANGE.end()
        )),
    }
}

/// Why a start was refused. Each one names the next command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// An explicit request above the ceiling.
    Escalation { ceiling: String, next: String },
    /// The lineage is at the owner's depth limit.
    Depth { limit: u8 },
    /// The parent was started with no right to start seats, below the depth limit.
    Spawn,
    /// A bypass flag from the caller below full access.
    Bypass { flag: String, ceiling: String },
    /// A caller's flag that sets the permission some other way above the ceiling (`names_widening`).
    Widening { flag: String, ceiling: String },
    /// Private reach conflicts with sealed open-web reach, or a private parent requested a sealed child.
    ReachConflict { reason: String },
    /// A browser verb was called on a seat whose derived reach has no web access.
    ReachDenied,
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Escalation { .. } | Refusal::Spawn | Refusal::Widening { .. } => {
                "caps_escalation_denied"
            }
            Refusal::Depth { .. } => "depth_limit",
            Refusal::Bypass { .. } => "caps_bypass_denied",
            Refusal::ReachConflict { .. } => "reach_conflict",
            Refusal::ReachDenied => "reach_denied",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code();
        match self {
            Refusal::Escalation { ceiling, next } => {
                write!(f, "{code}: your ceiling is {ceiling}; start it with {next}")
            }
            Refusal::Depth { limit } => write!(
                f,
                "{code}: depth {limit} reached (owner limit). Finish this work in this session."
            ),
            Refusal::Spawn => write!(
                f,
                "{code}: this seat starts no seats. Finish this work in this session."
            ),
            Refusal::Bypass { flag, ceiling } => write!(
                f,
                "{code}: {flag} needs full access and your ceiling is {ceiling}; start it without that flag, with --permission {ceiling}"
            ),
            Refusal::Widening { flag, ceiling } => write!(
                f,
                "{code}: {flag} sets its own permission and your ceiling is {ceiling}; start it without that flag, with --permission {ceiling}"
            ),
            Refusal::ReachConflict { reason } => write!(f, "{code}: {reason}"),
            Refusal::ReachDenied => write!(
                f,
                "{code}: browser access is disabled for this seat (it can load a connector or server that looks private or is unknown, or a named bot profile binding is used outside Home); for open web access, start a seat with no private connectors or servers, or with --no-mcp; or run the bot in Home with a named browser profile bound in Settings > Browser"
            ),
        }
    }
}

impl From<Refusal> for String {
    fn from(r: Refusal) -> Self {
        r.to_string()
    }
}

/// The order of the resolved choices: Ask 0 < AcceptEdits 1 < Auto 2 < FullAccess 3. `Own` has no rank (None), which is
/// why `PermissionChoice` derives no `Ord`: it must be resolved first (`resolve`).
pub fn rank(p: PermissionChoice) -> Option<u8> {
    match p {
        PermissionChoice::Own => None,
        PermissionChoice::Ask => Some(0),
        PermissionChoice::AcceptEdits => Some(1),
        PermissionChoice::Auto => Some(2),
        PermissionChoice::FullAccess => Some(3),
    }
}

/// The stored name, as `--permission` takes it.
pub fn name(p: PermissionChoice) -> &'static str {
    match p {
        PermissionChoice::Own => "own",
        PermissionChoice::Ask => "ask",
        PermissionChoice::AcceptEdits => "accept-edits",
        PermissionChoice::Auto => "auto",
        PermissionChoice::FullAccess => "full-access",
    }
}

/// Step 1: `Own` becomes what the agent's own configuration gives; unread (None, or itself `Own`) is `Ask`.
pub fn resolve(p: PermissionChoice, own: Option<PermissionChoice>) -> PermissionChoice {
    match p {
        PermissionChoice::Own => own
            .filter(|o| *o != PermissionChoice::Own)
            .unwrap_or(PermissionChoice::Ask),
        p => p,
    }
}

/// Step 2: the place's ceiling from `Place.seats`. A value this build does not know is `Ask` (fail closed).
pub fn ceiling(seats: &str) -> PermissionChoice {
    match seats {
        "edits" => PermissionChoice::AcceptEdits,
        "auto" => PermissionChoice::Auto,
        _ => PermissionChoice::Ask,
    }
}

/// The narrower of two choices. An unresolved one counts as `Ask` (fail closed).
pub(crate) fn meet(a: PermissionChoice, b: PermissionChoice) -> PermissionChoice {
    let [a, b] = [a, b].map(|p| resolve(p, None));
    if rank(a) <= rank(b) { a } else { b }
}

/// Step 6: what `kind` offers. Codex has no accept-edits mode; ACP and shell starts get no permission flag of the core's,
/// so only `Ask` is claimed for them. Claude's own settings may turn auto or bypass off.
fn offers(kind: AgentKind, p: PermissionChoice, claude: ClaudeLimits) -> bool {
    use PermissionChoice::*;
    match (kind, p) {
        (_, Ask) => true,
        (AgentKind::Claude, AcceptEdits) => true,
        (AgentKind::Claude, Auto) => !claude.auto_disabled,
        (AgentKind::Claude, FullAccess) => !claude.bypass_disabled,
        (AgentKind::Codex, Auto | FullAccess) => true,
        _ => false,
    }
}

/// Step 6: the nearest value at or below `p` that `kind` offers; `Ask` when none fits. Never up.
pub(crate) fn step_down(
    kind: AgentKind,
    p: PermissionChoice,
    claude: ClaudeLimits,
) -> PermissionChoice {
    use PermissionChoice::*;
    let p = resolve(p, None);
    [FullAccess, Auto, AcceptEdits]
        .into_iter()
        .filter(|c| rank(*c) <= rank(p))
        .find(|c| offers(kind, *c, claude))
        .unwrap_or(Ask)
}

/// K3: the child's capabilities, in the order of the spec (§2.1). The depth fence comes first: a lineage at the owner's
/// limit starts nothing, whatever it asks.
pub fn clamp(
    parent: &Caps,
    place: &crate::ledger::Place,
    limits: &Limits,
    ask: &CapsAsk,
) -> Result<Caps, Refusal> {
    // A hand-built `Limits` out of range reads as the default, as a damaged settings file does.
    let limit = Some(limits.depth)
        .filter(|d| DEPTH_RANGE.contains(d))
        .unwrap_or(DEPTH_DEFAULT);
    if parent.depth >= limit {
        return Err(Refusal::Depth { limit });
    }
    if !parent.spawn {
        return Err(Refusal::Spawn);
    }
    let depth = parent.depth + 1;
    // 1. Own first, for the request and for the parent.
    let requested = ask.permission.map(|p| resolve(p, ask.own));
    let parent_permission = resolve(parent.permission, ask.parent_own);
    // 2-3. The ceiling is the meet of the parent and the place; an omitted request inherits it.
    let cap = meet(parent_permission, ceiling(&place.seats));
    // 4. An explicit request above the ceiling is refused, with the command that would start it.
    if let Some(r) = requested
        && rank(r) > rank(cap)
    {
        return Err(Refusal::Escalation {
            ceiling: name(cap).into(),
            next: format!("--permission {}", name(cap)),
        });
    }
    if ask.write == Some(true) && !parent.write {
        return Err(Refusal::Escalation {
            ceiling: "read-only".into(),
            next: "--read-only".into(),
        });
    }
    if ask.owner_mcp == Some(true) && !parent.owner_mcp {
        return Err(Refusal::Escalation {
            ceiling: "no private connectors or servers".into(),
            next: "no private connector or server".into(),
        });
    }
    // 6. A value the agent does not offer steps down, never up.
    let permission = step_down(
        ask.kind,
        requested.map_or(cap, |r| meet(r, cap)),
        ask.claude,
    );
    // 5. A caller's bypass flag is refused below full access, judged after step 6: a full-access ceiling the agent
    // does not offer (Claude with bypass turned off) holds no flag either. The core strips its own: `strip_bypass`.
    if permission != PermissionChoice::FullAccess
        && let Some(flag) = names_bypass(&ask.args)
    {
        return Err(Refusal::Bypass {
            flag,
            ceiling: name(permission).into(),
        });
    }
    // A flag that sets the permission some other way (a settings file, a profile, a mode above this one).
    if let Some(flag) = names_widening(ask.kind, permission, &ask.args) {
        return Err(Refusal::Widening {
            flag,
            ceiling: name(permission).into(),
        });
    }
    let owner_mcp = ask.owner_mcp.unwrap_or(parent.owner_mcp) && parent.owner_mcp;
    let reach = match ask.reach {
        Some(mut reach_ask) => {
            let parent_reach =
                (parent.depth > 0 || !parent.reach.is_default()).then_some(parent.reach);
            reach_ask.owner_mcp = reach_ask.owner_mcp.or(Some(owner_mcp));
            let clamped = reach::clamp_reach(parent_reach, ask.reach_ceiling, &reach_ask)?;
            if let Some(flag) = widen::names_reach_widening(ask.kind, clamped, &ask.args) {
                return Err(Refusal::Widening {
                    flag,
                    ceiling: reach::reach_summary(clamped),
                });
            }
            clamped
        }
        None => Reach::default(),
    };
    Ok(Caps {
        write: ask.write.unwrap_or(parent.write) && parent.write,
        permission,
        depth,
        spawn: ask.spawn.unwrap_or(true) && depth < limit,
        owner_mcp,
        reach,
    })
}

/// The permission arguments of a resolved choice (`agent_permission::launch_args`), with every bypass flag out below
/// full access. Claude's limits are not read here: a turned-off mode is Claude's own to refuse.
pub fn permission_args(kind: AgentKind, effective: PermissionChoice) -> Vec<String> {
    let mut args =
        crate::agent_permission::launch_args(kind, effective, &[], false, ClaudeLimits::default());
    strip_bypass(&mut args, effective);
    args
}

/// The capabilities of a seat the core staffs today (Phase 0b): a child of the owner's root under its place, asking
/// to write or not as its role says. A role that does not write asks for `Ask`, as every reader started before K3.
pub fn staffed(kind: AgentKind, writes: bool, place: &crate::ledger::Place) -> Caps {
    let ask = CapsAsk {
        write: Some(writes),
        permission: (!writes).then_some(PermissionChoice::Ask),
        // Outside Home every staffed seat starts with no MCP server of the owner's; `seat_args` adds the flag.
        owner_mcp: Some(false),
        ..CapsAsk::new(kind)
    };
    // The owner's root is at depth 0 with every capability: a child of it is never refused.
    clamp(&Caps::owner(), place, &Limits::default(), &ask).unwrap_or(Caps {
        write: false,
        permission: PermissionChoice::Ask,
        depth: 1,
        spawn: false,
        owner_mcp: false,
        reach: Reach::default(),
    })
}

/// Shadow (Phase 0b): a recorded seat's capabilities, derived from `Seat.writes` and its place, never from its name.
/// Its lineage is not recorded yet, so it reads as a child of the owner's root; its permission as its place's ceiling
/// (`Ask` for a reader); its owner MCP servers as off.
pub fn of_seat(seat: &crate::ledger::Seat, place: &crate::ledger::Place) -> Caps {
    let kind = seat.kind.unwrap_or(AgentKind::Claude);
    let place_caps = staffed(kind, seat.writes, place);
    match seat.caps {
        Some(stored) => {
            let permission = step_down(
                kind,
                meet(stored.permission, place_caps.permission),
                ClaudeLimits::default(),
            );
            let reach = if stored.reach.private && stored.reach.web == WebReach::Sealed {
                Reach {
                    web: WebReach::None,
                    ..stored.reach
                }
            } else {
                stored.reach
            };
            Caps {
                write: stored.write && place_caps.write,
                permission,
                depth: stored.depth.max(1),
                spawn: stored.spawn && place_caps.spawn,
                owner_mcp: stored.owner_mcp && place_caps.owner_mcp,
                reach,
            }
        }
        None => place_caps,
    }
}

/// Capabilities of a recorded seat honoring the `life.reach` feature flag: when off, `reach` reads as `Reach::default()`.
pub fn of_seat_with_features(
    seat: &crate::ledger::Seat,
    place: &crate::ledger::Place,
    features: &BTreeMap<String, Value>,
) -> Caps {
    let mut caps = of_seat(seat, place);
    if !reach_enabled(features) {
        caps.reach = Reach::default();
    }
    caps
}

/// The launch args `task staff` gives a role that does not write: Claude without its edit tools, first, so a launch
/// with them counts as read-only (`launched_read_only`), whatever its name says. Codex gets none: a Codex seat is
/// read-only by its role only, when the core staffed it.
/// shortcut: what a read-only seat does with its shell (Claude's, and all of a staffed Codex's) is its brief's word,
/// not enforced; upgrade to a read-only sandbox that still reaches the core when seats must be held to it (O2-08).
pub fn read_only_args(kind: AgentKind) -> Vec<String> {
    match kind {
        AgentKind::Claude => vec!["--disallowedTools".into(), CLAUDE_EDIT_TOOLS.into()],
        _ => vec![],
    }
}
const CLAUDE_EDIT_TOOLS: &str = "Edit,Write,MultiEdit,NotebookEdit";

/// Whether a launch of `kind` with `args` carries the read-only restriction (`read_only_args`) as its first two
/// arguments: later ones may be text after a `--` that Claude never reads as its options.
pub fn launched_read_only(kind: AgentKind, args: &[String]) -> bool {
    match (kind, args) {
        (AgentKind::Claude, [flag, tools, ..]) => {
            flag == "--disallowedTools"
                && CLAUDE_EDIT_TOOLS
                    .split(',')
                    .all(|t| tools.split([',', ' ']).any(|x| x.trim() == t))
        }
        // NIT-2: Codex's own sandbox (a read-only Side chat), first, and nothing later that may set it otherwise.
        (AgentKind::Codex, [flag, mode, ..]) => {
            flag == "--sandbox" && mode == "read-only" && codex_sandbox_stays_read_only(args)
        }
        _ => false,
    }
}

/// R2-MF-1: whether every word before `--` that sets Codex's sandbox sets it read-only. Codex takes the last one, in
/// any spelling (`-s v`, `-sv`, `-s=v`, `--sandbox v`, `--sandbox=v`, `-c sandbox_mode=v` and its spellings) or a
/// preset (`--full-auto`, `--yolo`, `--approve-for-me`, the bypass flag). Every one must be read-only, not only the last
/// as this reads it: a value of another flag (`-m -sread-only`) would look like a sandbox word here and not to Codex.
/// Any other word naming the sandbox, or a flag where a value belongs, counts as a writer too.
pub(crate) fn codex_sandbox_stays_read_only(args: &[String]) -> bool {
    let read_only = |v: &str| v.trim().trim_matches(['"', '\'']) == "read-only";
    let mut words = args.iter().take_while(|a| *a != "--");
    while let Some(arg) = words.next() {
        // A flag's separate value; another flag in its place reads as a writer (`""`).
        let mut next = || {
            words
                .next()
                .map_or("", |v| if v.starts_with('-') { "" } else { v })
        };
        let attached = |prefixes: &[&str]| prefixes.iter().find_map(|p| arg.strip_prefix(p));
        let value = if matches!(
            arg.as_str(),
            "--full-auto"
                | "--yolo"
                | "--approve-for-me"
                | "--dangerously-bypass-approvals-and-sandbox"
        ) {
            return false;
        } else if arg == "-s" || arg == "--sandbox" {
            Some(next())
        } else if let Some(v) = attached(&["--sandbox=", "-s=", "-s"]) {
            Some(v)
        } else if arg == "-c" || arg == "--config" {
            match next() {
                "" => Some(""),
                v => sandbox_config(v),
            }
        } else if let Some(v) = attached(&["--config=", "-c=", "-c"]) {
            sandbox_config(v)
        } else if arg.contains("sandbox") {
            return false;
        } else {
            None
        };
        if value.is_some_and(|v| !read_only(v)) {
            return false;
        }
    }
    true
}

/// The value of a `-c` override when it sets `sandbox_mode`; any other override that names the sandbox reads as a
/// writer (`Some("")`).
fn sandbox_config(v: &str) -> Option<&str> {
    match v.split_once('=') {
        Some((key, v)) if key.trim().trim_matches(['"', '\'']) == "sandbox_mode" => Some(v),
        _ if v.contains("sandbox") => Some(""),
        _ => None,
    }
}

#[cfg(test)]
mod canonical_tests;
#[cfg(test)]
mod reach_lineage_tests;
#[cfg(test)]
mod reach_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_io;
