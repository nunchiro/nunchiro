//! Browser, Step, and Page domain wire tests and deterministic TypeScript / JSON Schema /
//! Access snapshot freshness checks (ADR 0002, ADR 0004).
use nunchiro_vocab::{
    AccessRow, BrowserAccess, ClassifiedRequest, HandsAccess, PeerAccess, RouteKind, TokenAccess,
};
use nunchiro_wire::{
    BROWSER_ALL_OPS, BrowserReq, Field, HandoffReason, PAGE_ALL_OPS, PageChanges, PageData,
    PageItem, PageMeta, PageReq, PageTemplate, STEP_ALL_OPS, StepReq, Verb, WireEnvelope,
};
use serde_json::json;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn all_browser_variants() -> Vec<(&'static str, BrowserReq)> {
    vec![
        (
            "Browser",
            BrowserReq::Browser {
                verb: Verb::Tabs {},
                note: Some("check open tabs".into()),
            },
        ),
        (
            "BrowserTaken",
            BrowserReq::BrowserTaken { space: "s1".into() },
        ),
        ("BrowserNext", BrowserReq::BrowserNext),
        (
            "BrowserDone",
            BrowserReq::BrowserDone {
                id: 7,
                result: Ok(json!({"done": "ok"})),
            },
        ),
    ]
}

fn all_step_variants() -> Vec<(&'static str, StepReq)> {
    vec![(
        "StepShot",
        StepReq::StepShot {
            sha: "a".repeat(64),
        },
    )]
}

fn all_page_variants() -> Vec<(&'static str, PageReq)> {
    vec![
        ("PageList", PageReq::PageList),
        ("PageGet", PageReq::PageGet { id: "brief".into() }),
        (
            "PagePut",
            PageReq::PagePut {
                id: "brief".into(),
                template: PageTemplate::Brief,
                title: "Morning Brief".into(),
                data: json!({"summary": "All clear", "items": []}),
            },
        ),
        (
            "PageAsk",
            PageReq::PageAsk {
                id: "brief".into(),
                text: "Summarize blockers".into(),
            },
        ),
    ]
}

