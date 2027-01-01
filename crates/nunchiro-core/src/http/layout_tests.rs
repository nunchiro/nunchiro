use super::{WIDGET_KINDS, layout};
use std::path::Path;

#[test]
fn widget_kinds_uses_needs_you_not_waiting() {
    assert!(
        WIDGET_KINDS.contains(&"needs_you"),
        "WIDGET_KINDS must include needs_you: {WIDGET_KINDS:?}"
    );
    assert!(
        !WIDGET_KINDS.contains(&"waiting"),
        "WIDGET_KINDS must retire waiting: {WIDGET_KINDS:?}"
    );
    let registry = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/layout/registry.tsx"),
    )
    .unwrap();
    let web: Vec<&str> = registry
        .split("kind: '")
        .skip(1)
        .map(|rest| rest.split('\'').next().unwrap())
        .collect();
    assert_eq!(web, WIDGET_KINDS);
}

#[test]
fn saved_waiting_layout_migrates_to_needs_you() {
    let legacy = r#"version = 1

[root]
id = "centre"
split = "column"

[[root.children]]
id = "terminal"
widgets = ["terminal"]

[[root.children]]
id = "waiting"
widgets = ["waiting", "waiting@sess-1"]

[[root.children]]
id = "composer"
widgets = ["composer"]
"#;
    let parsed = layout::parse(legacy).expect("legacy waiting layout must still load cleanly");
    let serialized = toml::to_string(&parsed).unwrap();
    assert!(
        serialized.contains(r#"widgets = ["needs_you", "needs_you@sess-1"]"#),
        "expected waiting kinds to migrate to needs_you, got:\n{serialized}"
    );
    assert!(
        serialized
            .lines()
            .filter(|line| line.starts_with("widgets = "))
            .all(|line| !line.contains("waiting")),
        "migrated layout must not re-emit legacy waiting widget kind:\n{serialized}"
    );
    assert!(
        serialized.contains(r#"id = "waiting""#),
        "zone id must be preserved on load:\n{serialized}"
    );
    let reparsed = layout::parse(&serialized).expect("migrated layout must re-parse cleanly");
    assert_eq!(toml::to_string(&reparsed).unwrap(), serialized);
}

// The Session Inspector replaced the Context widget: a saved file that still names `context` (pinned or not) loads as
// `inspector` and is written back that way; the zone keeps its id.
#[test]
fn saved_layout_context_migrates_to_inspector() {
    let legacy = r#"version = 1

[root]
id = "context"
widgets = ["context", "context@리뷰-03"]
"#;
    let text = toml::to_string(&layout::parse(legacy).unwrap()).unwrap();
    assert!(
        text.contains(r#"widgets = ["inspector", "inspector@리뷰-03"]"#),
        "{text}"
    );
    assert!(text.contains(r#"id = "context""#), "{text}");
}

#[test]
fn retired_widgets_load_but_cannot_be_added() {
    for kind in ["agents", "room", "team"] {
        assert!(!WIDGET_KINDS.contains(&kind), "{kind}");
        check_retired_layout(kind);
        let home = tempfile::tempdir().unwrap();
        let value = serde_json::json!({"version": 1, "root": {"id": "main", "widgets": ["tree", format!("{kind}@s1")]}});
        assert!(layout::save(home.path(), value).is_err(), "{kind}");
        assert!(!home.path().join("layout.toml").exists());
        let only = format!("version = 1\n[root]\nid = \"only\"\nwidgets = [\"{kind}\"]\n");
        let text = toml::to_string(&layout::parse(&only).unwrap()).unwrap();
        assert!(!text.contains(kind), "{text}");
        assert!(text.contains(r#"widgets = ["terminal"]"#), "{text}");
        assert!(text.contains(r#"widgets = ["composer"]"#), "{text}");
    }
}

fn check_retired_layout(kind: &str) {
    let legacy = r#"version = 1

[root]
id = "main"
split = "row"

[[root.children]]
id = "left"
size = 256
split = "column"

[[root.children.children]]
id = "tree"
widgets = ["tree"]

[[root.children.children]]
id = "agents"
size = 190
widgets = ["agents"]

[[root.children]]
id = "centre"
split = "column"

[[root.children.children]]
id = "terminal"
widgets = ["agents", "agents@sess-1", "terminal"]
active = 2

[[root.children.children]]
id = "composer"
widgets = ["composer"]
"#;
    let parsed = layout::parse(&legacy.replace("agents", kind)).unwrap();
    let text = toml::to_string(&parsed).unwrap();
    assert!(
        !text.contains(kind),
        "migrated layout must not re-emit retired {kind} widget:\n{text}"
    );
    assert!(
        text.contains("id = \"tree\"\nsize = 256\nwidgets = [\"tree\"]"),
        "unwrapped 1-child split must preserve parent size:\n{text}"
    );
    assert!(
        text.contains("id = \"terminal\"\nwidgets = [\"terminal\"]"),
        "stacked {kind} entries must be stripped and active reset cleanly:\n{text}"
    );
    assert!(
        !text.contains("active = "),
        "active index 0 must be omitted after stripping earlier tabs:\n{text}"
    );
    let reparsed = layout::parse(&text).expect("migrated layout must re-parse cleanly");
    assert_eq!(toml::to_string(&reparsed).unwrap(), text);
}

#[test]
fn newer_version_is_named_as_newer() {
    let newer = "version = 2\nfloating = true\n\n[root]\nid = \"only\"\nwidgets = [\"terminal\"]\n";
    assert_eq!(
        layout::parse(newer).err().unwrap(),
        "layout.toml line 1: version 2 is newer than this Nunchiro reads (1)"
    );
}
