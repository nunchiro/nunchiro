//! Reach lattice for seat capabilities: private personal data, browser store isolation, and Mac app hands.
use super::Refusal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Window-only `settings.json` `features` flag controlling Reach derivation and enforcement. Off by default: only an
/// explicit `"on"` turns it on. When on, a seat that can load a private-looking or unknown connector or server gets no
/// open web.
pub const REACH_KEY: &str = "life.reach";

const BUILT_IN_PROFILE: &str = "default";
const OWNER_PROFILE: &str = "you";

/// The key a seat's record names when its agent browser is the legacy shared store, which holds the owner's logins
/// (`browser.agent_default` is `"built-in"`). No named profile can have it: `"default"` is not a valid named id.
pub fn shared_store_key() -> ProfileKey {
    ProfileKey::from_id(BUILT_IN_PROFILE)
}
const PROFILE_ID_MAX: usize = 32;
/// Matches the app's `PROFILES_MAX - 1` (1 built-in + 15 named profiles).
const NAMED_PROFILES_MAX: usize = 15;

/// Fixed-size deterministic key for an owner-defined browser profile id (SHA-256 prefix), keeping `Reach` and `Caps`
/// `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProfileKey(pub [u8; 8]);

impl ProfileKey {
    /// Deterministic 8-byte key derived from the SHA-256 digest of `id`.
    pub fn from_id(id: &str) -> Self {
        let digest = Sha256::digest(id.as_bytes());
        let mut out = [0u8; 8];
        out.copy_from_slice(&digest[..8]);
        Self(out)
    }
}

/// Which browser store a seat may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub enum WebReach {
    #[default]
    None,
    Sealed,
    Named(ProfileKey),
}

/// Observable reach of a seat across private data, browser web stores, and allowlisted Mac apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct Reach {
    pub private: bool,
    pub web: WebReach,
    pub hands: bool,
}

impl Reach {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Place-level and per-bot owner rules governing what `Reach` a seat may hold (the place ceiling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReachCeiling {
    /// True when the seat runs in Home (`Team::home()`).
    pub is_home: bool,
    /// Explicit owner project rule permitting `private` outside Home.
    pub allow_private: bool,
    /// Explicit owner project rule permitting `WebReach::Named(_)` outside Home.
    pub allow_named_web: bool,
    /// Explicit per-bot owner rule permitting `hands`.
    pub allow_hands: bool,
}

impl ReachCeiling {
    pub fn home() -> Self {
        Self {
            is_home: true,
            ..Self::default()
        }
    }

    pub fn may_private(&self) -> bool {
        self.is_home || self.allow_private
    }

    pub fn may_named_web(&self) -> bool {
        self.is_home || self.allow_named_web
    }

    pub fn may_hands(&self) -> bool {
        self.allow_hands
    }
}

/// What a start asks for in the Reach lattice. `Some(...)` is an explicit request; `None` is derived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReachAsk {
    pub private: Option<bool>,
    pub web: Option<WebReach>,
    pub hands: Option<bool>,
    pub binding: Option<ProfileKey>,
    pub owner_mcp: Option<bool>,
}

impl ReachAsk {
    /// An explicit request for an exact `Reach` value (used for in-session checks and explicit start requests).
    pub fn exact(reach: Reach) -> Self {
        Self {
            private: Some(reach.private),
            web: Some(reach.web),
            hands: Some(reach.hands),
            binding: None,
            owner_mcp: Some(reach.private),
        }
    }
}

/// Partial order on `WebReach`: `None` is below everything; non-`None` requires exact equality.
pub fn web_le(child: WebReach, parent: WebReach) -> bool {
    // The shared store is the open web plus the owner's logins, so the sealed browser is below it.
    child == WebReach::None
        || child == parent
        || (child == WebReach::Sealed && parent == WebReach::Named(shared_store_key()))
}

/// Partial order on `Reach`: component-wise monotonicity (a child never exceeds its parent).
pub fn reach_le(child: Reach, parent: Reach) -> bool {
    (!child.private || parent.private)
        && (!child.hands || parent.hands)
        && web_le(child.web, parent.web)
}

/// Conservative greatest lower bound across parent and prior-run `Reach` records.
/// Preserves component-wise monotonicity (`meet <= r` for every `r`) and no-laundering
/// (if any input was `private`, `web` can never remain `WebReach::Sealed`).
pub fn meet_parent_reach(reaches: impl IntoIterator<Item = Reach>) -> Option<Reach> {
    let mut iter = reaches.into_iter();
    let first = iter.next()?;
    let mut any_private = first.private;
    let mut acc = first;
    for r in iter {
        any_private |= r.private;
        acc.private &= r.private;
        acc.hands &= r.hands;
        if acc.web != r.web {
            acc.web = WebReach::None;
        }
    }
    if any_private && acc.web == WebReach::Sealed {
        acc.web = WebReach::None;
    }
    Some(acc)
}

/// Off by default: only an explicit `"on"` turns reach on (absent, `null`, `"off"` or a damaged value is off).
pub fn reach_enabled(features: &BTreeMap<String, Value>) -> bool {
    features.get(REACH_KEY).and_then(Value::as_str) == Some("on")
}

/// Settings save check for `life.reach`: `null` (default `"off"`), `"off"`, or `"on"`. Refused fail-closed otherwise.
pub(crate) fn check_reach_flag(value: &Value) -> Result<(), String> {
    match value {
        Value::Null => Ok(()),
        Value::String(s) if matches!(s.as_str(), "off" | "on") => Ok(()),
        _ => Err(format!("{REACH_KEY}: expected \"off\" or \"on\"")),
    }
}

fn valid_named_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= PROFILE_ID_MAX
        && id != BUILT_IN_PROFILE
        && id != OWNER_PROFILE
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Resolves a seat's named browser profile binding from `settings.json` `features`, if any.
/// Matches the app's profile list cap (15 named profiles, deduplicated) and first-row precedence for
/// `browser.space_profiles`. An explicit space or bot row never falls through to `browser.profiles.default` when it
/// names `"default"`, `""`, or a deleted profile, and a `private` seat never falls back to global `default`.
/// Bot bindings in `browser.bot_profiles` are honored only while `browser.agent_default` is `"sealed"` and `epoch > 0`.
pub fn seat_profile_binding(
    features: &BTreeMap<String, Value>,
    session_id: Option<&str>,
    bot_id: Option<&str>,
    is_private: bool,
) -> Option<ProfileKey> {
    let profiles = features.get("browser.profiles")?;
    let mut known: Vec<&str> = Vec::new();
    for row in profiles
        .get("list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !valid_named_profile_id(id) || known.contains(&id) {
            continue;
        }
        if known.len() >= NAMED_PROFILES_MAX {
            break;
        }
        known.push(id);
    }
    if known.is_empty() {
        return None;
    }
    let is_known = |id: &str| valid_named_profile_id(id) && known.contains(&id);

