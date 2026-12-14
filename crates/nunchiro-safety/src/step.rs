//! Pure witnessed browser Step, Lease, and Pay decision classifier (ADR 0003).
//!
//! Zero filesystem, process, network, or JSON library dependencies: callers extract witness
//! evidence and compute the SHA-256 state hash outside the kernel and pass closed facts here.
use alloc::{
    format,
    string::{String, ToString},
};

/// Refusal prefix when a previously approved Step no longer matches the live page.
pub const STEP_STALE: &str = "step_stale";

/// Closed pure facts extracted from the live page witness and the owner's grant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepWitnessFacts<'a> {
    /// Non-`None` when another element covers the target control (label/tag of covering element).
    pub covered: Option<&'a str>,
    /// Target click coordinates read under the witness gate (`None` for a key press).
    pub point: Option<(f64, f64)>,
    /// Whether the live control commits an external or state-mutating action (send, post, delete...).
    pub commit: bool,
    /// Whether the live control can move money (never receives a Nunchiro yes).
    pub pay: bool,
    /// Precomputed hex SHA-256 of the witnessed page state words.
    pub state_hash: &'a str,
    /// State hash of the owner's explicit yes to this exact verb, if one was granted.
    pub owner_witness: Option<&'a str>,
}

/// Pure decision returned by `decide_step()`.
#[derive(Debug, Clone, PartialEq)]
pub enum StepDecision {
    /// Proceed with the press at `point` (`None` for a key press).
    Press(Option<(f64, f64)>),
    /// The owner must pay by hand; nothing is pressed regardless of any prior yes.
    Pay,
    /// Raise a Step card carrying the witnessed page state hash.
    Step(String),
    /// Refuse without pressing (covered control or stale/missing witness).
    Refuse(String),
}

fn stale_refusal(why: &str) -> StepDecision {
    StepDecision::Refuse(format!(
        "{STEP_STALE}: {why} since the owner's yes; nothing was pressed. Take a snapshot; pressing it again asks the owner again"
    ))
}

/// Pure witnessed Step classifier: decides whether to press, hand off for payment, raise a Step
/// card, or fail closed with a refusal.
pub fn decide_step(facts: &StepWitnessFacts<'_>) -> StepDecision {
    if let Some(covered) = facts.covered {
        let clean: String = covered
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        return StepDecision::Refuse(format!(
            "covered: the control is under {clean} now; nothing was pressed. Take a snapshot"
        ));
    }
    if !facts.commit {
        return match facts.owner_witness {
            Some(_) => stale_refusal("the control no longer commits"),
            None => StepDecision::Press(facts.point),
        };
    }
    if facts.pay {
        return StepDecision::Pay;
    }
    if facts.state_hash.is_empty() {
        return stale_refusal("the page state was unavailable");
    }
    match facts.owner_witness {
        Some(h) if h == facts.state_hash => StepDecision::Press(facts.point),
        Some(_) => stale_refusal("the page changed"),
        None => StepDecision::Step(facts.state_hash.to_string()),
    }
}

/// Whether a Lease for `lease` covers `host`: exact ASCII case-insensitive host match (ignoring a
/// single trailing dot), never a subdomain, and never empty.
pub fn host_matches_lease(host: &str, lease: Option<&str>) -> bool {
    let host = host.trim_end_matches('.');
    !host.is_empty() && lease.is_some_and(|l| l.trim_end_matches('.').eq_ignore_ascii_case(host))
}

/// Whether navigating to `url` counts as an acting verb because it carries a query string (`?`),
/// including query strings inside fragment routes (`#/confirm?id=1`): a GET can confirm an action.
pub fn url_query_acts(url: &str) -> bool {
    url.contains('?')
}
