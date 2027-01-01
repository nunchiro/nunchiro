//! The table of models: shipped rows, changed rows, the default for work without a kind.
use super::*;
use serde_json::json;

/// Puts the switch back at the end of a test, because another test can run on the same thread.
pub(crate) struct OnHere(bool);

impl Drop for OnHere {
    fn drop(&mut self) {
        ON_HERE.set(self.0);
    }
}

/// The table is on for this thread as long as the answer lives.
pub(crate) fn on_here() -> OnHere {
    OnHere(ON_HERE.replace(true))
}

#[test]
fn switch_goes_back_at_the_end_of_a_test() {
    {
        let _on = on_here();
        assert!(table_on());
    }
    assert!(!table_on());
}

fn features(key: &str, value: Value) -> Features {
    [(key.to_string(), value)].into()
}

fn names(row: &Row) -> Vec<&str> {
    row.models.iter().map(|m| m.model.as_str()).collect()
}

fn shipped(id: &str) -> Row {
    row(&Features::new(), id).unwrap()
}

#[test]
fn the_table_is_off() {
    assert!(!table_on());
}

#[test]
fn shipped_rows_have_their_order_level_and_fallback() {
    let code = shipped("code");
    assert_eq!(names(&code), ["astra", "neon", "opus"]);
    assert_eq!(code.fallback, Fallback::Order);
    assert!(!code.changed);
    assert_eq!(code.effort("opus", Level::Light), Some("low"));
    assert_eq!(shipped("read").effort("haiku", Level::Deep), None);
    for id in ["review", "security", "security_review", "research"] {
        assert_eq!(shipped(id).fallback, Fallback::Waits, "{id}");
    }
    for id in ["small", "read"] {
        assert_eq!(shipped(id).fallback, Fallback::Default, "{id}");
    }
}

#[test]
fn security_always_thinks_high() {
    for id in ["security", "security_review"] {
        for level in [Level::Light, Level::Standard, Level::Deep] {
            assert_eq!(shipped(id).effort("opus", level), Some("high"), "{id}");
        }
    }
}

#[test]
fn the_seat_and_the_path_choose_the_review_row() {
    assert_eq!(row_id("code", false, false), "code");
    assert_eq!(row_id("code", true, false), "review");
    assert_eq!(row_id("other", true, false), "review");
    assert_eq!(row_id("security", true, false), "security_review");
    assert_eq!(row_id("security_review", true, false), "security_review");
    // Only a seat with a verdict reads the path: a builder changes files all the time.
    assert_eq!(row_id("code", true, true), "security_review");
    assert_eq!(row_id("code", false, true), "code");
    assert_eq!(row_id("a word of a newer app", false, false), "other");
}

#[test]
fn changed_row_has_the_preferred_model_first_and_not_the_avoided_one() {
    let models = json!([
        {"agent": "codex", "model": "astra"},
        {"agent": "claude", "model": "sonnet"},
        {"agent": "claude", "model": "opus"},
    ]);
    let value = json!({"models": models, "prefer": "claude/opus", "avoid": ["codex/astra"]});
    assert_eq!(check("team.work.code", &value), Ok(()));
    let code = row(&features("team.work.code", value), "code").unwrap();
    assert_eq!(names(&code), ["opus", "sonnet"]);
    assert_eq!(code.avoid, ["codex/astra"]);
    assert!(code.changed);
    let back = features("team.work.code", Value::Null);
    assert_eq!(row(&back, "code").unwrap(), shipped("code"));
}

#[test]
fn damaged_or_empty_row_is_refused() {
    let opus = json!({"agent": "claude", "model": "opus"});
    let many = vec![opus.clone(); MODELS_MAX + 1];
    for bad in [
        json!(["opus"]),
        json!({"models": []}),
        json!({"models": [opus, opus]}),
        json!({"models": many}),
        json!({"models": [opus], "avoid": ["claude/opus"]}),
        json!({"models": [opus], "prefer": "codex/astra"}),
        json!({"models": [opus], "stars": 5}),
        json!({"models": [{"agent": "someone", "model": "opus"}]}),
        json!({"models": [{"agent": "claude", "model": ""}]}),
        json!({"models": [{"agent": "claude", "model": "a\nb"}]}),
    ] {
        assert!(check("team.work.code", &bad).is_err(), "{bad}");
    }
    let good = json!({"models": [opus]});
    assert_eq!(check("team.work.code", &good), Ok(()));
    assert!(check("team.work.cooking", &good).is_err());
}

#[test]
fn small_model_refused_in_security_rows() {
    let with = |agent: &str, model: &str| json!({"models": [{"agent": "claude", "model": "opus"}, {"agent": agent, "model": model}]});
    for id in STRONG_ROWS {
        let key = format!("{ROW_PREFIX}{id}");
        for (agent, model) in [
            ("claude", "sonnet"),
            ("claude", "haiku"),
            ("codex", "sol"),
            ("codex", "gpt-5.6-luna"),
            (ANTIGRAVITY, "helium"),
        ] {
            assert!(check(&key, &with(agent, model)).is_err(), "{id} {model}");
        }
        assert_eq!(check(&key, &with("codex", "astra")), Ok(()));
    }
    assert_eq!(check("team.work.code", &with("claude", "haiku")), Ok(()));
}