    if let Some(sid) = session_id
        && let Some(pick) = features
            .get("browser.space_profiles")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find_map(|row| {
                let arr = row.as_array()?;
                (arr.first()?.as_str()? == sid)
                    .then(|| arr.get(1)?.as_str())
                    .flatten()
            })
    {
        return is_known(pick).then(|| ProfileKey::from_id(pick));
    }

    if let Some(bid) = bot_id
        && features
            .get(crate::browser::BOT_PROFILES_KEY)
            .and_then(Value::as_object)
            .is_some_and(|map| map.contains_key(bid))
    {
        return crate::browser::active_bot_profile_ref(features, bid)
            .map(|r| ProfileKey::from_id(&r.id));
    }

    if is_private {
        return None;
    }

    profiles
        .get("default")
        .and_then(Value::as_str)
        .filter(|id| is_known(id))
        .map(ProfileKey::from_id)
}

/// Monotonic Reach clamp: no private seat with the open web, no child above its parent, no laundering through a
/// child, the place ceiling, and the legal default.
pub fn clamp_reach(
    parent: Option<Reach>,
    ceiling: ReachCeiling,
    ask: &ReachAsk,
) -> Result<Reach, Refusal> {
    // No laundering: a private parent never spawns a Sealed open-web child, even when child.private == false.
    if parent.is_some_and(|p| p.private) && ask.web == Some(WebReach::Sealed) {
        return Err(Refusal::ReachConflict {
            reason: "a private parent cannot start a sealed open-web child".into(),
        });
    }
    // No private seat with the open web: explicit private + Sealed is always refused with `reach_conflict`.
    if ask.private == Some(true) && ask.web == Some(WebReach::Sealed) {
        return Err(Refusal::ReachConflict {
            reason: "private reach conflicts with sealed open-web reach; bind a named browser profile or start a separate research seat".into(),
        });
    }
    let private = resolve_private(parent, ceiling, ask)?;
    let hands = resolve_hands(parent, ceiling, ask)?;
    let web = resolve_web(parent, ceiling, ask, private)?;
    Ok(Reach {
        private,
        web,
        hands,
    })
}

