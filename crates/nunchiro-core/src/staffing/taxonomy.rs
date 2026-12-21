//! Open-domain 3-layer capability taxonomy: hard pass/fail gates, 8 domain-agnostic skill axes,
//! and arbitrary user/bot tags. Pure: zero I/O, zero wall clock.
use nunchiro_vocab::{Billing, Harness};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

/// Layer 1: supported input or output modalities (facts, never averaged).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Modality {
    Text,
    Vision,
    Audio,
    Video,
    ImageGen,
}

/// Layer 1: agent seats vs media generators (generators are tools, never agent seats).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SeatKind {
    #[default]
    AgentSeat,
    MediaGenerator,
}

/// Layer 1: hard capability facts for a candidate model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardGateFacts {
    pub seat_kind: SeatKind,
    pub input_modalities: Vec<Modality>,
    pub output_modalities: Vec<Modality>,
    pub tools: bool,
    pub context_window: u32,
    pub harness: Harness,
    pub billing: Billing,
}

/// Layer 1: hard capability requirements for a seat or tool request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardGateNeed {
    pub seat_kind: SeatKind,
    pub required_input: Vec<Modality>,
    pub required_output: Vec<Modality>,
    pub requires_tools: bool,
    pub min_context_window: u32,
    pub required_harness: Option<Harness>,
    pub plan_only: bool,
}

impl Default for HardGateNeed {
    fn default() -> Self {
        Self {
            seat_kind: SeatKind::AgentSeat,
            required_input: vec![Modality::Text],
            required_output: vec![Modality::Text],
            requires_tools: false,
            min_context_window: 0,
            required_harness: None,
            plan_only: false,
        }
    }
}

/// Layer 1: closed hard-gate failure reasons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateFailure {
    SeatKindMismatch { have: SeatKind, need: SeatKind },
    MissingInputModality(Modality),
    MissingOutputModality(Modality),
    ToolsUnavailable,
    ContextWindowTooSmall { have: u32, need: u32 },
    HarnessMismatch { have: Harness, need: Harness },
    BillingNotPlan(Billing),
}

/// Layer 2: 8 domain-agnostic skill axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillAxis {
    Code,
    Visual,
    Writing,
    Reasoning,
    OfficeOps,
    ToolUse,
    Factuality,
    Steering,
}

impl SkillAxis {
    pub const ALL: [Self; 8] = [
        Self::Code,
        Self::Visual,
        Self::Writing,
        Self::Reasoning,
        Self::OfficeOps,
        Self::ToolUse,
        Self::Factuality,
        Self::Steering,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Visual => "visual",
            Self::Writing => "writing",
            Self::Reasoning => "reasoning",
            Self::OfficeOps => "office_ops",
            Self::ToolUse => "tool_use",
            Self::Factuality => "factuality",
            Self::Steering => "steering",
        }
    }
}

/// Layer 2: coarse per-cohort tier (never averaged across sources).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CohortTier {
    Top,
    Strong,
    Ok,
    Weak,
    #[default]
    Unknown,
}

impl CohortTier {
    fn rank(self) -> Option<u8> {
        match self {
            Self::Top => Some(4),
            Self::Strong => Some(3),
            Self::Ok => Some(2),
            Self::Weak => Some(1),
            Self::Unknown => None,
        }
    }
}

/// Layer 2: one skill-axis assessment tied to an exact source/date/effort cohort.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AxisAssessment {
    pub axis: SkillAxis,
    pub tier: CohortTier,
    pub source: String,
    pub date: String,
    pub effort: Option<String>,
    /// Automatically set when `Factuality` is `Weak` so callers know grounding is needed.
    pub grounding_required: bool,
}

impl AxisAssessment {
    pub fn new(
        axis: SkillAxis,
        tier: CohortTier,
        source: impl Into<String>,
        date: impl Into<String>,
        effort: Option<String>,
    ) -> Self {
        Self {
            axis,
            tier,
            source: source.into(),
            date: date.into(),
            effort,
            grounding_required: axis == SkillAxis::Factuality && tier == CohortTier::Weak,
        }
    }

    pub fn same_cohort(&self, other: &Self) -> bool {
        self.axis == other.axis
            && self.source == other.source
            && self.date == other.date
            && self.effort == other.effort
    }
}