#[test]
fn browser_step_page_round_trip_and_unknown_variant_wording() {
    for (_, req) in all_browser_variants() {
        let env = WireEnvelope {
            token: "tok".into(),
            request: req.clone(),
        };
        let wire = serde_json::to_string(&env).unwrap();
        let decoded: WireEnvelope<BrowserReq> = serde_json::from_str(&wire).unwrap();
        assert_eq!(decoded, env);
    }
    let no_note = BrowserReq::Browser {
        verb: Verb::Open {
            url: "https://example.com".into(),
        },
        note: None,
    };
    let wire = serde_json::to_string(&no_note).unwrap();
    assert!(!wire.contains("\"note\""), "omits None note: {wire}");
    assert_eq!(serde_json::from_str::<BrowserReq>(&wire).unwrap(), no_note);

    let err_b = serde_json::from_str::<BrowserReq>(r#"{"op":"browser_nope"}"#).unwrap_err();
    let msg_b = err_b.to_string();
    assert!(
        msg_b.contains("unknown variant `browser_nope`, expected one of"),
        "{msg_b}"
    );
    assert!(
        serde_json::from_str::<BrowserReq>(r#"{"op":"browser_next","extra":1}"#).is_err(),
        "extra fields must be rejected"
    );
    assert!(
        serde_json::from_str::<BrowserReq>(r#"{"op":"browser_next","op":"browser_next"}"#).is_err(),
        "duplicate op tag must be rejected"
    );

    for (_, req) in all_step_variants() {
        let wire = serde_json::to_string(&req).unwrap();
        assert_eq!(serde_json::from_str::<StepReq>(&wire).unwrap(), req);
    }
    let err_s = serde_json::from_str::<StepReq>(r#"{"op":"step_nope"}"#).unwrap_err();
    assert!(
        err_s
            .to_string()
            .contains("unknown variant `step_nope`, expected `step_shot`"),
        "{err_s}"
    );
    assert!(serde_json::from_str::<StepReq>(r#"{"op":"step_shot","sha":"x","extra":1}"#).is_err());

    for (_, req) in all_page_variants() {
        let wire = serde_json::to_string(&req).unwrap();
        assert_eq!(serde_json::from_str::<PageReq>(&wire).unwrap(), req);
    }
    let err_p = serde_json::from_str::<PageReq>(r#"{"op":"page_nope"}"#).unwrap_err();
    assert!(
        err_p
            .to_string()
            .contains("unknown variant `page_nope`, expected one of"),
        "{err_p}"
    );
    assert!(serde_json::from_str::<PageReq>(r#"{"op":"page_list","extra":1}"#).is_err());

    // Supporting moved wire value types round-trip cleanly.
    let field = Field {
        label: "To".into(),
        value: "team@example.com".into(),
    };
    assert_eq!(
        serde_json::from_str::<Field>(&serde_json::to_string(&field).unwrap()).unwrap(),
        field
    );
    assert_eq!(
        serde_json::to_string(&HandoffReason::Pay).unwrap(),
        "\"pay\""
    );
    let meta = PageMeta {
        id: "brief".into(),
        title: "Brief".into(),
        template: PageTemplate::Brief,
        bot: "cos".into(),
        place: "home".into(),
        updated: 42,
        data_hash: "abc".into(),
        changes: PageChanges {
            new: 1,
            changed: 0,
            gone: 0,
        },
    };
    assert_eq!(
        serde_json::from_str::<PageMeta>(&serde_json::to_string(&meta).unwrap()).unwrap(),
        meta
    );
    let data = PageData {
        summary: Some("ok".into()),
        items: vec![PageItem {
            key: "k1".into(),
            title: "t1".into(),
            text: None,
            amount: Some("$5".into()),
            reference: Some("card:c1".into()),
            needs_you: Some(true),
        }],
    };
    assert_eq!(
        serde_json::from_str::<PageData>(&serde_json::to_string(&data).unwrap()).unwrap(),
        data
    );
}

#[test]
fn browser_step_page_access_rows_deny_tokens_browsers_peers_and_hands() {
    let browser = all_browser_variants();
    let b_ops: Vec<&str> = browser.iter().map(|(_, r)| r.op_name()).collect();
    assert_eq!(b_ops.as_slice(), BROWSER_ALL_OPS);

    let step = all_step_variants();
    let s_ops: Vec<&str> = step.iter().map(|(_, r)| r.op_name()).collect();
    assert_eq!(s_ops.as_slice(), STEP_ALL_OPS);

    let page = all_page_variants();
    let p_ops: Vec<&str> = page.iter().map(|(_, r)| r.op_name()).collect();
    assert_eq!(p_ops.as_slice(), PAGE_ALL_OPS);

    let check_common = |label: &str, row: AccessRow| {
        assert_eq!(row.token_session, TokenAccess::Never, "{label}");
        assert_eq!(row.paired_browser, BrowserAccess::Deny, "{label}");
        assert_eq!(row.peer_machine, PeerAccess::LocalOnly, "{label}");
        assert_eq!(row.hands, HandsAccess::Deny, "{label}");
        assert_eq!(row.route, RouteKind::LocalOnly, "{label}");
    };
    for (label, req) in &browser {
        check_common(label, ClassifiedRequest::access(req));
    }
    for (label, req) in &step {
        check_common(label, ClassifiedRequest::access(req));
    }
    for (label, req) in &page {
        check_common(label, ClassifiedRequest::access(req));
    }
}

fn check_or_update(path: PathBuf, generated: String, env_var: &str, cmd: &str) {
    if std::env::var_os(env_var).is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed,
        generated,
        "{} is stale; run {env_var}=1 {cmd}",
        path.display()
    );
}

fn render_access_snapshot(
    domain: &str,
    test_name: &str,
    mut rows: Vec<(&'static str, AccessRow)>,
) -> String {
    rows.sort_by_key(|(label, _)| *label);
    let mut lines = vec![
        format!(
            "# {domain} domain access table snapshot (generated by nunchiro-wire domains_wire; ADR 0002)."
        ),
        format!(
            "# Do not hand-edit. Regenerate with: NUNCHIRO_UPDATE_ACCESS_SNAPSHOT=1 cargo test -p nunchiro-wire {test_name}"
        ),
        "#".to_string(),
        "# Canonical variants (sorted, 100% exhaustive):".to_string(),
    ];
    for (label, row) in rows {
        lines.push(row.format_snapshot(label));
    }
    lines.join("\n") + "\n"
}

#[test]
fn browser_access_snapshot_is_current() {
    let rows = all_browser_variants()
        .into_iter()
        .map(|(l, r)| (l, r.access()))
        .collect();
    check_or_update(
        repo_root().join("docs/api/access/browser.snap"),
        render_access_snapshot("Browser", "browser_access_snapshot_is_current", rows),
        "NUNCHIRO_UPDATE_ACCESS_SNAPSHOT",
        "cargo test -p nunchiro-wire browser_access_snapshot_is_current",
    );
}

#[test]
fn step_access_snapshot_is_current() {
    let rows = all_step_variants()
        .into_iter()
        .map(|(l, r)| (l, r.access()))
        .collect();
    check_or_update(
        repo_root().join("docs/api/access/step.snap"),
        render_access_snapshot("Step", "step_access_snapshot_is_current", rows),
        "NUNCHIRO_UPDATE_ACCESS_SNAPSHOT",
        "cargo test -p nunchiro-wire step_access_snapshot_is_current",
    );
}

#[test]
fn page_access_snapshot_is_current() {
    let rows = all_page_variants()
        .into_iter()
        .map(|(l, r)| (l, r.access()))
        .collect();
    check_or_update(
        repo_root().join("docs/api/access/page.snap"),
        render_access_snapshot("Page", "page_access_snapshot_is_current", rows),
        "NUNCHIRO_UPDATE_ACCESS_SNAPSHOT",
        "cargo test -p nunchiro-wire page_access_snapshot_is_current",
    );
}

fn render_browser_ts() -> String {
    let ops_union = BROWSER_ALL_OPS
        .iter()
        .map(|op| format!("'{op}'"))
        .collect::<Vec<_>>()
        .join(" | ");
    let ops_array = BROWSER_ALL_OPS
        .iter()
        .map(|op| format!("  '{op}',"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/browser.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire browser_ts_is_current

export const BROWSER_OPS = [
{ops_array}
] as const;

export type BrowserOp = {ops_union};

export type BrowserVerb =
  | {{ readonly verb: 'open'; readonly url: string }}
  | {{ readonly verb: 'goto'; readonly url: string }}
  | {{ readonly verb: 'snapshot'; readonly tree?: boolean; readonly full?: boolean }}
  | {{ readonly verb: 'screenshot'; readonly full?: boolean }}
  | {{ readonly verb: 'click'; readonly index: number }}
  | {{ readonly verb: 'fill'; readonly index: number; readonly text: string }}
  | {{ readonly verb: 'select'; readonly index: number; readonly option: string }}
  | {{ readonly verb: 'press'; readonly key: string }}
  | {{ readonly verb: 'scroll'; readonly down: boolean }}
  | {{ readonly verb: 'tabs' }}
  | {{ readonly verb: 'tab'; readonly tab: number }}
  | {{ readonly verb: 'handoff'; readonly reason: string }}
  | {{ readonly verb: 'lease'; readonly host: string }};

export type BrowserReq =
  | {{ readonly op: 'browser'; readonly verb: BrowserVerb; readonly note?: string | null }}
  | {{ readonly op: 'browser_taken'; readonly space: string }}
  | {{ readonly op: 'browser_next' }}
  | {{
      readonly op: 'browser_done';
      readonly id: number;
      readonly result: {{ readonly Ok: unknown }} | {{ readonly Err: string }};
    }};
"#
    )
}

fn render_step_ts() -> String {
    let ops_union = STEP_ALL_OPS
        .iter()
        .map(|op| format!("'{op}'"))
        .collect::<Vec<_>>()
        .join(" | ");
    let ops_array = STEP_ALL_OPS
        .iter()
        .map(|op| format!("  '{op}',"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/step.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire step_ts_is_current

export const STEP_OPS = [
{ops_array}
] as const;

export type StepOp = {ops_union};

export type StepField = {{
  readonly label: string;
  readonly value: string;
}};

export type HandoffReason = 'pay';

export type StepReq = {{ readonly op: 'step_shot'; readonly sha: string }};
"#
    )
}

fn render_page_ts() -> String {
    let ops_union = PAGE_ALL_OPS
        .iter()
        .map(|op| format!("'{op}'"))
        .collect::<Vec<_>>()
        .join(" | ");
    let ops_array = PAGE_ALL_OPS
        .iter()
        .map(|op| format!("  '{op}',"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"// GENERATED — DO NOT HAND-EDIT
// Source: crates/nunchiro-wire/src/page.rs
// Regenerate: NUNCHIRO_UPDATE_WIRE_TS=1 cargo test -p nunchiro-wire page_ts_is_current

export const PAGE_OPS = [
{ops_array}
] as const;

export type PageOp = {ops_union};

export type WirePageTemplate = 'brief' | 'loops' | 'spend' | 'list' | 'report' | 'fleet';

export type WirePageChanges = {{
  readonly new: number;
  readonly changed: number;
  readonly gone: number;
}};

export type WirePageMeta = {{
  readonly id: string;
  readonly title: string;
  readonly template: WirePageTemplate;
  readonly bot: string;
  readonly place: string;
  readonly updated: number;
  readonly data_hash: string;
  readonly changes: WirePageChanges;
}};

export type WirePageItem = {{
  readonly key: string;
  readonly title: string;
  readonly text?: string;
  readonly amount?: string;
  readonly ref?: string;
  readonly needs_you?: boolean;
}};

export type WirePageData = {{
  readonly summary?: string;
  readonly items: readonly WirePageItem[];
}};

export type PageReq =
  | {{ readonly op: 'page_list' }}
  | {{ readonly op: 'page_get'; readonly id: string }}
  | {{
      readonly op: 'page_put';
      readonly id: string;
      readonly template: WirePageTemplate;
      readonly title: string;
      readonly data: unknown;
    }}
  | {{ readonly op: 'page_ask'; readonly id: string; readonly text: string }};
"#
    )
}

#[test]
fn browser_ts_is_current() {
    check_or_update(
        repo_root().join("web/src/wire/browser.gen.ts"),
        render_browser_ts(),
        "NUNCHIRO_UPDATE_WIRE_TS",
        "cargo test -p nunchiro-wire browser_ts_is_current",
    );
}

#[test]
fn step_ts_is_current() {
    check_or_update(
        repo_root().join("web/src/wire/step.gen.ts"),
        render_step_ts(),
        "NUNCHIRO_UPDATE_WIRE_TS",
        "cargo test -p nunchiro-wire step_ts_is_current",
    );
}

#[test]
fn page_ts_is_current() {
    check_or_update(
        repo_root().join("web/src/wire/page.gen.ts"),
        render_page_ts(),
        "NUNCHIRO_UPDATE_WIRE_TS",
        "cargo test -p nunchiro-wire page_ts_is_current",
    );
}

#[cfg(feature = "schema")]
#[test]
fn browser_schema_is_current() {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let req_ref = generator.subschema_for::<BrowserReq>();
    let defs = serde_json::to_value(generator.definitions()).unwrap();
    let doc = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/schema/browser.json",
        "title": "Nunchiro browser domain wire contract",
        "anyOf": [
            {"title": "request", "allOf": [req_ref]},
        ],
        "$defs": defs,
    });
    check_or_update(
        repo_root().join("docs/api/schema/browser.json"),
        serde_json::to_string_pretty(&doc).unwrap() + "\n",
        "NUNCHIRO_UPDATE_WIRE_SCHEMA",
        "cargo test -p nunchiro-wire --features schema browser_schema_is_current",
    );
}

#[cfg(feature = "schema")]
#[test]
fn step_schema_is_current() {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let req_ref = generator.subschema_for::<StepReq>();
    let field_ref = generator.subschema_for::<Field>();
    let handoff_ref = generator.subschema_for::<HandoffReason>();
    let defs = serde_json::to_value(generator.definitions()).unwrap();
    let doc = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/schema/step.json",
        "title": "Nunchiro step domain wire contract",
        "anyOf": [
            {"title": "request", "allOf": [req_ref]},
            {"title": "field", "allOf": [field_ref]},
            {"title": "handoff_reason", "allOf": [handoff_ref]},
        ],
        "$defs": defs,
    });
    check_or_update(
        repo_root().join("docs/api/schema/step.json"),
        serde_json::to_string_pretty(&doc).unwrap() + "\n",
        "NUNCHIRO_UPDATE_WIRE_SCHEMA",
        "cargo test -p nunchiro-wire --features schema step_schema_is_current",
    );
}

#[cfg(feature = "schema")]
#[test]
fn page_schema_is_current() {
    let mut generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    let req_ref = generator.subschema_for::<PageReq>();
    let meta_ref = generator.subschema_for::<PageMeta>();
    let data_ref = generator.subschema_for::<PageData>();
    let defs = serde_json::to_value(generator.definitions()).unwrap();
    let doc = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://raw.githubusercontent.com/nunchiro/nunchiro/main/docs/api/schema/page.json",
        "title": "Nunchiro page domain wire contract",
        "anyOf": [
            {"title": "request", "allOf": [req_ref]},
            {"title": "meta", "allOf": [meta_ref]},
            {"title": "data", "allOf": [data_ref]},
        ],
        "$defs": defs,
    });
    check_or_update(
        repo_root().join("docs/api/schema/page.json"),
        serde_json::to_string_pretty(&doc).unwrap() + "\n",
        "NUNCHIRO_UPDATE_WIRE_SCHEMA",
        "cargo test -p nunchiro-wire --features schema page_schema_is_current",
    );
}
