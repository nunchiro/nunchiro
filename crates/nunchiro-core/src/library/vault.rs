//! Review the snapshot, publish a fresh verified copy and check the pin on every scan.
use super::{
    SkillEntry, SkillRoot, SkillSource, is_valid_skill_name,
    oss::{INVALID, Snapshot},
    scan,
};
use crate::{queue::OwnerAsk, store};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
const CHANGED: &str = "skill_changed";
const CEILING: &str = "read_only_no_outbound";
#[derive(Serialize, Deserialize)]
struct Pin {
    sha256: String,
    ceiling: String,
}

fn root(home: &Path, sub: &str) -> Result<PathBuf, String> {
    let library = home.join("library");
    store::private_dir(&library)?;
    let dir = library.join(sub);
    store::private_dir(&dir)?;
    Ok(dir)
}
fn digest(path: &Path, name: &str) -> Result<String, String> {
    let path = path.canonicalize().map_err(|_| INVALID)?;
    let parent = path.parent().ok_or(INVALID)?;
    let root = SkillRoot::untrusted(parent, SkillSource::Nunchiro);
    scan::scan_skill_bundle(parent, &path, name, &root)
        .map(|e| e.sha256)
        .ok_or(INVALID.into())
}
pub(crate) fn stage(home: &Path, path: &Path) -> Result<OwnerAsk, String> {
    let name = path.file_name().and_then(|s| s.to_str()).ok_or(INVALID)?;
    if !path.is_absolute()
        || path
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        || !is_valid_skill_name(name)
        || ["team", "classic"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
    {
        return Err(INVALID.into());
    }
    let snapshot = Snapshot::checked(path, name)?;
    let bundle = store::new_id()?;
    let dir = root(home, "quarantine")?.join(&bundle);
    let reviewed = (|| {
        snapshot.write(&dir)?;
        Ok(OwnerAsk::SkillInstall {
            name: name.into(),
            bundle,
            source: path.into(),
            expected: digest(&dir, name)?,
            findings: snapshot.findings(),
            ceiling: CEILING.into(),
        })
    })();
    if reviewed.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    reviewed
}
pub(crate) fn discard(home: &Path, bundle: &str) {
    if store::valid_id(bundle)
        && let Ok(dir) = root(home, "quarantine")
    {
        let _ = fs::remove_dir_all(dir.join(bundle));
    }
}
pub(crate) fn install(home: &Path, bundle: &str, name: &str, expected: &str) -> Result<(), String> {
    if !store::valid_id(bundle) || !is_valid_skill_name(name) {
        return Err(INVALID.into());
    }
    let quarantine = root(home, "quarantine")?;
    let snapshot = Snapshot::checked(&quarantine.join(bundle), name).map_err(|_| CHANGED)?;
    let vault = root(home, "vault")?;
    let target = vault.join(name);
    let pin = root(home, "pins")?.join(name);
    if target.try_exists().unwrap_or(true) || pin.try_exists().unwrap_or(true) {
        return Err(CHANGED.into());
    }
    let temp = quarantine.join(store::new_id()?);
    let result = (|| {
        snapshot.write(&temp)?;
        if digest(&temp, name).as_deref() != Ok(expected) {
            return Err(CHANGED.into());
        }
        let record = Pin {
            sha256: expected.into(),
            ceiling: CEILING.into(),
        };
        store::atomic_write(&pin, &serde_json::to_vec(&record).map_err(|_| INVALID)?)?;
        if fs::rename(&temp, &target).is_err() {
            let _ = fs::remove_file(pin);
            return Err(CHANGED.into());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(temp);
    }
    result
}
pub(crate) fn valid(library: &Path, entry: &SkillEntry) -> bool {
    let pins = library.join("pins");
    !entry.linked
        && !pins.is_symlink()
        && !library.is_symlink()
        && store::read_regular(&pins.join(&entry.name))
            .ok()
            .and_then(|data| serde_json::from_slice::<Pin>(&data).ok())
            .is_some_and(|pin| pin.ceiling == CEILING && pin.sha256 == entry.sha256)
        && Snapshot::checked(&entry.root_dir, &entry.name).is_ok()
}
pub(crate) fn restricted(home: &Path, name: &str) -> bool {
    is_valid_skill_name(name)
        && ["vault", "pins"].iter().any(|dir| {
            home.join("library")
                .join(dir)
                .join(name)
                .try_exists()
                .unwrap_or(true)
        })
}

#[test]
fn vault_guard_text_only_at_every_gate() {
    for text in [
        "---\nname: inspect\nhooks: {}\n---\nReview",
        "---\nname: inspect\n---\n!\x60echo hi\x60",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let name = "inspect";
        let source = home.join(name);
        fs::create_dir(&source).unwrap();
        fs::write(source.join("SKILL.md"), text).unwrap();
        let staged = stage(&home, &source).is_ok();
        // Simulate a previously reviewed bundle, including a matching digest.
        let bundle = store::new_id().unwrap();
        let pending = root(&home, "quarantine").unwrap().join(&bundle);
        fs::rename(&source, &pending).unwrap();
        let expected = digest(&pending, name).unwrap();
        let installed = install(&home, &bundle, name, &expected).is_ok();
        let vault = root(&home, "vault").unwrap();
        let path = vault.join(name);
        if !installed {
            fs::rename(&pending, &path).unwrap();
            let pin = Pin {
                sha256: expected,
                ceiling: CEILING.into(),
            };
            fs::write(
                root(&home, "pins").unwrap().join(name),
                serde_json::to_vec(&pin).unwrap(),
            )
            .unwrap();
        }
        let root = SkillRoot::untrusted(&vault, SkillSource::Nunchiro);
        let entry = scan::scan_skill_bundle(&vault, &path, name, &root).unwrap();
        assert_eq!(
            [staged, installed, valid(&home.join("library"), &entry)],
            [false; 3]
        );
    }
}
