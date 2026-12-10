use super::*;
use serde_json::json;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nunchiro-pages-{name}-{}-{}",
        std::process::id(),
        crate::queue::now_ms()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn oversize_or_bad_link_is_refused() {
    let home = temp_home("bad-input");
    let pages_root = home.join(PAGES_DIR);

    // Every disallowed ref scheme and relative path must be refused and write nothing.
    let bad_refs = [
        "http://example.com/page",
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///etc/passwd",
        "/relative/path",
        "relative/path",
        "https://user:pass@example.com/secret",
        "https://user@example.com/secret",
        "https:///missing-host",
        "item:../escape",
        "card:bad id",
        "loop:not-a-loop",
        "ftp://example.com/file",
    ];
    for bad_ref in bad_refs {
        let data = json!({
            "items": [{ "key": "k1", "title": "Check link", "ref": bad_ref }]
        });
        let err = put_page(
            &home,
            "bad-ref-page",
            PageTemplate::List,
            "Bad Ref",
            "bot-a",
            "/tmp/place",
            &data,
            1_000,
        )
        .expect_err(&format!("expected ref {bad_ref:?} to be refused"));
        assert!(
            err.to_lowercase().contains("ref") || err.to_lowercase().contains("link"),
            "error for {bad_ref:?} should mention ref: {err}"
        );
        assert!(
            !pages_root.join("bad-ref-page").exists(),
            "nothing written for bad ref {bad_ref:?}"
        );
    }

    // Oversize total (> 256 KiB).
    let long_chunk = "a".repeat(1_800);
    let many_items: Vec<_> = (0..180)
        .map(|i| json!({ "key": format!("k-{i}"), "title": "Row", "text": long_chunk }))
        .collect();
    let err = put_page(
        &home,
        "oversize-total",
        PageTemplate::List,
        "Too Big",
        "bot-a",
        "/tmp/place",
        &json!({ "items": many_items }),
        1_000,
    )
    .expect_err("oversize payload must be refused");
    assert!(
        err.to_lowercase().contains("size") || err.to_lowercase().contains("256"),
        "expected size error, got: {err}"
    );
    assert!(!pages_root.join("oversize-total").exists());

    // Oversize field (> 2,000 chars).
    let too_long = "x".repeat(TEXT_MAX_CHARS + 1);
    let err = put_page(
        &home,
        "oversize-field",
        PageTemplate::Report,
        "Too Long Field",
        "bot-a",
        "/tmp/place",
        &json!({ "summary": too_long, "items": [] }),
        1_000,
    )
    .expect_err("oversize field must be refused");
    assert!(
        err.to_lowercase().contains("length") || err.to_lowercase().contains("2000"),
        "expected length error, got: {err}"
    );
    assert!(!pages_root.join("oversize-field").exists());

    // Control characters (other than \n and \t) and bidi overrides must be refused.
    for (label, text) in [
        ("nul", "hello\0world"),
        ("esc", "hello\x1b[31mred"),
        ("bidi-rlo", "hello\u{202E}dlrow"),
        ("bidi-lri", "hello\u{2066}world"),
    ] {
        let err = put_page(
            &home,
            "bad-chars",
            PageTemplate::Report,
            "Bad Chars",
            "bot-a",
            "/tmp/place",
            &json!({ "items": [{ "key": "k1", "title": "Row", "text": text }] }),
            1_000,
        )
        .expect_err(&format!("expected {label} to be refused"));
        assert!(
            err.to_lowercase().contains("control")
                || err.to_lowercase().contains("bidi")
                || err.to_lowercase().contains("hidden"),
            "unexpected error for {label}: {err}"
        );
        assert!(!pages_root.join("bad-chars").exists());
    }

    // Duplicate item keys must be refused.
    let err = put_page(
        &home,
        "dup-keys",
        PageTemplate::List,
        "Dup Keys",
        "bot-a",
        "/tmp/place",
        &json!({
            "items": [
                { "key": "same", "title": "First" },
                { "key": "same", "title": "Second" }
            ]
        }),
        1_000,
    )
    .expect_err("duplicate keys must be refused");
    assert!(
        err.to_lowercase().contains("duplicate"),
        "expected duplicate key error, got: {err}"
    );
    assert!(!pages_root.join("dup-keys").exists());

    // Unknown fields in data.json or item must be refused (serde deny_unknown_fields).
    for unknown in [
        json!({ "items": [], "extra_field": 123 }),
        json!({ "items": [{ "key": "k1", "title": "Row", "html": "<b>no</b>" }] }),
    ] {
        let err = put_page(
            &home,
            "unknown-field",
            PageTemplate::List,
            "Unknown Field",
            "bot-a",
            "/tmp/place",
            &unknown,
            1_000,
        )
        .expect_err("unknown field must be refused");
        assert!(
            err.to_lowercase().contains("unknown field"),
            "expected unknown field error, got: {err}"
        );
        assert!(!pages_root.join("unknown-field").exists());
    }

    let _ = fs::remove_dir_all(&home);
}

