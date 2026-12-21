use super::*;
use nunchiro_vocab::{Billing, Harness};
use std::cmp::Ordering;
use std::collections::BTreeMap;

fn agent_facts() -> HardGateFacts {
    HardGateFacts {
        seat_kind: SeatKind::AgentSeat,
        input_modalities: vec![Modality::Text, Modality::Vision],
        output_modalities: vec![Modality::Text],
        tools: true,
        context_window: 200_000,
        harness: Harness("claude".into()),
        billing: Billing::Plan,
    }
}

#[test]
fn taxonomy_hard_gates_reject_media_generators_and_missing_facts() {
    let facts = agent_facts();
    let mut need = HardGateNeed {
        seat_kind: SeatKind::AgentSeat,
        required_input: vec![Modality::Text, Modality::Vision],
        required_output: vec![Modality::Text],
        requires_tools: true,
        min_context_window: 128_000,
        required_harness: Some(Harness("claude".into())),
        plan_only: true,
    };
    assert!(passes_hard_gates(&facts, &need));

    // A media generator is a tool, never an agent seat.
    let mut media_gen = facts.clone();
    media_gen.seat_kind = SeatKind::MediaGenerator;
    media_gen.output_modalities = vec![Modality::ImageGen, Modality::Video];
    assert!(!passes_hard_gates(&media_gen, &need));
    let failures = check_hard_gates(&media_gen, &need);
    assert!(failures.contains(&GateFailure::SeatKindMismatch {
        have: SeatKind::MediaGenerator,
        need: SeatKind::AgentSeat,
    }));

    // Missing modality, missing tools, small context, wrong harness, non-plan billing all fail closed.
    let mut weak = facts.clone();
    weak.input_modalities = vec![Modality::Text];
    weak.tools = false;
    weak.context_window = 32_000;
    weak.harness = Harness("codex".into());
    weak.billing = Billing::Metered;
    let failures = check_hard_gates(&weak, &need);
    assert!(failures.contains(&GateFailure::MissingInputModality(Modality::Vision)));
    assert!(failures.contains(&GateFailure::ToolsUnavailable));
    assert!(failures.contains(&GateFailure::ContextWindowTooSmall {
        have: 32_000,
        need: 128_000,
    }));
    assert!(failures.contains(&GateFailure::HarnessMismatch {
        have: Harness("codex".into()),
        need: Harness("claude".into()),
    }));
    assert!(failures.contains(&GateFailure::BillingNotPlan(Billing::Metered)));

    // Audio requirement fails when not supported.
    need.required_input.push(Modality::Audio);
    assert!(!passes_hard_gates(&facts, &need));
}

#[test]
fn taxonomy_eight_axes_compare_strictly_within_cohort_and_flag_weak_factuality() {
    assert_eq!(SkillAxis::ALL.len(), 8);
    assert_eq!(
        SkillAxis::ALL.map(SkillAxis::as_str),
        [
            "code",
            "visual",
            "writing",
            "reasoning",
            "office_ops",
            "tool_use",
            "factuality",
            "steering",
        ]
    );

    let top = AxisAssessment::new(
        SkillAxis::Code,
        CohortTier::Top,
        "arena",
        "2026-12-20",
        Some("high".into()),
    );
    let strong = AxisAssessment::new(
        SkillAxis::Code,
        CohortTier::Strong,
        "arena",
        "2026-12-20",
        Some("high".into()),
    );
    let other_source = AxisAssessment::new(
        SkillAxis::Code,
        CohortTier::Weak,
        "aa",
        "2026-12-20",
        Some("high".into()),
    );
    let other_effort = AxisAssessment::new(
        SkillAxis::Code,
        CohortTier::Weak,
        "arena",
        "2026-12-20",
        Some("low".into()),
    );
    let unknown = AxisAssessment::new(
        SkillAxis::Code,
        CohortTier::Unknown,
        "arena",
        "2026-12-20",
        Some("high".into()),
    );

    assert_eq!(
        compare_within_cohort(&top, &strong),
        Some(Ordering::Greater)
    );
    assert_eq!(compare_within_cohort(&strong, &top), Some(Ordering::Less));
    assert_eq!(compare_within_cohort(&top, &top), Some(Ordering::Equal));
    assert_eq!(compare_within_cohort(&top, &other_source), None);
    assert_eq!(compare_within_cohort(&top, &other_effort), None);
    assert_eq!(compare_within_cohort(&top, &unknown), None);

    // Weak factuality automatically flags grounding_required.
    let weak_fact = AxisAssessment::new(
        SkillAxis::Factuality,
        CohortTier::Weak,
        "aa",
        "2026-12-20",
        None,
    );
    assert!(weak_fact.grounding_required);
    let ok_fact = AxisAssessment::new(
        SkillAxis::Factuality,
        CohortTier::Ok,
        "aa",
        "2026-12-20",
        None,
    );
    assert!(!ok_fact.grounding_required);
}

#[test]
fn taxonomy_builtin_presets_and_open_arbitrary_user_tags() {
    let presets = builtin_domain_presets();
    let names: Vec<&str> = presets.iter().map(|p| p.tag.as_str()).collect();
    for expected in [
        "coding",
        "writing",
        "visual-video",
        "engineering-math",
        "research",
        "daily-ops",
    ] {
        assert!(names.contains(&expected), "missing preset {expected}");
        let p = builtin_preset(expected).unwrap();
        assert!(!p.axis_weights.is_empty());
        assert!(!p.required_input.is_empty());
    }

    // Visual-video requires vision input.
    let vv = builtin_preset("visual-video").unwrap();
    assert!(vv.required_input.contains(&Modality::Vision));
    assert!(vv.axis_weights.contains_key(&SkillAxis::Visual));

    // Arbitrary open user tags resolve cleanly with zero domain cap.
    let mut custom = BTreeMap::new();
    custom.insert(
        "video-storyboard".into(),
        TagProfile {
            tag: "video-storyboard".into(),
            axis_weights: BTreeMap::from([(SkillAxis::Visual, 5), (SkillAxis::Writing, 4)]),
            required_input: vec![Modality::Text, Modality::Vision],
            required_output: vec![Modality::Text],
            requires_tools: false,
        },
    );
    let resolved_custom = resolve_tag_profile("Video-Storyboard", &custom);
    assert_eq!(resolved_custom.tag, "video-storyboard");
    assert_eq!(resolved_custom.axis_weights[&SkillAxis::Visual], 5);

    let open = resolve_tag_profile("korean-essay", &custom);
    assert_eq!(open.tag, "korean-essay");
    assert!(!open.axis_weights.is_empty());
    assert!(open.required_input.contains(&Modality::Text));

    let merged = resolve_tags(
        &[
            "video-storyboard".into(),
            "rust-core".into(),
            "coding".into(),
        ],
        &custom,
    );
    assert_eq!(merged.tags.len(), 3);
    assert!(merged.requires_tools);
    assert!(merged.required_input.contains(&Modality::Vision));
    assert!(merged.axis_weights[&SkillAxis::Visual] >= 5);
    assert!(merged.axis_weights[&SkillAxis::Code] >= 1);
}
