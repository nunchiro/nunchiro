//! What an open in the editor refuses: a path outside every project, and an app name that is not a plain name.
use super::tests::{known, scratch};
use super::*;
use std::fs;

#[test]
fn open_in_editor_rejects_outside_root() {
    let d = scratch("open");
    let (root, other) = (d.join("root"), d.join("other"));
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(&other, root.join("link")).unwrap();
    let k = known(&root);
    for out in [
        other.clone(),
        root.join("src/../../other"),
        root.join("link"),
        root.join("missing"),
        d.clone(),
    ] {
        assert!(
            open_in_editor(&d, &out, None, &k, (None, None)).is_err(),
            "{out:?}"
        );
    }
    assert!(inside(&root.join("src"), &k).is_ok());
    assert!(inside(&root, &k).is_ok());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn app_ok_takes_a_plain_name_only() {
    let (long, most) = ("x".repeat(65), "x".repeat(64));
    for bad in [
        "",
        "   ",
        " Zed",
        "Zed ",
        "-evil",
        "/bin/sh",
        "/tmp/evil.app",
        "../foo.app",
        "a\\b",
        "..",
        "a\nb",
        "bad\u{202E}app",
        &long,
    ] {
        assert!(!app_ok(bad), "{bad:?}");
    }
    for good in ["Finder", "Terminal", "Visual Studio Code", &most] {
        assert!(app_ok(good), "{good:?}");
    }
}