/// Claude writes the version after the family. A word after the family is another, smaller model.
#[test]
fn family_is_the_last_word_of_the_name() {
    for (agent, model, is_strong) in [
        ("codex", "gpt-6-astra", true),
        ("codex", "gpt-6-astra-mini", false),
        ("claude", "claude-opus-5-6[1m]", true),
        ("claude", "claude-opus-4-1-20250805", true),
        ("claude", "claude-opus-5-6-small", false),
        (ANTIGRAVITY, "gemini-4-neon", true),
        (ANTIGRAVITY, "gemini-4-neon-lite", false),
        ("codex", "gpt-7-astra[1m]-mini", false),
        ("codex", "gpt-7-astra[1m", false),
        ("codex", "gpt-6-astra-", false),
    ] {
        assert_eq!(strong(agent, Some(model)), is_strong, "{model}");
        let value = json!({"models": [{"agent": agent, "model": model}]});
        assert_eq!(check("team.work.security", &value).is_ok(), is_strong);
    }
    let listed = ["gpt-6-astra", "gpt-7-astra-mini"].map(String::from);
    assert_eq!(resolve("astra", &listed).as_deref(), Some("gpt-6-astra"));
    let security = shipped("security");
    assert!(security.has("codex", "gpt-6-astra"));
    assert!(!security.has("codex", "gpt-6-astra-mini"));
}

#[test]
fn unreadable_row_names_itself_and_no_other_row() {
    let bad = features("team.work.security", json!({"models": 7}));
    let why = row(&bad, "security").unwrap_err();
    assert!(why.contains("security"), "{why}");
    assert!(row(&bad, "code").is_ok());
}

#[test]
fn damaged_default_keeps_the_levels() {
    let of = |value| work_default(&features(DEFAULT_KEY, value));
    assert_eq!(work_default(&Features::new()), WorkDefault::Levels);
    assert_eq!(of(json!("order")), WorkDefault::Order);
    assert_eq!(
        of(json!({"claude": {"light": {"model": "opus"}}})),
        WorkDefault::Own
    );
    for bad in [json!(null), json!("best"), json!(7), json!({"claude": 7})] {
        assert_eq!(of(bad.clone()), WorkDefault::Levels, "{bad}");
    }
    assert_eq!(check(DEFAULT_KEY, &json!("order")), Ok(()));
    assert!(check(DEFAULT_KEY, &json!("best")).is_err());
}

#[test]
fn changed_levels_stay_the_default() {
    use crate::team::level_pick;
    let mut all = features(
        LEVELS_KEY,
        json!({"claude": {"light": {"model": "sonnet"}, "deep": {"model": "fable"}}}),
    );
    let model =
        |all: &Features, level| level_pick(level_table(all).as_ref(), "claude", level).model;
    assert_eq!(model(&all, Level::Light).as_deref(), Some("sonnet"));
    all.insert(
        DEFAULT_KEY.into(),
        json!({"claude": {"light": {"model": "opus"}}}),
    );
    assert_eq!(model(&all, Level::Light).as_deref(), Some("opus"));
    assert_eq!(model(&all, Level::Deep).as_deref(), Some("fable"));
    assert_eq!(model(&all, Level::Standard).as_deref(), Some("sonnet"));
}

/// The list of a real Antigravity. An orchestrator can use a model of another company, so it is none of the family.
#[test]
fn antigravity_families_are_found_in_a_real_list() {
    let listed = [
        "gemini-pro-orchestrator-neon",
        "gemini-pro-orchestrator",
        "gemini-4-neon",
        "gemini-4-carbon",
        "gemini-helium",
        "gemini-4-hydrogen",
        "claude-opus-5-5",
        "claude-sonnet-5-5",
    ]
    .map(String::from);
    for (family, model) in [
        ("neon", Some("gemini-4-neon")),
        ("carbon", Some("gemini-4-carbon")),
        ("helium", Some("gemini-helium")),
    ] {
        assert_eq!(resolve(family, &listed).as_deref(), model);
    }
    assert_eq!(resolve("neon", &listed[..1]), None);
    assert!(!strong(ANTIGRAVITY, Some(&listed[0])));
}

#[test]
fn a_codex_family_is_its_newest_listed_model() {
    let listed = ["gpt-6-sol", "gpt-6.1-sol", "gpt-5.6-sol", "gpt-6-astra"].map(String::from);
    let newest = |model| resolve(model, &listed);
    assert_eq!(newest("sol").as_deref(), Some("gpt-6.1-sol"));
    assert_eq!(newest("astra").as_deref(), Some("gpt-6-astra"));
    assert_eq!(newest("gpt-6-sol").as_deref(), Some("gpt-6-sol"));
    assert_eq!(newest("luna"), None);
}
