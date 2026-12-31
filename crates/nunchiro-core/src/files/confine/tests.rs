use super::*;

#[test]
fn files_open_under_refuses_a_folder_swapped_for_a_link_out() {
    let dir =
        fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch")).unwrap();
    let top = dir.join(format!("confine-{}", std::process::id()));
    let (base, outside) = (top.join("base"), top.join("outside"));
    fs::create_dir_all(base.join("d")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(base.join("d/f.txt"), "inside").unwrap();
    fs::write(outside.join("f.txt"), "outside").unwrap();
    let base = fs::canonicalize(base).unwrap();
    // The path string still passes a lexical prefix check, as it would after a swap.
    let path = base.join("d/f.txt");
    assert!(open_under(&path, &base).is_ok());
    fs::remove_dir_all(base.join("d")).unwrap();
    symlink_dir(&outside, &base.join("d"));
    assert_eq!(open_under(&path, &base).err(), Some("outside root"));
    fs::remove_dir_all(top).unwrap();
}

#[test]
fn files_open_no_links_uses_given_root_and_exact_opened_path() {
    let dir =
        fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch")).unwrap();
    let top = dir.join(format!("confine-exact-{}", std::process::id()));
    let (base, outside, link_root) = (top.join("base"), top.join("outside"), top.join("link-root"));
    fs::create_dir_all(base.join("d")).unwrap();
    fs::create_dir_all(base.join("other")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(base.join("d/pic.png"), "d").unwrap();
    fs::write(base.join("other/pic.png"), "other").unwrap();
    fs::write(outside.join("pic.png"), "outside").unwrap();
    let base = fs::canonicalize(base).unwrap();
    let outside = fs::canonicalize(outside).unwrap();
    symlink_dir(&outside, &link_root);

    // Root swapped for a symlink after initial resolution must not be re-canonicalized.
    assert_eq!(
        open_no_links(&Root::Folder(link_root), "pic.png").err(),
        Some("outside root".into())
    );

    // Intermediate directory swapped for an inward symlink must be refused by `open_exact`.
    let named = base.join("d/pic.png");
    assert!(open_exact(&named, &base).is_ok());
    fs::remove_dir_all(base.join("d")).unwrap();
    symlink_dir(&base.join("other"), &base.join("d"));
    assert_eq!(open_exact(&named, &base).err(), Some("path not allowed"));

    assert!(open_no_links(&Root::Folder(base), "other/pic.png").is_ok());
    fs::remove_dir_all(top).unwrap();
}

fn symlink_dir(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}