/// Layer 1 + Layer 2 profile for one model candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSkillProfile {
    pub model: String,
    pub gates: HardGateFacts,
    pub assessments: Vec<AxisAssessment>,
}

impl ModelSkillProfile {
    pub fn grounding_required(&self) -> bool {
        self.assessments.iter().any(|a| {
            a.grounding_required || (a.axis == SkillAxis::Factuality && a.tier == CohortTier::Weak)
        })
    }

    pub fn assessment_for(
        &self,
        axis: SkillAxis,
        source: &str,
        date: &str,
        effort: Option<&str>,
    ) -> Option<&AxisAssessment> {
        self.assessments.iter().find(|a| {
            a.axis == axis && a.source == source && a.date == date && a.effort.as_deref() == effort
        })
    }
}

/// Layer 3: open user/bot tag mapping to axis weights and required modalities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagProfile {
    pub tag: String,
    pub axis_weights: BTreeMap<SkillAxis, u8>,
    pub required_input: Vec<Modality>,
    pub required_output: Vec<Modality>,
    pub requires_tools: bool,
}

/// Merged requirements across one or more open tags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedTagNeed {
    pub tags: Vec<String>,
    pub axis_weights: BTreeMap<SkillAxis, u32>,
    pub required_input: Vec<Modality>,
    pub required_output: Vec<Modality>,
    pub requires_tools: bool,
}

/// Layer 1 pure gate check: returns every hard capability failure (empty means pass).
pub fn check_hard_gates(facts: &HardGateFacts, need: &HardGateNeed) -> Vec<GateFailure> {
    let mut failures = Vec::new();
    if facts.seat_kind != need.seat_kind {
        failures.push(GateFailure::SeatKindMismatch {
            have: facts.seat_kind,
            need: need.seat_kind,
        });
    }
    for &modality in &need.required_input {
        if !facts.input_modalities.contains(&modality) {
            failures.push(GateFailure::MissingInputModality(modality));
        }
    }
    for &modality in &need.required_output {
        if !facts.output_modalities.contains(&modality) {
            failures.push(GateFailure::MissingOutputModality(modality));
        }
    }
    if need.requires_tools && !facts.tools {
        failures.push(GateFailure::ToolsUnavailable);
    }
    if facts.context_window < need.min_context_window {
        failures.push(GateFailure::ContextWindowTooSmall {
            have: facts.context_window,
            need: need.min_context_window,
        });
    }
    if let Some(ref want) = need.required_harness
        && facts.harness != *want
    {
        failures.push(GateFailure::HarnessMismatch {
            have: facts.harness.clone(),
            need: want.clone(),
        });
    }
    if need.plan_only && facts.billing != Billing::Plan {
        failures.push(GateFailure::BillingNotPlan(facts.billing));
    }
    failures
}

/// Layer 1 predicate: true only when every hard capability fact passes.
pub fn passes_hard_gates(facts: &HardGateFacts, need: &HardGateNeed) -> bool {
    check_hard_gates(facts, need).is_empty()
}

/// Layer 2 strict cohort comparison: compares only within matching `(axis, source, date, effort)`.
/// Returns `None` if cohorts differ or either tier is `Unknown`. Never averages across sources.
pub fn compare_within_cohort(a: &AxisAssessment, b: &AxisAssessment) -> Option<Ordering> {
    if !a.same_cohort(b) {
        return None;
    }
    Some(a.tier.rank()?.cmp(&b.tier.rank()?))
}

/// Compare two model profiles on one exact `(axis, source, date, effort)` cohort.
pub fn compare_models_within_cohort(
    a: &ModelSkillProfile,
    b: &ModelSkillProfile,
    axis: SkillAxis,
    source: &str,
    date: &str,
    effort: Option<&str>,
) -> Option<Ordering> {
    let left = a.assessment_for(axis, source, date, effort)?;
    let right = b.assessment_for(axis, source, date, effort)?;
    compare_within_cohort(left, right)
}

fn preset(
    tag: &str,
    weights: &[(SkillAxis, u8)],
    input: &[Modality],
    output: &[Modality],
    requires_tools: bool,
) -> TagProfile {
    TagProfile {
        tag: tag.to_string(),
        axis_weights: weights.iter().copied().collect(),
        required_input: input.to_vec(),
        required_output: output.to_vec(),
        requires_tools,
    }
}