#[test]
fn put_moves_data_to_prev_and_counts_changes() {
    let home = temp_home("prev-and-diff");
    let first = json!({
        "summary": "First run\nwith newline\tand tab",
        "items": [
            { "key": "a", "title": "Keep same", "ref": "https://example.com/a" },
            { "key": "b", "title": "Will change", "text": "v1", "ref": "item:T1" },
            { "key": "c", "title": "Will be removed", "ref": "loop:L3" }
        ]
    });
    let meta1 = put_page(
        &home,
        "daily-brief",
        PageTemplate::Brief,
        "Daily Brief",
        "bot-mina",
        "/tmp/home",
        &first,
        1_000,
    )
    .expect("first put should succeed");
    assert_eq!(
        meta1.changes,
        PageChanges {
            new: 3,
            changed: 0,
            gone: 0
        }
    );
    assert_eq!(meta1.data_hash.len(), 64);
    let page_dir = home.join(PAGES_DIR).join("daily-brief");
    assert!(page_dir.join("page.json").exists());
    assert!(page_dir.join("data.json").exists());
    assert!(!page_dir.join("prev.json").exists());
    let mode = fs::metadata(page_dir.join("data.json"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    let first_bytes = fs::read(page_dir.join("data.json")).unwrap();

    let second = json!({
        "summary": "Second run",
        "items": [
            { "key": "a", "title": "Keep same", "ref": "https://example.com/a" },
            { "key": "b", "title": "Will change", "text": "v2", "ref": "item:T1" },
            { "key": "d", "title": "Brand new", "ref": "card:abc-123", "needs_you": true }
        ]
    });
    let meta2 = put_page(
        &home,
        "daily-brief",
        PageTemplate::Brief,
        "Daily Brief",
        "bot-mina",
        "/tmp/home",
        &second,
        2_000,
    )
    .expect("second put should succeed");
    assert_eq!(
        meta2.changes,
        PageChanges {
            new: 1,
            changed: 1,
            gone: 1
        }
    );
    assert_ne!(meta1.data_hash, meta2.data_hash);
    assert!(page_dir.join("prev.json").exists());
    assert_eq!(fs::read(page_dir.join("prev.json")).unwrap(), first_bytes);

    let (loaded_meta, loaded_data) = get_page(&home, "daily-brief").unwrap();
    assert_eq!(loaded_meta, meta2);
    assert_eq!(loaded_data.items.len(), 3);

    let _ = fs::remove_dir_all(&home);
}

// A reader during a put never finds the page without data: data.json is replaced by one rename (its old inode is gone
// at once, never moved to prev.json), and prev.json is a fresh copy of the old bytes, each file with one name.
#[test]
fn put_replaces_data_in_one_rename() {
    use std::os::unix::fs::MetadataExt;
    let home = temp_home("one-rename");
    let one = json!({"items": [{"key": "a", "title": "one"}]});
    let two = json!({"items": [{"key": "b", "title": "two"}]});
    put_page(
        &home,
        "today",
        PageTemplate::List,
        "Today",
        "bot-a",
        "here",
        &one,
        1,
    )
    .unwrap();
    let dir = home.join(PAGES_DIR).join("today");
    let old = fs::metadata(dir.join("data.json")).unwrap();
    let old_bytes = fs::read(dir.join("data.json")).unwrap();
    put_page(
        &home,
        "today",
        PageTemplate::List,
        "Today",
        "bot-a",
        "here",
        &two,
        2,
    )
    .unwrap();
    let prev = fs::metadata(dir.join("prev.json")).unwrap();
    assert_ne!(
        prev.ino(),
        old.ino(),
        "data.json was renamed to prev.json, leaving no data.json for a moment"
    );
    assert_eq!(fs::read(dir.join("prev.json")).unwrap(), old_bytes);
    for file in ["data.json", "prev.json", "page.json"] {
        assert_eq!(fs::metadata(dir.join(file)).unwrap().nlink(), 1, "{file}");
    }
    assert!(store::read_data(&home, "today").is_ok());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn ids_and_links_cannot_leave_the_pages_folder() {
    use std::os::unix::fs::symlink;
    let data = json!({"items": [{"key": "a", "title": "A"}]});
    let put = |home: &std::path::Path, id: &str| {
        put_page(home, id, PageTemplate::List, "T", "bot-a", "home", &data, 1)
    };
    // An id that names another folder, or is not the safe key shape, is refused and writes nothing.
    let home = temp_home("escape-ids");
    for id in ["../x", "a/b", "A"] {
        assert!(put(&home, id).is_err(), "{id} must be refused");
    }
    assert!(!home.join("x").exists());
    assert!(!home.join(PAGES_DIR).join("a").exists());
    assert!(!home.join(PAGES_DIR).join("A").exists());
    // <home>/pages is a link to another folder: the put fails and nothing lands there.
    let home = temp_home("escape-pages-link");
    let other = temp_home("escape-pages-target");
    symlink(&other, home.join(PAGES_DIR)).unwrap();
    assert!(put(&home, "today").is_err());
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    // <home>/pages/<id> is a link to another folder: the same.
    let home2 = temp_home("escape-id-link");
    let other2 = temp_home("escape-id-target");
    fs::create_dir_all(home2.join(PAGES_DIR)).unwrap();
    symlink(&other2, home2.join(PAGES_DIR).join("today")).unwrap();
    assert!(put(&home2, "today").is_err());
    assert_eq!(fs::read_dir(&other2).unwrap().count(), 0);
    for dir in [home, other, home2, other2] {
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn page_ask_fences_the_reference() {
    let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let msg = format_ask_message("morning-brief", hash, "What changed overnight?");
    let expected_ref = format!("Page morning-brief at {hash}");
    assert!(
        msg.contains(&expected_ref),
        "message must contain exact reference line: {msg:?}"
    );
    assert!(
        msg.starts_with("```"),
        "reference must be in a leading fenced block: {msg:?}"
    );
    let fence_end = msg[3..].find("```").expect("closing fence");
    let inside = &msg[3..3 + fence_end];
    assert!(
        inside.contains(&expected_ref),
        "reference must sit inside the fence: {inside:?}"
    );
    let after = &msg[3 + fence_end + 3..];
    assert!(
        after.contains("What changed overnight?"),
        "owner text must appear after the fenced reference: {after:?}"
    );
    assert!(
        !inside.contains("What changed overnight?"),
        "owner text must not be inside the reference fence: {inside:?}"
    );
}
