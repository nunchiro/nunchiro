use nunchiro_vocab::{
    Billing, Freshness, Harness, Maker, PoolId, ROUTE_LINE_MAX, RouteLine, RouteRule, RouteStamp,
};

#[test]
fn route_vocab_types_enforce_defaults_and_unknown_maker_semantics() {
    let stamp = RouteStamp {
        harness: Harness("codex".into()),
        maker: Maker("openai".into()),
        pool: PoolId("codex:own".into()),
        billing: Billing::Plan,
        model: Some("model-alpha".into()),
        effort: Some("high".into()),
        level: Some("deep".into()),
        machine: "local".into(),
        bot: None,
        bot_rev: None,
        rule: "cross_maker".into(),
        why: "other maker than the builder".into(),
        style: "balanced".into(),
        at_ms: 42,
        work: Some("code".into()),
        row: Some("review".into()),
        protected: Some(false),
        maker_seen: Some(Maker("openai".into())),
    };
    assert_eq!(stamp.harness.as_str(), "codex");
    assert_eq!(stamp.pool.as_str(), "codex:own");
    assert_eq!(stamp.maker.as_str(), "openai");

    let unknown = Maker::unknown();
    let anthropic = Maker("anthropic".into());
    let openai = Maker("openai".into());
    assert!(unknown.is_unknown());
    assert!(Maker(String::new()).is_unknown());
    assert!(!unknown.differs_from(&anthropic));
    assert!(!anthropic.differs_from(&unknown));
    assert!(!anthropic.differs_from(&anthropic));
    assert!(anthropic.differs_from(&openai));
    assert!(!unknown.matches(&unknown));
    assert!(!unknown.matches(&anthropic));
    assert!(!anthropic.matches(&unknown));
    assert!(anthropic.matches(&anthropic));
    assert!(!anthropic.matches(&openai));

    assert_eq!(Billing::default(), Billing::Unknown);
    assert_eq!(Freshness::default(), Freshness::Unknown);
    assert!(RouteRule::default().is_default());
    assert!(!RouteRule::Pinned.is_default());

    let long = "a".repeat(ROUTE_LINE_MAX + 50);
    let line = RouteLine::new(format!("  {long}\nmore  "));
    assert_eq!(line.as_str().chars().count(), ROUTE_LINE_MAX);
}