fn resolve_private(
    parent: Option<Reach>,
    ceiling: ReachCeiling,
    ask: &ReachAsk,
) -> Result<bool, Refusal> {
    let place_private = ceiling.may_private();
    match ask.private {
        Some(true) => {
            if parent.is_some_and(|p| !p.private) {
                return Err(Refusal::Escalation {
                    ceiling: "no private reach".into(),
                    next: "no private reach".into(),
                });
            }
            if !place_private {
                return Err(Refusal::Escalation {
                    ceiling: "no private reach in this place".into(),
                    next: "run in Home or add an owner project rule".into(),
                });
            }
            Ok(true)
        }
        Some(false) => Ok(false),
        None => {
            let owner_mcp = ask.owner_mcp.unwrap_or(false);
            if owner_mcp && parent.is_some_and(|p| !p.private) {
                return Err(Refusal::Escalation {
                    ceiling: "no private reach".into(),
                    next: "no private connector or server".into(),
                });
            }
            // Truthful capability derivation: if owner MCP servers are actually mounted on this
            // launch, never silently relabel the seat `private = false` (which would permit
            // `WebReach::Sealed`, a private seat with the open web). Legal default yields `web = None` instead.
            Ok(owner_mcp)
        }
    }
}

fn resolve_hands(
    parent: Option<Reach>,
    ceiling: ReachCeiling,
    ask: &ReachAsk,
) -> Result<bool, Refusal> {
    match ask.hands {
        Some(true) => {
            if parent.is_some_and(|p| !p.hands) {
                return Err(Refusal::Escalation {
                    ceiling: "no hands reach".into(),
                    next: "no hands reach".into(),
                });
            }
            if !ceiling.may_hands() {
                return Err(Refusal::Escalation {
                    ceiling: "no hands rule for this bot".into(),
                    next: "no hands reach".into(),
                });
            }
            Ok(true)
        }
        Some(false) | None => Ok(false),
    }
}

fn resolve_web(
    parent: Option<Reach>,
    ceiling: ReachCeiling,
    ask: &ReachAsk,
    private: bool,
) -> Result<WebReach, Refusal> {
    let may_named = ceiling.may_named_web();
    if let Some(requested) = ask.web {
        // The no-private-open-web rule also catches derived private + explicit Sealed.
        if private && requested == WebReach::Sealed {
            return Err(Refusal::ReachConflict {
                reason: "private reach conflicts with sealed open-web reach; bind a named browser profile or start a separate research seat".into(),
            });
        }
        // A child's web must be None or not above its parent's web.
        if let Some(p) = parent
            && !web_le(requested, p.web)
        {
            return Err(Refusal::Escalation {
                ceiling: format!("web reach {}", web_name(p.web)),
                next: format!("web reach {}", web_name(p.web)),
            });
        }
        // The place ceiling: Named(p) requires Home or an explicit owner project rule.
        if matches!(requested, WebReach::Named(_)) && !may_named {
            return Err(Refusal::Escalation {
                ceiling: "no named browser profile in this place".into(),
                next: "run in Home or add an owner project rule".into(),
            });
        }
        return Ok(requested);
    }

    // Legal default derivation (no start is bricked).
    Ok(match parent {
        Some(p) => match ask.binding {
            Some(k) if web_le(WebReach::Named(k), p.web) && may_named => WebReach::Named(k),
            Some(_) => WebReach::None,
            None => match p.web {
                WebReach::None => WebReach::None,
                WebReach::Sealed if private || p.private => WebReach::None,
                WebReach::Sealed => WebReach::Sealed,
                // The shared store passes down only as the start's own binding (while the owner keeps it); without it
                // a child gets the sealed browser.
                WebReach::Named(k) if k == shared_store_key() => {
                    if private || p.private {
                        WebReach::None
                    } else {
                        WebReach::Sealed
                    }
                }
                WebReach::Named(k) if may_named => WebReach::Named(k),
                WebReach::Named(_) => WebReach::None,
            },
        },
        None => match ask.binding {
            Some(k) if may_named => WebReach::Named(k),
            Some(_) => WebReach::None,
            None if private => WebReach::None,
            None => WebReach::Sealed,
        },
    })
}

pub(crate) fn reach_summary(reach: Reach) -> String {
    format!(
        "reach(private={}, web={}, hands={})",
        reach.private,
        web_name(reach.web),
        reach.hands
    )
}

fn web_name(web: WebReach) -> &'static str {
    match web {
        WebReach::None => "none",
        WebReach::Sealed => "sealed",
        WebReach::Named(k) if k == shared_store_key() => "shared",
        WebReach::Named(_) => "named",
    }
}
