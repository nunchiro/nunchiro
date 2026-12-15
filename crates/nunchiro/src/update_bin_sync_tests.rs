//! Tests for atomic `~/.local/bin/nunchiro` symlink sync on CLI update/install.
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-bin-sync-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fake_bundle(root: &Path, parent: &str, name: &str) -> PathBuf {
    let app = root.join(parent).join(name);
    let bin = app.join("Contents/MacOS/nunchiro");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, b"#!/bin/sh\n# NUNCHIRO_HOME\n").unwrap();
    app
}

#[test]
fn update_sync_refreshes_stale_symlink_and_old_copy_in_isolated_home() {
    let d = TempDir::new("refresh");
    let home = d.0.join("home");
    let bin_dir = home.join(".local/bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let link = bin_dir.join("nunchiro");

    let old_app = fake_bundle(&d.0, "Users/Applications", "Nunchiro.app");
    let new_app = fake_bundle(&d.0, "Applications", "Nunchiro.app");
    let old_bin = old_app.join("Contents/MacOS/nunchiro");
    let new_bin = new_app.join("Contents/MacOS/nunchiro");

    // 1. Stale symlink pointing to another Nunchiro.app is atomically refreshed.
    symlink(&old_bin, &link).unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);

    // 2. Dangling symlink pointing to a removed Nunchiro.app is atomically refreshed.
    fs::remove_file(&link).unwrap();
    symlink(
        d.0.join("Removed/Nunchiro.app/Contents/MacOS/nunchiro"),
        &link,
    )
    .unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);

    // 3. Old copied Nunchiro binary is moved to nunchiro.old and replaced with symlink.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME cli").unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(bin_dir.join("nunchiro.old")).unwrap(),
        b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME cli"
    );
}

#[test]
fn update_sync_never_clobbers_unrelated_file_or_creates_uninstalled_link() {
    let d = TempDir::new("preserve");
    let home = d.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let new_app = fake_bundle(&d.0, "Applications", "Nunchiro.app");
    let link = home.join(".local/bin/nunchiro");

    // 1. Absent ~/.local/bin/nunchiro stays absent during automatic update sync.
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::NotInstalled);
    assert!(fs::symlink_metadata(&link).is_err());
    assert!(!home.join(".local").exists());

    // 2. Unrelated user regular file is never clobbered.
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    fs::write(&link, b"#!/bin/sh\necho my-custom-tool\n").unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Conflict);
    assert_eq!(
        fs::read(&link).unwrap(),
        b"#!/bin/sh\necho my-custom-tool\n"
    );

    // 3. Foreign symlink is never clobbered.
    fs::remove_file(&link).unwrap();
    symlink("/usr/bin/true", &link).unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Conflict);
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("/usr/bin/true"));

    // 4. Non-release bundle (RC or cargo bundle/macos build) never touches an existing stale link.
    fs::remove_file(&link).unwrap();
    let old_bin = fake_bundle(&d.0, "Old", "Nunchiro.app").join("Contents/MacOS/nunchiro");
    symlink(&old_bin, &link).unwrap();
    let rc_app = fake_bundle(&d.0, "Applications", "Nunchiro RC.app");
    let cargo_app = fake_bundle(&d.0, "target/release/bundle/macos", "Nunchiro.app");
    for ignored in [&rc_app, &cargo_app] {
        let res = crate::update::sync_installed_cli(&home, ignored).unwrap();
        assert_eq!(res.target, None);
        assert_eq!(fs::read_link(&link).unwrap(), old_bin);
    }

    // 5. Symlinked ~/.local/bin is refused.
    fs::remove_dir_all(home.join(".local")).unwrap();
    fs::create_dir_all(home.join(".local")).unwrap();
    let outside = d.0.join("outside");
    fs::create_dir_all(&outside).unwrap();
    symlink(&old_bin, outside.join("nunchiro")).unwrap();
    symlink(&outside, home.join(".local/bin")).unwrap();
    let err = crate::update::sync_installed_cli(&home, &new_app).unwrap_err();
    assert!(err.contains("is a link"), "{err}");
    assert_eq!(fs::read_link(outside.join("nunchiro")).unwrap(), old_bin);
}