/// Layer 3 built-in domain presets mapping common domains to axis weights and modalities.
pub fn builtin_domain_presets() -> Vec<TagProfile> {
    vec![
        preset(
            "coding",
            &[
                (SkillAxis::Code, 5),
                (SkillAxis::ToolUse, 4),
                (SkillAxis::Reasoning, 3),
                (SkillAxis::Steering, 2),
            ],
            &[Modality::Text],
            &[Modality::Text],
            true,
        ),
        preset(
            "writing",
            &[
                (SkillAxis::Writing, 5),
                (SkillAxis::Steering, 4),
                (SkillAxis::Factuality, 3),
            ],
            &[Modality::Text],
            &[Modality::Text],
            false,
        ),
        preset(
            "visual-video",
            &[
                (SkillAxis::Visual, 5),
                (SkillAxis::Writing, 3),
                (SkillAxis::Steering, 3),
            ],
            &[Modality::Text, Modality::Vision],
            &[Modality::Text],
            false,
        ),
        preset(
            "engineering-math",
            &[
                (SkillAxis::Reasoning, 5),
                (SkillAxis::Code, 4),
                (SkillAxis::Factuality, 4),
            ],
            &[Modality::Text],
            &[Modality::Text],
            false,
        ),
        preset(
            "research",
            &[
                (SkillAxis::Factuality, 5),
                (SkillAxis::Reasoning, 4),
                (SkillAxis::Writing, 3),
                (SkillAxis::ToolUse, 3),
            ],
            &[Modality::Text],
            &[Modality::Text],
            true,
        ),
        preset(
            "daily-ops",
            &[
                (SkillAxis::OfficeOps, 5),
                (SkillAxis::ToolUse, 4),
                (SkillAxis::Steering, 4),
            ],
            &[Modality::Text],
            &[Modality::Text],
            true,
        ),
    ]
}

/// Look up one built-in domain preset by tag name (case-insensitive).
pub fn builtin_preset(tag: &str) -> Option<TagProfile> {
    let norm = normalize_tag(tag);
    builtin_domain_presets().into_iter().find(|p| p.tag == norm)
}

fn normalize_tag(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

/// Resolve any open tag: custom override first, then built-in preset, then a balanced default.
pub fn resolve_tag_profile(tag: &str, custom: &BTreeMap<String, TagProfile>) -> TagProfile {
    let norm = normalize_tag(tag);
    if let Some(found) = custom.get(&norm).or_else(|| {
        custom
            .iter()
            .find(|(k, _)| normalize_tag(k) == norm)
            .map(|(_, v)| v)
    }) {
        let mut out = found.clone();
        out.tag = norm;
        return out;
    }
    if let Some(preset) = builtin_preset(&norm) {
        return preset;
    }
    preset(
        &norm,
        &[
            (SkillAxis::Reasoning, 2),
            (SkillAxis::Writing, 2),
            (SkillAxis::Factuality, 2),
            (SkillAxis::Steering, 2),
        ],
        &[Modality::Text],
        &[Modality::Text],
        false,
    )
}

/// Resolve and merge an arbitrary list of open user/bot tags into combined axis weights and gates.
pub fn resolve_tags(tags: &[String], custom: &BTreeMap<String, TagProfile>) -> ResolvedTagNeed {
    let mut seen = BTreeSet::new();
    let mut out = ResolvedTagNeed::default();
    let mut inputs = BTreeSet::new();
    let mut outputs = BTreeSet::new();
    for raw in tags {
        let norm = normalize_tag(raw);
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        let profile = resolve_tag_profile(&norm, custom);
        out.tags.push(profile.tag);
        for (axis, weight) in profile.axis_weights {
            *out.axis_weights.entry(axis).or_default() += u32::from(weight);
        }
        inputs.extend(profile.required_input);
        outputs.extend(profile.required_output);
        out.requires_tools |= profile.requires_tools;
    }
    out.required_input = inputs.into_iter().collect();
    out.required_output = outputs.into_iter().collect();
    out
}

#[cfg(test)]
#[path = "taxonomy_tests.rs"]
mod tests;
