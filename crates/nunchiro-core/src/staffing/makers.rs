//! Closed tables about models: who trained the one a seat runs (its maker), which quota windows bind it, the level
//! cell a pinned model sits in, and how much of a pool one running seat is counted to hold. Pure: no I/O, no clock.
use crate::team::Level;
use nunchiro_vocab::{Harness, Maker, PoolId};

pub const ANTHROPIC: &str = "anthropic";
pub const OPENAI: &str = "openai";
pub const GOOGLE: &str = "google";
pub const XAI: &str = "xai";
/// The one pool that serves many makers: the model's own slug names the vendor.
pub const OPENROUTER: &str = "openrouter";
const ANTIGRAVITY: &str = "acp:antigravity";
const VENDOR_MAX: usize = 32;

fn known(word: &str) -> Maker {
    Maker(word.to_string())
}

/// A vendor word as a maker: the four known ones by name, another as `other:<vendor>`. A word of another shape
/// names no maker.
fn vendor(word: &str) -> Maker {
    let plain = !word.is_empty()
        && word.len() <= VENDOR_MAX
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    match word {
        ANTHROPIC | OPENAI | GOOGLE | XAI => known(word),
        "x-ai" => known(XAI),
        // A router is not a maker: `openrouter/auto` may run any vendor's model.
        OPENROUTER | "unknown" => Maker::unknown(),
        _ if plain => Maker(format!("other:{word}")),
        _ => Maker::unknown(),
    }
}

/// An orchestrator of Antigravity may route to another vendor's model.
pub(super) fn orchestrator(model: &str) -> bool {
    model.starts_with("gemini-pro-orchestrator")
}

/// A model id Antigravity reports, to its maker. An orchestrator names none.
fn antigravity(model: &str) -> Maker {
    if orchestrator(model) {
        Maker::unknown()
    } else if model.starts_with("gemini-") {
        known(GOOGLE)
    } else if model.starts_with("claude-") {
        known(ANTHROPIC)
    } else if model.starts_with("gpt-") {
        known(OPENAI)
    } else {
        Maker::unknown()
    }
}

/// Who trained the model a seat on `harness` and `pool` runs. A closed table: anything it does not name is
/// `unknown`, which neither equals nor differs from another maker. `declared` is the maker word the owner typed for
/// an ACP agent, used only for an agent this table has no rule for.
pub fn maker_of(
    harness: &Harness,
    model: Option<&str>,
    pool: &PoolId,
    declared: Option<&str>,
) -> Maker {
    if pool.as_str().starts_with("openrouter:") {
        use crate::providers::openrouter::{maker_from_slug, valid_seat_model};
        return match model
            .filter(|m| valid_seat_model(m))
            .map(maker_from_slug)
            .as_deref()
        {
            Some(word @ (ANTHROPIC | OPENAI | GOOGLE | XAI)) => known(word),
            _ => Maker::unknown(),
        };
    }
    if pool.as_str() == OPENROUTER {
        return match model.and_then(|slug| slug.split_once('/')) {
            Some((prefix, name)) if !name.is_empty() => vendor(prefix),
            _ => Maker::unknown(),
        };
    }
    match harness.as_str() {
        "claude" if pool.as_str().starts_with("claude:") => known(ANTHROPIC),
        "codex" if pool.as_str().starts_with("codex:") => known(OPENAI),
        ANTIGRAVITY if pool.as_str() == ANTIGRAVITY => {
            model.map_or_else(Maker::unknown, antigravity)
        }
        acp if acp.starts_with("acp:") && pool.as_str() == acp => {
            declared.map_or_else(Maker::unknown, vendor)
        }
        _ => Maker::unknown(),
    }
}

/// The model family a model name belongs to, where a quota window can be named after one.
pub fn family_of(model: &str) -> Option<&'static str> {
    ["opus", "sonnet", "haiku"]
        .into_iter()
        .find(|family| model.contains(family))
}

/// Whether the quota window `key` limits a seat that runs `model`. `session` and `weekly` bind every model. An
/// Antigravity bucket binds its own group. Another window binds the family its key names. With no model named (the
/// agent picks), every window binds: the pick could be any of them.
pub fn binds(key: &str, model: Option<&str>) -> bool {
    if matches!(key, "session" | "weekly") {
        return true;
    }
    let Some(model) = model else {
        return true;
    };
    if key.starts_with("gemini-") {
        return antigravity(model).as_str() == GOOGLE || model.starts_with("gemini-");
    }
    if key.starts_with("3p-") {
        return model.starts_with("claude-") || model.starts_with("gpt-");
    }
    family_of(model).is_some_and(|family| key.contains(family))
}

/// The level cell a named model sits in, so the review floor can judge a model a role or a bot pins. Claude: by
/// model family. Codex and ACP agents: by the thinking level, as their level cells are. None: not known, which the
/// floor reads as the lowest level.
pub fn level_of(harness: &Harness, model: Option<&str>, effort: Option<&str>) -> Option<Level> {
    if !level_by_effort(harness) {
        return match family_of(model?)? {
            "haiku" => Some(Level::Light),
            "sonnet" => Some(Level::Standard),
            _ => Some(Level::Deep),
        };
    }
    match effort? {
        "minimal" | "low" => Some(Level::Light),
        "medium" => Some(Level::Standard),
        "high" | "xhigh" => Some(Level::Deep),
        _ => None,
    }
}

/// Whether a harness's level is its thinking level (Codex and ACP agents) and not its model family (Claude).
pub fn level_by_effort(harness: &Harness) -> bool {
    harness.as_str() != "claude"
}

/// The share of a pool's window one running seat is counted to hold, in points, by its level.
pub fn reserve_pct(level: Level) -> u8 {
    match level {
        Level::Light => 1,
        Level::Standard => 3,
        Level::Deep => 6,
    }
}
