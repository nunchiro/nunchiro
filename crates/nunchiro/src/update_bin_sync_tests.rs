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
    let new_app = fake_bundle(&home, "Applications", "Nunchiro.app");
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

    // 3. Old copied Nunchiro Mach-O binary is moved to nunchiro.old and replaced with symlink.
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME cli v1").unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(bin_dir.join("nunchiro.old")).unwrap(),
        b"\xcf\xfa\xed\xfe old NUNCHIRO_HOME cli v1"
    );

    // 4. Second consecutive OldCopy sync cycle cleanly replaces verified Nunchiro nunchiro.old (S2).
    fs::remove_file(&link).unwrap();
    fs::write(&link, b"\xca\xfe\xba\xbe old NUNCHIRO_HOME cli v2").unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Installed);
    assert_eq!(fs::read_link(&link).unwrap(), new_bin);
    assert_eq!(
        fs::read(bin_dir.join("nunchiro.old")).unwrap(),
        b"\xca\xfe\xba\xbe old NUNCHIRO_HOME cli v2"
    );
}

#[test]
fn update_sync_never_clobbers_unrelated_file_or_creates_uninstalled_link() {
    let d = TempDir::new("preserve");
    let home = d.0.join("home");
    fs::create_dir_all(&home).unwrap();
    let new_app = fake_bundle(&home, "Applications", "Nunchiro.app");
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

    // 2b. User shell wrapper script mentioning NUNCHIRO_HOME is never treated as OldCopy (M1).
    let wrapper =
        b"#!/bin/sh\nexport NUNCHIRO_HOME=\"$HOME/.nunchiro-custom\"\nexec /opt/nunchiro \"$@\"\n";
    fs::write(&link, wrapper).unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Conflict);
    assert_eq!(fs::read(&link).unwrap(), wrapper);
    assert!(!home.join(".local/bin/nunchiro.old").exists());

    // 3. Foreign symlink is never clobbered.
    fs::remove_file(&link).unwrap();
    symlink("/usr/bin/true", &link).unwrap();
    let after = crate::update::sync_installed_cli(&home, &new_app).unwrap();
    assert_eq!(after.state, crate::update_claims::CliBinState::Conflict);
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("/usr/bin/true"));

    // 4. Non-installed bundles (RC, cargo bundle/macos, DMG /Volumes, AppTranslocation) never
    // overwrite a valid installed symlink (S1).
    fs::remove_file(&link).unwrap();
    let old_bin = fake_bundle(&d.0, "Old", "Nunchiro.app").join("Contents/MacOS/nunchiro");
    symlink(&old_bin, &link).unwrap();
    let rc_app = fake_bundle(&home, "Applications", "Nunchiro RC.app");
    let cargo_app = fake_bundle(&d.0, "target/release/bundle/macos", "Nunchiro.app");
    let dmg_app = fake_bundle(&d.0, "Volumes/Nunchiro", "Nunchiro.app");
    let dmg_apps_app = fake_bundle(&d.0, "Volumes/Nunchiro/Applications", "Nunchiro.app");
    let translocated_app = fake_bundle(&d.0, "AppTranslocation/ABCD-1234/d", "Nunchiro.app");
    for ignored in [
        &rc_app,
        &cargo_app,
        &dmg_app,
        &dmg_apps_app,
        &translocated_app,
    ] {
        let res = crate::update::sync_installed_cli(&home, ignored).unwrap();
        assert_eq!(res.target, None, "must ignore {}", ignored.display());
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

fn write_sparse_macho(path: &Path, marker_offset: u64) {
    use std::io::{Seek, SeekFrom, Write};
    let mut f = fs::File::create(path).unwrap();
    f.write_all(&0xcffa_edfeu32.to_be_bytes()).unwrap();
    f.seek(SeekFrom::Start(marker_offset)).unwrap();
    f.write_all(b"NUNCHIRO_HOME").unwrap();
}

#[test]
fn old_copy_scan_matches_large_macho_and_chunk_boundary() {
    let d = TempDir::new("large-macho");
    let home = d.0.join("home");
    let bin_dir = home.join(".local/bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let link = bin_dir.join("nunchiro");
    let new_app = fake_bundle(&home, "Applications", "Nunchiro.app");
    let new_bin = new_app.join("Contents/MacOS/nunchiro");

    // 1. Real release CLI binaries (~72 MiB) have NUNCHIRO_HOME past 32 MiB; must classify as OldCopy.
    write_sparse_macho(&link, 34 << 20);
    assert_eq!(
        crate::update_claims::inspect_cli_bin(&home, Some(&new_bin)).state,
        crate::update_claims::CliBinState::OldCopy
    );

    // 2. Marker straddling the 64 KiB streaming chunk boundary must still match.
    write_sparse_macho(&link, (64 << 10) - 4);
    assert_eq!(
        crate::update_claims::inspect_cli_bin(&home, Some(&new_bin)).state,
        crate::update_claims::CliBinState::OldCopy
    );

    // 3. Valid Mach-O with marker past the 256 MiB scan cap must classify as Conflict.
    write_sparse_macho(&link, 256 << 20);
    assert_eq!(
        crate::update_claims::inspect_cli_bin(&home, Some(&new_bin)).state,
        crate::update_claims::CliBinState::Conflict
    );
}
