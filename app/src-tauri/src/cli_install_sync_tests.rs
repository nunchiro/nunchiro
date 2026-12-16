//! Tests for automatic `~/.local/bin/nunchiro` symlink sync on app launch (`cli_install::sync_existing`).
use crate::cli_install::{State, install, status, sync_existing};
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
    let new_bin = bundle_bin(&home, "Applications", "Nunchiro.app");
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

    // Old copied Nunchiro Mach-O binary is moved to nunchiro.old and linked.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME binary v1").unwrap();
    let synced = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(synced.state, State::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(home.join(".local/bin/nunchiro.old")).unwrap(),
        b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME binary v1"
    );

    // Second consecutive OldCopy sync cycle cleanly replaces verified Nunchiro nunchiro.old.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"\xca\xfe\xba\xbe old NUNCHIRO_HOME binary v2").unwrap();
    let synced = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(synced.state, State::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(home.join(".local/bin/nunchiro.old")).unwrap(),
        b"\xca\xfe\xba\xbe old NUNCHIRO_HOME binary v2"
    );

    // DMG / AppTranslocation launch paths never overwrite a valid installed symlink.
    let dmg_bin = bundle_bin(&d.0, "Volumes/Nunchiro", "Nunchiro.app");
    let translocated_bin = bundle_bin(&d.0, "AppTranslocation/1234/d", "Nunchiro.app");
    for ignored in [&dmg_bin, &translocated_bin] {
        let res = sync_existing(&home, Some(ignored)).unwrap();
        assert_eq!(res.target, None, "must ignore {}", ignored.display());
        assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    }

    // Foreign user file and shell wrapper mentioning NUNCHIRO_HOME are untouched.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"not-nunchiro").unwrap();
    let conflict = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(conflict.state, State::Conflict);
    assert_eq!(fs::read(&link).unwrap(), b"not-nunchiro");

    let wrapper = b"#!/bin/sh\nexport NUNCHIRO_HOME=\"$HOME/.nunchiro\"\nexec nunchiro \"$@\"\n";
    fs::write(&link, wrapper).unwrap();
    let conflict = sync_existing(&home, Some(&new_bin)).unwrap();
    assert_eq!(conflict.state, State::Conflict);
    assert_eq!(fs::read(&link).unwrap(), wrapper);
}

#[test]
fn cli_install_reports_path_hint_when_not_on_path() {
    let d = TempDir::new("path-hint");
    let home = d.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let bin = bundle_bin(&d.0, "Applications", "Nunchiro.app");
    let hint = Some("export PATH=\"$HOME/.local/bin:$PATH\"");
    let on_path = format!("/usr/bin:{}/.local/bin:/bin", home.display());
    // Not on the login PATH, or the login PATH could not be read: the line to add.
    let s = install(&home, Some(&bin), Some("/usr/bin:/bin")).unwrap();
    assert_eq!(s.state, State::Installed);
    assert_eq!(s.path_hint.as_deref(), hint);
    assert_eq!(status(&home, Some(&bin), None).path_hint.as_deref(), hint);
    // On it (with or without a trailing slash): no hint.
    assert_eq!(
        status(&home, Some(&bin), Some(&on_path))
            .path_hint
            .as_deref(),
        None
    );
    let slash = format!("{}/.local/bin/:/bin", home.display());
    assert_eq!(status(&home, Some(&bin), Some(&slash)).path_hint, None);
}
