//! Tests for automatic `~/.local/bin/nunchiro` symlink sync on app launch (`cli_install::sync_existing`).
use crate::cli_install::{State, sync_existing};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nunchiro-app-bin-sync-{tag}-{}-{}",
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

fn bundle_bin(root: &Path, apps: &str, name: &str) -> PathBuf {
    let bin = root.join(apps).join(name).join("Contents/MacOS/nunchiro");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, b"#!/bin/sh\n# NUNCHIRO_HOME\n").unwrap();
    bin
}

#[test]
fn launch_sync_updates_stale_link_and_old_copy_without_clobbering_foreign_or_uninstalled() {
    let d = TempDir::new("launch");
    let home = d.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let new_bin = bundle_bin(&d.0, "Applications", "Nunchiro.app");
    let old_bin = bundle_bin(&d.0, "UserApps", "Nunchiro.app");
    let link = home.join(".local/bin/nunchiro");

    // Absent link stays absent on automatic launch sync.
    assert_eq!(
        sync_existing(&home, Some(&new_bin)).unwrap().state,
        State::NotInstalled
    );
    assert!(fs::symlink_metadata(&link).is_err());

    // Stale link to another Nunchiro.app is atomically refreshed.
    fs::create_dir_all(home.join(".local/bin")).unwrap();
    symlink(&old_bin, &link).unwrap();
    let synced = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(synced.state, State::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);

    // Old copied Nunchiro binary is moved to nunchiro.old and linked.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"old NUNCHIRO_HOME binary").unwrap();
    let synced = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(synced.state, State::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(home.join(".local/bin/nunchiro.old")).unwrap(),
        b"old NUNCHIRO_HOME binary"
    );

    // Foreign user file is untouched.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"not-nunchiro").unwrap();
    let conflict = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(conflict.state, State::Conflict);
    assert_eq!(fs::read(&link).unwrap(), b"not-nunchiro");
}
