//! RAII cleanup proof for per-test directories under `<worktree>/.scratch/`.
use super::*;

#[test]
fn scratch_dir_removes_only_its_own_child_on_drop_and_on_panic_unwind() {
    let sibling = scratch("raii-sibling");
    let sibling_path = sibling.to_path_buf();
    let scratch_root = sibling_path
        .parent()
        .expect("scratch dir has .scratch parent")
        .to_path_buf();
    assert_eq!(
        scratch_root.file_name().and_then(|n| n.to_str()),
        Some(".scratch")
    );

    // Normal drop removes only its own directory, leaving .scratch and siblings intact.
    let normal_path = {
        let dir = scratch("raii-normal");
        let path = dir.to_path_buf();
        fs::write(path.join("marker"), "ok").unwrap();
        assert!(path.is_dir());
        path
    };
    assert!(
        !normal_path.exists(),
        "normal drop leaked {}",
        normal_path.display()
    );
    assert!(scratch_root.is_dir(), "parent .scratch must stay intact");
    assert!(sibling_path.is_dir(), "sibling dir must stay intact");

    // Panic unwind also removes the child directory without touching .scratch or siblings.
    let unwind_path = std::sync::Mutex::new(None::<PathBuf>);
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let dir = scratch("raii-unwind");
        let path = dir.to_path_buf();
        fs::write(path.join("marker"), "boom").unwrap();
        *unwind_path.lock().unwrap() = Some(path);
        panic!("intentional unwind to verify RAII cleanup");
    }));
    assert!(res.is_err());
    let unwind_path = unwind_path.into_inner().unwrap().unwrap();
    assert!(
        !unwind_path.exists(),
        "panic unwind leaked {}",
        unwind_path.display()
    );
    assert!(scratch_root.is_dir(), "parent .scratch must stay intact");
    assert!(sibling_path.is_dir(), "sibling dir must stay intact");

    drop(sibling);
    assert!(
        !sibling_path.exists(),
        "sibling drop leaked {}",
        sibling_path.display()
    );
    assert!(scratch_root.is_dir(), "parent .scratch must stay intact");
}

#[test]
fn scratch_dir_rejects_parent_or_path_traversal_tags() {
    for bad in ["", "..", "../escape", "a/b", r"a\b"] {
        let res = std::panic::catch_unwind(|| {
            let _ = scratch(bad);
        });
        assert!(res.is_err(), "invalid tag {bad:?} should be rejected");
    }
}
